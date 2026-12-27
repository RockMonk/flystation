//! Daemon IPC server: one request — one response (NDJSON). Transport: Unix
//! socket on Linux, per-user named pipe on Windows (flystation_ipc::pipe).
//! Daemon state (connection, metrics, device info, pending rumble)
//! is kept in SharedState and updated from the session loop.

use flystation_ipc::{
    read_line_capped, DaemonStatus, DeviceInfo, InputEvent, MotionSettings, Request, Response,
};
use std::collections::VecDeque;
use std::io::{BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
#[cfg(unix)]
type IpcListener = UnixListener;
#[cfg(unix)]
type IpcStream = UnixStream;

#[cfg(windows)]
use flystation_ipc::pipe::{PipeListener, PipeStream};
#[cfg(windows)]
type IpcListener = PipeListener;
#[cfg(windows)]
type IpcStream = PipeStream;

/// Maximum size of a single IPC request: a profile TOML with a recorded
/// macro (up to ~4000 steps) fits with room to spare; protection against
/// unbounded allocation (audit P3).
/// The request size limit is shared with clients, from flystation-ipc (P1).
const MAX_REQUEST_BYTES: usize = flystation_ipc::MAX_REQUEST_BYTES;

/// Maximum simultaneous IPC connections: extras are rejected immediately
/// so a local process cannot exhaust the daemon's threads (audit P1).
const MAX_CONNECTIONS: usize = 16;

/// Overall deadline for reading one IPC request (audit 2026-12-10):
/// a 2 s socket timeout per fill_buf did not protect against slow-loris —
/// a client sending one byte more often than every 2 s held the connection
/// and the slot forever. Now the whole message must fit this budget.
const REQUEST_READ_DEADLINE: Duration = Duration::from_secs(5);

/// TTL of a queued device config operation (audit 2026-12-10): an operation
/// queued while the pad was disconnected and "sent" in an ok response
/// used to execute at the next connection after any amount of time.
/// Now an expired operation is cancelled with an explicit error.
pub const DEVICE_OP_TTL: Duration = Duration::from_secs(10);

/// Cap on the profile file size on disk when reading/listing:
/// a huge or special file must not hold up an IPC thread.
const MAX_PROFILE_FILE_BYTES: u64 = 1024 * 1024;

/// Serializes profile writes across IPC threads (tmp+rename inside — atomic).
static PROFILE_SAVE_LOCK: Mutex<()> = Mutex::new(());

/// Ring buffer of button events for macro recording: ~4096 transitions
/// (minutes of active play). The UI polls the buffer every 100 ms while
/// recording, so overflow is only possible without recording.
pub const INPUT_EVENT_CAP: usize = 4096;

/// Output mute lifts itself after 10 s without renewal: a UI crash during
/// macro recording does not leave the virtual devices muted.
pub const OUTPUT_MUTE_TTL_MS: u64 = 10_000;

pub fn now_wall_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Mute is active until the deadline expires (daemon wall clock).
pub fn mute_active(until_ms: Option<u64>, now_ms: u64) -> bool {
    until_ms.map(|t| now_ms < t).unwrap_or(false)
}

/// Record a button transition into the session's ring buffer. Called only
/// on changes (not every frame) — allocations stay off the hot path.
pub fn push_input_event(s: &mut SharedState, timestamp_ms: u64, button: &str, pressed: bool) {
    s.input_event_seq += 1;
    s.input_events.push_back(InputEvent {
        seq: s.input_event_seq,
        timestamp_ms,
        button: button.to_string(),
        pressed,
        analog: None,
    });
    while s.input_events.len() > INPUT_EVENT_CAP {
        s.input_events.pop_front();
    }
}

/// Record an analog snapshot (sticks/triggers) into the same buffer. Called
/// during macro recording with time-based decimation and a deadband.
pub fn push_analog_event(
    s: &mut SharedState,
    timestamp_ms: u64,
    sample: flystation_ipc::AnalogSample,
) {
    s.input_event_seq += 1;
    s.input_events.push_back(InputEvent {
        seq: s.input_event_seq,
        timestamp_ms,
        button: String::new(),
        pressed: false,
        analog: Some(sample),
    });
    while s.input_events.len() > INPUT_EVENT_CAP {
        s.input_events.pop_front();
    }
}

/// Buffer events newer than since_seq, in order of occurrence.
fn events_since(s: &SharedState, since_seq: u64) -> Vec<InputEvent> {
    s.input_events
        .iter()
        .filter(|e| e.seq > since_seq)
        .cloned()
        .collect()
}

#[derive(Debug, Clone)]
pub struct RumbleRequest {
    pub left: u8,
    pub right: u8,
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub until: Instant,
}

#[derive(Debug, Clone)]
pub struct PendingProfile {
    pub name: String,
    pub toml: String,
    /// Source file stem (without .toml) when known — the unambiguous active
    /// identity reported to the UI (profile names can collide between files).
    pub stem: Option<String>,
}

/// Device config operation for the daemon session (stage 6.5).
/// IPC only queues it — the session performs the read/write
/// on the same hidraw as input, so there are no two owners of the HID.
/// Reads/writes take seconds, so the IPC response is immediate, and
/// the result appears in led_summary/device_summary/device_op_error.
/// On Windows the whole config path is gated off until hardware
/// verification, so the payload fields are legitimately unread there.
/// Which device setting an operation belongs to: determines the result/error
/// slot in SharedState and the cleanup message on disconnect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DeviceOpKind {
    #[default]
    Led,
    Config,
    Sleep,
}

#[derive(Debug, Clone)]
#[cfg_attr(target_os = "windows", allow(dead_code))]
pub enum DeviceConfigOp {
    ReadLed,
    ReadDevice,
    /// Read the DInput hardware-function status (sleep timeout, command 242/3).
    ReadSleep,
    /// Set the DInput auto-sleep timeout (command 242/2) with safety model.
    SetSleep {
        minutes: u8,
    },
    SetLedSteady {
        rgb: [u8; 3],
        brightness: Option<u8>,
    },
    SetLedStreamlined {
        speed: u8,
        brightness: Option<u8>,
    },
    /// Lighting write for V1 models (Vader 2 / 2 Pro): they have no LED blob,
    /// we patch Basic LED in the main config (transport — commands 235/234,
    /// result — into the LED slot). Queued by the IPC handler instead of
    /// SetLedSteady when the model is identified as packed-gyro.
    SetLedV1Steady {
        rgb: [u8; 3],
        brightness: Option<u8>,
    },
    /// See SetLedV1Steady (streamlined mode: mode=1, period from speed).
    SetLedV1Streamlined {
        speed: u8,
        brightness: Option<u8>,
    },
    /// Raw LED blob in full (CLI restore via the daemon, audit stage 2).
    SetLedBlob {
        blob: Vec<u8>,
    },
    /// Raw main config blob in full (CLI restore/stick-curve).
    SetDeviceConfig {
        blob: Vec<u8>,
    },
    /// Emergency rollback of the LED blob from the intent journal (device_op):
    /// never queued via IPC from outside, only by the session at startup.
    RollbackLed {
        backup: Vec<u8>,
    },
    /// Emergency rollback of the main config from the journal (see RollbackLed).
    RollbackDeviceConfig {
        backup: Vec<u8>,
    },
    /// Recovery of an interrupted sleep-timeout write from the journal:
    /// restore the old minutes value and verify it with a status read.
    RollbackSleep {
        backup: u8,
    },
}

impl DeviceConfigOp {
    /// Operation kind: selects the result/error slot (LED / main config / sleep).
    pub fn kind(&self) -> DeviceOpKind {
        match self {
            DeviceConfigOp::ReadDevice
            | DeviceConfigOp::SetDeviceConfig { .. }
            | DeviceConfigOp::RollbackDeviceConfig { .. } => DeviceOpKind::Config,
            DeviceConfigOp::ReadSleep
            | DeviceConfigOp::SetSleep { .. }
            | DeviceConfigOp::RollbackSleep { .. } => DeviceOpKind::Sleep,
            _ => DeviceOpKind::Led,
        }
    }

    /// LED operation (true) or main config/sleep (false). Kept for the blob
    /// runner and legacy tests; new routing uses [`DeviceConfigOp::kind`].
    #[cfg_attr(target_os = "windows", allow(dead_code))]
    pub fn is_led(&self) -> bool {
        self.kind() == DeviceOpKind::Led
    }

    #[cfg_attr(target_os = "windows", allow(dead_code))]
    pub fn is_sleep(&self) -> bool {
        self.kind() == DeviceOpKind::Sleep
    }
}

/// Whether a queued operation has expired by TTL (audit 2026-12-10): now >= queued + TTL.
pub fn device_op_expired(queued_at: Option<Instant>, now: Instant) -> bool {
    match queued_at {
        Some(at) => now.duration_since(at) >= DEVICE_OP_TTL,
        None => false,
    }
}

#[derive(Debug, Default)]
pub struct SharedState {
    pub device_connected: bool,
    pub device_path: Option<String>,
    /// Type of the connected device: "flydigi-v1" or "xinput".
    pub device_kind: String,
    /// Multi-gamepad (Phase 2): the pad id the user pinned via SelectDevice.
    /// None — automatic priority selection (V1 > Switch > XInput > Sony).
    pub selected_device: Option<String>,
    /// Bumped on every effective SelectDevice change. A running session captures
    /// it at start and exits when it changes (unless the new selection pins that
    /// session's own pad), so the outer loop re-selects the chosen pad.
    pub device_selection_seq: u64,
    pub frames_hz: u64,
    /// Configured host polling rate (Hz); 0 — auto (native stream).
    pub polling_rate_hz: u16,
    pub latency_p50_us: u64,
    pub latency_p95_us: u64,
    pub latency_max_us: u64,
    pub device_info: Option<DeviceInfo>,
    pub pending_rumble: Option<RumbleRequest>,
    /// Rumble pattern preview ("Rumble patterns" panel): the player
    /// runs in the session until "Stop" or completion. None — no preview.
    pub rumble_preview: Option<input_engine::combos::ComboPlayer>,
    pub active_profile_name: Option<String>,
    /// File stem of the active profile (unambiguous identity for the UI list).
    /// None when the passthrough default is active or no device is connected.
    pub active_profile_stem: Option<String>,
    pub pending_profile: Option<PendingProfile>,
    pub live_state: Option<flystation_ipc::LiveState>,
    pub pending_device_op: Option<DeviceConfigOp>,
    /// When the operation was queued (TTL DEVICE_OP_TTL).
    pub pending_device_op_queued_at: Option<Instant>,
    pub led_summary: Option<String>,
    pub device_summary: Option<String>,
    /// Last read DInput auto-sleep timeout in minutes (0 = never).
    pub sleep_timeout_minutes: Option<u8>,
    /// Operation errors kept separately by type (audit 2026-12-10): a shared
    /// slot was "consumed" by the first client to poll someone else's operation.
    pub led_op_error: Option<String>,
    pub device_cfg_error: Option<String>,
    pub sleep_error: Option<String>,
    pub device_op_busy: bool,
    /// Kind of the active (running) operation for routing the error
    /// when the device disconnects in the middle of it.
    pub busy_device_op_kind: DeviceOpKind,
    /// Last raw blob read (GetDeviceBlob).
    pub led_blob: Option<Vec<u8>>,
    pub device_blob: Option<Vec<u8>>,
    /// Ring buffer of button transitions (macro recording) and the seq counter.
    pub input_events: VecDeque<InputEvent>,
    pub input_event_seq: u64,
    /// Output mute deadline (wall-clock ms); None — output is active.
    pub output_mute_until_ms: Option<u64>,
    /// Applied output standard reported to IPC clients ("xinput" /
    /// "switch-pro" / "native"); empty between sessions. Published by the
    /// session loop after every sync_output_pad (user request 2026-12-20).
    pub applied_output_device: String,
    /// Whether the session currently owns a live virtual pad.
    pub virtual_pad_present: bool,
    /// Last virtual-pad creation error, until the next successful sync.
    pub output_error: Option<String>,
}

/// Put an operation error into the slot matching its kind.
pub fn record_device_op_error(s: &mut SharedState, kind: DeviceOpKind, msg: String) {
    match kind {
        DeviceOpKind::Led => s.led_op_error = Some(msg),
        DeviceOpKind::Config => s.device_cfg_error = Some(msg),
        DeviceOpKind::Sleep => s.sleep_error = Some(msg),
    }
}

/// Clear the operation error slot matching its kind.
#[cfg_attr(target_os = "windows", allow(dead_code))]
pub fn clear_device_op_error(s: &mut SharedState, kind: DeviceOpKind) {
    match kind {
        DeviceOpKind::Led => s.led_op_error = None,
        DeviceOpKind::Config => s.device_cfg_error = None,
        DeviceOpKind::Sleep => s.sleep_error = None,
    }
}

/// Cancel a queued operation whose TTL has expired, putting an error in its slot.
/// Call under the SharedState lock at the points where operations are queued/picked up.
pub fn expire_pending_device_op(s: &mut SharedState, now: Instant) {
    if s.pending_device_op.is_some() && device_op_expired(s.pending_device_op_queued_at, now) {
        let op = s.pending_device_op.take();
        s.pending_device_op_queued_at = None;
        let kind = op.as_ref().map(|o| o.kind()).unwrap_or_default();
        let msg = match kind {
            DeviceOpKind::Sleep => {
                "операция с таймером сна отменена: устройство не подключилось вовремя (TTL истёк)"
                    .to_string()
            }
            _ => "операция с конфигом отменена: устройство не подключилось вовремя (TTL истёк)"
                .to_string(),
        };
        tracing::warn!(op = ?op, "queued-операция конфига протухла по TTL");
        record_device_op_error(s, kind, msg);
    }
}

/// Gate for queuing an operation: the connected device must specifically be
/// a Flydigi V1 (Switch/XInput sessions do not perform operations).
fn device_op_gate_error(s: &SharedState) -> Option<String> {
    // Windows port safety rule: config/LED blob operations stay disabled on
    // Windows until verified on real hardware there (same policy as unverified
    // models on Linux). Reads included: the Windows session has no config
    // operation runner at all.
    #[cfg(target_os = "windows")]
    {
        let _ = s;
        Some(
            "операции с конфигом и LED на Windows отключены до проверки на железе (Фаза 9)"
                .to_string(),
        )
    }
    #[cfg(not(target_os = "windows"))]
    {
        if !s.device_connected {
            return Some("устройство не подключено: операция с конфигом недоступна".to_string());
        }
        if s.device_kind != "flydigi-v1" {
            return Some(format!(
                "операции с конфигом недоступны для {} (только Flydigi V1)",
                if s.device_kind.is_empty() {
                    "неизвестного типа устройства"
                } else {
                    s.device_kind.as_str()
                }
            ));
        }
        None
    }
}

/// V1 model from the last device info response. None — no response yet
/// (or it is not a V1): for config writes this is a ban, for reads it is not.
fn v1_model_from_state(s: &SharedState) -> Option<flydigi_proto::v1::V1Model> {
    if s.device_kind != "flydigi-v1" {
        return None;
    }
    s.device_info
        .as_ref()
        .map(|i| flydigi_proto::v1::V1Model::from_device_type(i.device_type as u8))
}

/// Additional gate only for writing the config/LED blob: the config layout
/// of Apex 4 and Vader 3 Pro has not been verified on hardware, so they
/// are allowed reads only. Until device info is received the model is
/// unknown — writes are rejected too (safer than guessing).
fn device_op_write_gate_error(s: &SharedState) -> Option<String> {
    if let Some(e) = device_op_gate_error(s) {
        return Some(e);
    }
    match v1_model_from_state(s) {
        None => Some(
            "модель геймпада ещё не определена (нет ответа device info): запись конфига временно недоступна"
                .to_string(),
        ),
        Some(model) if !model.config_writable() => Some(format!(
            "запись конфига для {} отключена: раскладка не проверена на железе, доступно только чтение",
            model.name()
        )),
        Some(_) => None,
    }
}

/// Gate for the DInput sleep-timeout commands: verified only on Vader 4 Pro
/// (`DeviceCode "f4"` in the official SDK). Unknown/pending models are refused
/// (safer than guessing the reply layout).
fn device_op_sleep_gate_error(s: &SharedState) -> Option<String> {
    if let Some(e) = device_op_gate_error(s) {
        return Some(e);
    }
    match v1_model_from_state(s) {
        None => Some(
            "модель геймпада ещё не определена (нет ответа device info): таймер сна временно недоступен"
                .to_string(),
        ),
        Some(flydigi_proto::v1::V1Model::Vader4Pro) => None,
        Some(model) => Some(format!(
            "настройка таймера сна доступна только для Vader 4 Pro (проверено для f4); для {} отключена",
            model.name()
        )),
    }
}

/// Queue an operation with a timestamp (call under the lock).
fn queue_device_op(s: &mut SharedState, op: DeviceConfigOp) {
    s.pending_device_op = Some(op);
    s.pending_device_op_queued_at = Some(Instant::now());
}

/// RAII counter of active IPC connections: the decrement is guaranteed even
/// if the handler panics (audit 2026-12-10).
struct ConnectionGuard {
    server: Arc<IpcServer>,
}

impl Drop for ConnectionGuard {
    fn drop(&mut self) {
        self.server
            .active_connections
            .fetch_sub(1, Ordering::SeqCst);
    }
}

pub struct IpcServer {
    listener: IpcListener,
    state: Arc<Mutex<SharedState>>,
    /// Daemon-wide shutdown flag (Ctrl+C handler and Request::Shutdown).
    shutdown: Arc<AtomicBool>,
    started: Instant,
    active_connections: AtomicUsize,
}

impl IpcServer {
    pub fn bind(state: Arc<Mutex<SharedState>>, shutdown: Arc<AtomicBool>) -> anyhow::Result<Self> {
        #[cfg(unix)]
        let listener = {
            let path = flystation_ipc::socket_path();
            if let Some(parent) = path.parent() {
                // Runtime directory — owner only (0700), audit 2026-12-10:
                // with the fallback to temp this is the only barrier before peercred.
                std::fs::DirBuilder::new()
                    .recursive(true)
                    .mode(0o700)
                    .create(parent)?;
            }
            let _ = std::fs::remove_file(&path);
            let listener = UnixListener::bind(&path)?;
            // Explicit socket mode 0600 instead of relying on umask (audit P1).
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
            listener.set_nonblocking(true)?;
            tracing::info!(socket = %path.display(), "IPC-сервер запущен");
            listener
        };
        #[cfg(windows)]
        let listener = {
            // The pipe DACL grants access to the current user's SID only
            // (the analogue of the 0700 dir + 0600 socket); the handler also
            // verifies the client process token (the analogue of peercred).
            let listener = PipeListener::bind()?;
            tracing::info!(
                pipe = %flystation_ipc::pipe::pipe_name(),
                "IPC-сервер запущен (named pipe)"
            );
            listener
        };
        Ok(Self {
            listener,
            state,
            shutdown,
            started: Instant::now(),
            active_connections: AtomicUsize::new(0),
        })
    }

    /// Test-only constructor around an existing listener: bind() removes and
    /// recreates the real endpoint, which is unsafe while a live daemon owns
    /// it. Dispatch tests use a temporary socket/pipe instead.
    #[cfg(test)]
    fn with_listener(
        state: Arc<Mutex<SharedState>>,
        shutdown: Arc<AtomicBool>,
        listener: IpcListener,
    ) -> Self {
        Self {
            listener,
            state,
            shutdown,
            started: Instant::now(),
            active_connections: AtomicUsize::new(0),
        }
    }

    /// IPC lives in a separate thread: the daemon's main loop is blocked
    /// in the session for its whole duration, and poll would never be called
    /// from there. Unix: nonblocking accept poll; Windows: blocking accept
    /// (ConnectNamedPipe) in the same dedicated thread.
    pub fn spawn(self) {
        let server = Arc::new(self);
        let s = server.clone();
        #[cfg(unix)]
        std::thread::spawn(move || loop {
            s.poll();
            std::thread::sleep(Duration::from_millis(10));
        });
        #[cfg(windows)]
        std::thread::spawn(move || {
            // A transient accept failure (e.g. CreateNamedPipeW resource
            // exhaustion) must not kill IPC for the daemon's lifetime:
            // retry with backoff like the Unix poll loop (audit 2026-12-18,
            // P2-4). The listener recreates its instance on the next accept.
            let mut backoff = Duration::from_millis(100);
            loop {
                match s.listener.accept() {
                    Ok((stream, ())) => {
                        backoff = Duration::from_millis(100);
                        s.serve_connection(stream);
                    }
                    Err(e) => {
                        tracing::warn!(
                            error = %e,
                            backoff_ms = backoff.as_millis(),
                            "IPC accept (named pipe), повтор"
                        );
                        std::thread::sleep(backoff);
                        backoff = (backoff * 2).min(Duration::from_secs(1));
                    }
                }
            }
        });
    }

    /// Each connection gets its own thread: a slow client (read timeout
    /// up to 2 s) does not block other clients' requests (audit P3).
    fn serve_connection(self: &Arc<Self>, stream: IpcStream) {
        if self.active_connections.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
            self.active_connections.fetch_sub(1, Ordering::SeqCst);
            tracing::warn!("IPC: лимит соединений достигнут, соединение отклонено");
            return;
        }
        let server = self.clone();
        std::thread::spawn(move || {
            // RAII: the counter is restored even if handle panics.
            let _guard = ConnectionGuard {
                server: server.clone(),
            };
            server.handle(stream);
        });
    }

    /// Each connection gets its own thread: a slow client (read timeout
    /// up to 2 s) does not block other clients' requests (audit P3).
    #[cfg(unix)]
    pub fn poll(self: &Arc<Self>) {
        loop {
            match self.listener.accept() {
                Ok((stream, _)) => self.serve_connection(stream),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(e) => {
                    tracing::warn!(error = %e, "IPC accept");
                    break;
                }
            }
        }
    }

    fn handle(&self, mut stream: IpcStream) {
        // P1: check the peer credentials — a foreign user is not our client.
        // Linux: SO_PEERCRED via libc (UnixStream::peer_cred is not stable);
        // the socket already lives in XDG_RUNTIME_DIR (0700), this is the
        // second barrier. Windows: the pipe DACL is user-only (first barrier)
        // and the client process token SID must match ours (second barrier).
        // Both are fail-closed (audit 2026-12-10).
        #[cfg(unix)]
        {
            use std::os::fd::AsRawFd;
            let mut cred = libc::ucred {
                pid: 0,
                uid: 0,
                gid: 0,
            };
            let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
            let rc = unsafe {
                libc::getsockopt(
                    stream.as_raw_fd(),
                    libc::SOL_SOCKET,
                    libc::SO_PEERCRED,
                    &mut cred as *mut libc::ucred as *mut libc::c_void,
                    &mut len,
                )
            };
            // Audit 2026-12-10: fail-closed. Previously a getsockopt error
            // let the connection through, and a metadata error replaced the
            // expected uid with the client's uid — the check always passed on failure.
            if rc != 0 {
                tracing::warn!(
                    error = %std::io::Error::last_os_error(),
                    "IPC: SO_PEERCRED недоступен, соединение отклонено"
                );
                return;
            }
            let own_uid = unsafe { libc::getuid() };
            if cred.uid != own_uid {
                tracing::warn!(
                    uid = cred.uid,
                    "IPC: отклонено соединение от чужого пользователя"
                );
                return;
            }
        }
        #[cfg(windows)]
        if !flystation_ipc::pipe::client_is_same_user(&stream) {
            tracing::warn!("IPC: отклонено соединение от чужого пользователя (token SID)");
            return;
        }
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
        // The reader borrows the stream; it is dropped before any response
        // write (Unix previously used try_clone — same socket, same semantics).
        let read_result = {
            let mut reader = BufReader::new(&mut stream);
            read_line_capped(
                &mut reader,
                MAX_REQUEST_BYTES,
                Instant::now() + REQUEST_READ_DEADLINE,
            )
        };
        let line = match read_result {
            Ok(Some(line)) => line,
            Ok(None) => return,
            Err(e) => {
                let response = Response::error(format!("ошибка чтения IPC: {e}"));
                if let Ok(payload) = flystation_ipc::encode_response(&response) {
                    let _ = stream.write_all(payload.as_bytes());
                }
                #[cfg(windows)]
                stream.drain_until_eof();
                return;
            }
        };
        let response = match flystation_ipc::decode_request(&line) {
            Ok(req) => {
                // A handler panic must not silently leave a poisoned lock
                // and a dangling counter: catch it, log it, respond with an error.
                match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.dispatch(req)))
                {
                    Ok(resp) => resp,
                    Err(_) => {
                        tracing::error!("паника в IPC dispatch перехвачена");
                        Response::error("внутренняя ошибка IPC")
                    }
                }
            }
            Err(e) => Response::error(format!("неверный IPC-запрос: {e}")),
        };
        if let Ok(payload) = flystation_ipc::encode_response(&response) {
            let _ = stream.write_all(payload.as_bytes());
        }
        #[cfg(windows)]
        stream.drain_until_eof();
    }

    /// Lock SharedState with an explicit error on poison instead of silent defaults
    /// (audit 2026-12-10): a panic under the lock used to turn every `.ok()`
    /// into a silent no-op/default for the rest of the daemon's life.
    fn lock_state(&self) -> Result<std::sync::MutexGuard<'_, SharedState>, &'static str> {
        match self.state.lock() {
            Ok(guard) => Ok(guard),
            Err(e) => {
                tracing::error!(error = %e, "SharedState lock poisoned: IPC отвечает ошибкой");
                Err("IPC-состояние недоступно")
            }
        }
    }

    fn dispatch(&self, req: Request) -> Response {
        match req {
            Request::Ping => Response::ok(),
            Request::Shutdown => {
                // Graceful stop (audit 2026-12-18, P2-7): the session loop
                // notices the flag and exits, Drop releases HidHide/pads.
                // The same-user gate in handle() already applied.
                self.shutdown.store(true, Ordering::SeqCst);
                tracing::info!("IPC: Shutdown — демон останавливается");
                Response::ok()
            }
            Request::Status => Response::status(self.status()),
            Request::ListDevices => {
                let pads = crate::devices::list_connected_pads();
                let (active_id, selected) = match self.lock_state() {
                    Ok(s) => (s.device_path.clone(), s.selected_device.clone()),
                    Err(msg) => return Response::error(msg),
                };
                let summaries = crate::devices::device_summaries(&pads, active_id.as_deref());
                Response::devices(summaries, selected)
            }
            Request::SelectDevice { id } => match self.state.lock() {
                Ok(mut s) => {
                    // Unchanged selection: nothing to do.
                    if s.selected_device == id {
                        return Response::ok();
                    }
                    // Pinning the already-active pad must not restart its session.
                    let pins_active = id.is_some() && id == s.device_path;
                    s.selected_device = id;
                    if !pins_active {
                        s.device_selection_seq = s.device_selection_seq.wrapping_add(1);
                        tracing::info!(
                            selected = ?s.selected_device,
                            "IPC: SelectDevice — смена активного геймпада"
                        );
                    }
                    Response::ok()
                }
                Err(_) => Response::error("IPC-состояние недоступно"),
            },
            Request::DeviceInfo => {
                let info = match self.lock_state() {
                    Ok(s) => s.device_info.clone(),
                    Err(msg) => return Response::error(msg),
                };
                match info {
                    Some(info) => Response::device_info(info),
                    None => Response::error(
                        "device info недоступна: устройство не подключено или ещё не ответило",
                    ),
                }
            }
            Request::Rumble {
                left,
                right,
                left_trigger,
                right_trigger,
                duration_ms,
            } => {
                let until = Instant::now() + Duration::from_millis(duration_ms.clamp(1, 10_000));
                match self.state.lock() {
                    Ok(mut s) => {
                        s.pending_rumble = Some(RumbleRequest {
                            left,
                            right,
                            left_trigger,
                            right_trigger,
                            until,
                        });
                        Response::ok()
                    }
                    Err(_) => Response::error("IPC-состояние недоступно"),
                }
            }
            Request::ListProfiles => match list_profiles() {
                Ok(summaries) => Response::profile_summaries(summaries),
                Err(e) => Response::error(format!("не удалось перечислить профили: {e}")),
            },
            Request::CurrentProfile => {
                let (name, stem) = match self.lock_state() {
                    Ok(s) => (s.active_profile_name.clone(), s.active_profile_stem.clone()),
                    Err(msg) => return Response::error(msg),
                };
                match name {
                    Some(name) => Response::profile_name_with_stem(name, stem),
                    None => {
                        Response::error("профиль не применён: активен passthrough по умолчанию")
                    }
                }
            }
            Request::ApplyProfile { toml, stem } => {
                // parse without validation → resolve library references →
                // validate (otherwise a reference to a library pattern is rejected
                // as "pattern not found" before resolution).
                let mut profile = match input_engine::profile::Profile::parse_toml(&toml) {
                    Ok(p) => p,
                    Err(e) => return Response::error(format!("неверный профиль: {e}")),
                };
                resolve_profile_rumble(&mut profile);
                if let Err(e) = profile.validate() {
                    return Response::error(format!("профиль не прошёл валидацию: {e}"));
                }
                if let Ok(s) = self.state.lock() {
                    let kind = s.device_kind.clone();
                    if !input_engine::profile::profile_matches_connected(&profile.device, &kind) {
                        return Response::error(format!(
                            "профиль '{}' создан для {} и не подходит для подключённого геймпада ({})",
                            profile.name,
                            input_engine::profile::device_label(&profile.device),
                            input_engine::profile::device_label(&kind)
                        ));
                    }
                }
                match self.state.lock() {
                    Ok(mut s) => {
                        // Embedded patterns go into the applied TOML: the engine
                        // receives resolved library references.
                        let resolved_toml = match profile.to_toml() {
                            Ok(t) => t,
                            Err(e) => {
                                return Response::error(format!(
                                    "не удалось сериализовать профиль: {e}"
                                ))
                            }
                        };
                        s.pending_profile = Some(PendingProfile {
                            name: profile.name.clone(),
                            toml: resolved_toml,
                            stem,
                        });
                        Response::profile_name(profile.name)
                    }
                    Err(_) => Response::error("IPC-состояние недоступно"),
                }
            }
            Request::SaveProfile { toml } => {
                let mut profile = match input_engine::profile::Profile::parse_toml(&toml) {
                    Ok(p) => p,
                    Err(e) => return Response::error(format!("неверный профиль: {e}")),
                };
                resolve_profile_rumble(&mut profile);
                if let Err(e) = profile.validate() {
                    return Response::error(format!("профиль не прошёл валидацию: {e}"));
                }
                match save_profile_toml(&profile.name, &toml) {
                    Ok(stem) => Response::profile_name_with_stem(profile.name, Some(stem)),
                    Err(e) => Response::error(format!("не удалось сохранить профиль: {e}")),
                }
            }
            Request::GetNamedProfile { name } => match read_profile_toml(&name) {
                Ok((profile_name, toml)) => {
                    Response::profile_with_stem(profile_name, toml, Some(name))
                }
                Err(e) => Response::error(e),
            },
            Request::DeleteProfile { name } => {
                let active = match self.lock_state() {
                    Ok(s) => s.active_profile_name.clone(),
                    Err(msg) => return Response::error(msg),
                };
                match delete_profile_toml(&name, active.as_deref()) {
                    Ok(()) => Response::ok(),
                    Err(e) => Response::error(e),
                }
            }
            Request::ListRumblePatterns => {
                let lib = load_rumble_library();
                Response::rumble_patterns(lib.patterns)
            }
            Request::SaveRumblePattern { pattern } => {
                if let Err(e) = pattern.validate() {
                    return Response::error(format!("неверный паттерн вибрации: {e}"));
                }
                let mut lib = load_rumble_library();
                lib.upsert(pattern);
                if let Err(e) = lib.validate() {
                    return Response::error(format!("библиотека паттернов: {e}"));
                }
                match save_rumble_library(&lib) {
                    Ok(()) => Response::ok(),
                    Err(e) => Response::error(format!("не удалось сохранить паттерн: {e}")),
                }
            }
            Request::DeleteRumblePattern { name } => {
                let mut lib = load_rumble_library();
                if !lib.remove(&name) {
                    return Response::error(format!("паттерн не найден: {name}"));
                }
                match save_rumble_library(&lib) {
                    Ok(()) => Response::ok(),
                    Err(e) => Response::error(format!("не удалось удалить паттерн: {e}")),
                }
            }
            Request::TestRumblePattern { steps, looped } => {
                let pattern = input_engine::rumble::RumblePattern {
                    name: "preview".into(),
                    steps,
                    looped,
                    description: None,
                };
                if let Err(e) = pattern.validate() {
                    return Response::error(format!("неверный паттерн: {e}"));
                }
                let mut player = input_engine::combos::ComboPlayer::new(pattern.to_combo());
                player.start(wall_ms());
                match self.state.lock() {
                    Ok(mut s) => {
                        s.rumble_preview = Some(player);
                        Response::ok()
                    }
                    Err(_) => Response::error("IPC-состояние недоступно"),
                }
            }
            Request::StopRumblePreview => {
                if let Ok(mut s) = self.state.lock() {
                    s.rumble_preview = None;
                }
                Response::ok()
            }
            Request::GetLedConfig { force } => match self.state.lock() {
                Ok(mut s) => {
                    expire_pending_device_op(&mut s, Instant::now());
                    if force {
                        s.led_summary = None;
                        s.led_op_error = None;
                        s.led_blob = None;
                    }
                    if let Some(summary) = s.led_summary.clone() {
                        Response::led_summary(summary)
                    } else if let Some(e) = s.led_op_error.take() {
                        Response::error(e)
                    } else if let Some(gate) = device_op_gate_error(&s) {
                        Response::error(gate)
                    } else {
                        if s.pending_device_op.is_none() && !s.device_op_busy {
                            queue_device_op(&mut s, DeviceConfigOp::ReadLed);
                        }
                        Response::error("LED читается из устройства, повторите через секунду")
                    }
                }
                Err(e) => {
                    tracing::error!(error = %e, "SharedState lock poisoned");
                    Response::error("IPC-состояние недоступно")
                }
            },
            Request::GetDeviceConfig { force } => match self.state.lock() {
                Ok(mut s) => {
                    expire_pending_device_op(&mut s, Instant::now());
                    if force {
                        s.device_summary = None;
                        s.device_cfg_error = None;
                        s.device_blob = None;
                    }
                    if let Some(summary) = s.device_summary.clone() {
                        Response::device_summary(summary)
                    } else if let Some(e) = s.device_cfg_error.take() {
                        Response::error(e)
                    } else if let Some(gate) = device_op_gate_error(&s) {
                        Response::error(gate)
                    } else {
                        if s.pending_device_op.is_none() && !s.device_op_busy {
                            queue_device_op(&mut s, DeviceConfigOp::ReadDevice);
                        }
                        Response::error("конфиг читается из устройства, повторите через секунду")
                    }
                }
                Err(e) => {
                    tracing::error!(error = %e, "SharedState lock poisoned");
                    Response::error("IPC-состояние недоступно")
                }
            },
            Request::GetDeviceBlob { led, force } => match self.state.lock() {
                Ok(mut s) => {
                    expire_pending_device_op(&mut s, Instant::now());
                    if force {
                        if led {
                            s.led_blob = None;
                            s.led_summary = None;
                            s.led_op_error = None;
                        } else {
                            s.device_blob = None;
                            s.device_summary = None;
                            s.device_cfg_error = None;
                        }
                    }
                    let cached = if led {
                        s.led_blob.clone()
                    } else {
                        s.device_blob.clone()
                    };
                    let taken_error = if led {
                        s.led_op_error.take()
                    } else {
                        s.device_cfg_error.take()
                    };
                    if let Some(blob) = cached {
                        Response::device_blob(blob)
                    } else if let Some(e) = taken_error {
                        Response::error(e)
                    } else if let Some(gate) = device_op_gate_error(&s) {
                        Response::error(gate)
                    } else {
                        if s.pending_device_op.is_none() && !s.device_op_busy {
                            queue_device_op(
                                &mut s,
                                if led {
                                    DeviceConfigOp::ReadLed
                                } else {
                                    DeviceConfigOp::ReadDevice
                                },
                            );
                        }
                        Response::error("конфиг читается из устройства, повторите через секунду")
                    }
                }
                Err(e) => {
                    tracing::error!(error = %e, "SharedState lock poisoned");
                    Response::error("IPC-состояние недоступно")
                }
            },
            Request::SetDeviceBlob { led, blob } => {
                // The V1 generation (Vader 2/2 Pro, version 0.1) is parsed
                // by its own parser — the new parse_config rejects it.
                let valid = if led {
                    flydigi_proto::config::parse_led_config(&blob).map(|_| ())
                } else if flydigi_proto::config::is_v1_config(&blob) {
                    flydigi_proto::config::parse_config_v1(&blob).map(|_| ())
                } else {
                    flydigi_proto::config::parse_config(&blob).map(|_| ())
                };
                if let Err(e) = valid {
                    return Response::error(format!(
                        "невалидный {}-блоб: {e}",
                        if led { "LED" } else { "config" }
                    ));
                }
                match self.state.lock() {
                    Ok(mut s) => {
                        expire_pending_device_op(&mut s, Instant::now());
                        if let Some(gate) = device_op_write_gate_error(&s) {
                            Response::error(gate)
                        } else if s.device_op_busy || s.pending_device_op.is_some() {
                            Response::error("операция с устройством уже выполняется, подождите")
                        } else {
                            if led {
                                s.led_summary = None;
                                s.led_op_error = None;
                                s.led_blob = None;
                            } else {
                                s.device_summary = None;
                                s.device_cfg_error = None;
                                s.device_blob = None;
                            }
                            queue_device_op(
                                &mut s,
                                if led {
                                    DeviceConfigOp::SetLedBlob { blob }
                                } else {
                                    DeviceConfigOp::SetDeviceConfig { blob }
                                },
                            );
                            Response::ok()
                        }
                    }
                    Err(e) => {
                        tracing::error!(error = %e, "SharedState lock poisoned");
                        Response::error("IPC-состояние недоступно")
                    }
                }
            }
            Request::GetSleepTimeout { force } => match self.state.lock() {
                Ok(mut s) => {
                    expire_pending_device_op(&mut s, Instant::now());
                    if force {
                        s.sleep_timeout_minutes = None;
                        s.sleep_error = None;
                    }
                    if let Some(minutes) = s.sleep_timeout_minutes {
                        Response::sleep_timeout(minutes)
                    } else if let Some(e) = s.sleep_error.take() {
                        Response::error(e)
                    } else if let Some(gate) = device_op_sleep_gate_error(&s) {
                        Response::error(gate)
                    } else {
                        if s.pending_device_op.is_none() && !s.device_op_busy {
                            queue_device_op(&mut s, DeviceConfigOp::ReadSleep);
                        }
                        Response::error(
                            "таймер сна читается из устройства, повторите через секунду",
                        )
                    }
                }
                Err(e) => {
                    tracing::error!(error = %e, "SharedState lock poisoned");
                    Response::error("IPC-состояние недоступно")
                }
            },
            Request::SetSleepTimeout { minutes } => {
                if !flydigi_proto::sleep::sleep_timeout_valid(minutes) {
                    return Response::error(format!(
                        "недопустимое значение таймера сна: {minutes}; допустимо 0..30 минут (0 = никогда), а также 60 и 180"
                    ));
                }
                match self.state.lock() {
                    Ok(mut s) => {
                        expire_pending_device_op(&mut s, Instant::now());
                        if let Some(gate) = device_op_sleep_gate_error(&s) {
                            Response::error(gate)
                        } else if s.device_op_busy || s.pending_device_op.is_some() {
                            Response::error("операция с устройством уже выполняется, подождите")
                        } else {
                            s.sleep_timeout_minutes = None;
                            s.sleep_error = None;
                            queue_device_op(&mut s, DeviceConfigOp::SetSleep { minutes });
                            Response::ok()
                        }
                    }
                    Err(e) => {
                        tracing::error!(error = %e, "SharedState lock poisoned");
                        Response::error("IPC-состояние недоступно")
                    }
                }
            }
            Request::SetLedSteady { rgb, brightness } => {
                if let Some(b) = brightness {
                    if b > 100 {
                        return Response::error("яркость вне диапазона 0..=100");
                    }
                }
                match self.state.lock() {
                    Ok(mut s) => {
                        expire_pending_device_op(&mut s, Instant::now());
                        // The general gate applies to ALL branches, including
                        // the V1 packed-gyro one (audit 2026-12-18, P2-2): on
                        // Windows every config/LED operation is disabled until
                        // hardware-verified, on Linux the device must be a
                        // connected Flydigi V1.
                        if let Some(gate) = device_op_gate_error(&s) {
                            Response::error(gate)
                        } else if v1_model_from_state(&s).is_some_and(|m| m.has_packed_gyro()) {
                            // V1 models (V2/V2P): no LED blob — patch Basic LED
                            // in the main config; the writable gate does not apply
                            // to them, but the model must be identified and the
                            // slot free.
                            if s.device_op_busy || s.pending_device_op.is_some() {
                                Response::error("операция с устройством уже выполняется, подождите")
                            } else {
                                s.led_summary = None;
                                s.led_op_error = None;
                                s.led_blob = None;
                                queue_device_op(
                                    &mut s,
                                    DeviceConfigOp::SetLedV1Steady { rgb, brightness },
                                );
                                Response::ok()
                            }
                        } else if let Some(gate) = device_op_write_gate_error(&s) {
                            Response::error(gate)
                        } else if s.device_op_busy || s.pending_device_op.is_some() {
                            Response::error("операция с устройством уже выполняется, подождите")
                        } else {
                            s.led_summary = None;
                            s.led_op_error = None;
                            s.led_blob = None;
                            queue_device_op(
                                &mut s,
                                DeviceConfigOp::SetLedSteady { rgb, brightness },
                            );
                            Response::ok()
                        }
                    }
                    Err(e) => {
                        tracing::error!(error = %e, "SharedState lock poisoned");
                        Response::error("IPC-состояние недоступно")
                    }
                }
            }
            Request::SetLedStreamlined { speed, brightness } => {
                if speed > 100 {
                    return Response::error("скорость вне диапазона 0..=100");
                }
                if let Some(b) = brightness {
                    if b > 100 {
                        return Response::error("яркость вне диапазона 0..=100");
                    }
                }
                match self.state.lock() {
                    Ok(mut s) => {
                        expire_pending_device_op(&mut s, Instant::now());
                        // General gate first — see SetLedSteady (audit P2-2).
                        if let Some(gate) = device_op_gate_error(&s) {
                            Response::error(gate)
                        } else if v1_model_from_state(&s).is_some_and(|m| m.has_packed_gyro()) {
                            // V1 models: see SetLedSteady above.
                            if s.device_op_busy || s.pending_device_op.is_some() {
                                Response::error("операция с устройством уже выполняется, подождите")
                            } else {
                                s.led_summary = None;
                                s.led_op_error = None;
                                s.led_blob = None;
                                queue_device_op(
                                    &mut s,
                                    DeviceConfigOp::SetLedV1Streamlined { speed, brightness },
                                );
                                Response::ok()
                            }
                        } else if let Some(gate) = device_op_write_gate_error(&s) {
                            Response::error(gate)
                        } else if s.device_op_busy || s.pending_device_op.is_some() {
                            Response::error("операция с устройством уже выполняется, подождите")
                        } else {
                            s.led_summary = None;
                            s.led_op_error = None;
                            s.led_blob = None;
                            queue_device_op(
                                &mut s,
                                DeviceConfigOp::SetLedStreamlined { speed, brightness },
                            );
                            Response::ok()
                        }
                    }
                    Err(e) => {
                        tracing::error!(error = %e, "SharedState lock poisoned");
                        Response::error("IPC-состояние недоступно")
                    }
                }
            }
            Request::GetProfile => {
                let (pending, kind) = match self.lock_state() {
                    Ok(s) => (s.pending_profile.clone(), s.device_kind.clone()),
                    Err(msg) => return Response::error(msg),
                };
                // Pending is returned only if the engine actually applied it:
                // a foreign, unparseable or invalid profile is rejected by the
                // session in favor of the default for the connected kind
                // (validate added by audit 2026-12-13, P2-6).
                let usable = pending.and_then(|p| {
                    let profile = input_engine::profile::Profile::from_toml(&p.toml).ok()?;
                    if profile.validate().is_ok()
                        && input_engine::profile::profile_matches_connected(&profile.device, &kind)
                    {
                        Some(p)
                    } else {
                        None
                    }
                });
                match usable {
                    Some(p) => Response::profile_with_stem(p.name, p.toml, p.stem),
                    None => {
                        // Nothing applicable — the passthrough default for the
                        // connected kind is active; the UI can edit and
                        // apply it (audit P3).
                        let p = input_engine::profile::Profile::default_for_connected_kind(&kind);
                        match p.to_toml() {
                            Ok(toml) => Response::profile(p.name, toml),
                            Err(e) => Response::error(format!(
                                "не удалось сериализовать default-профиль: {e}"
                            )),
                        }
                    }
                }
            }
            Request::GetLiveState => {
                let live = match self.lock_state() {
                    Ok(s) => s.live_state.clone(),
                    Err(msg) => return Response::error(msg),
                };
                match live {
                    Some(live) => Response::live_state(live),
                    None => Response::error(
                        "живое состояние недоступно: устройство не подключено или сессия не активна",
                    ),
                }
            }
            Request::GetInputEvents { since_seq } => match self.state.lock() {
                Ok(s) => Response::input_events(events_since(&s, since_seq)),
                Err(_) => Response::error("IPC-состояние недоступно"),
            },
            Request::SetPollingRate { hz } => {
                if !flystation_ipc::polling_rate_valid(hz) {
                    return Response::error(
                        "частота опроса должна быть одной из 0 (авто), 125, 250, 500, 1000 Гц",
                    );
                }
                match self.state.lock() {
                    Ok(mut s) => {
                        s.polling_rate_hz = hz;
                        Response::ok()
                    }
                    Err(_) => Response::error("IPC-состояние недоступно"),
                }
            }
            Request::SetOutputMute { muted } => match self.state.lock() {
                Ok(mut s) => {
                    s.output_mute_until_ms = if muted {
                        Some(now_wall_ms() + OUTPUT_MUTE_TTL_MS)
                    } else {
                        None
                    };
                    Response::ok()
                }
                Err(_) => Response::error("IPC-состояние недоступно"),
            },
            Request::GetMotionSettings => match self.current_profile() {
                Ok(profile) => Response::motion_settings(MotionSettings::from(&profile)),
                Err(e) => Response::error(e),
            },
            Request::SetMotionSettings { settings } => {
                if let Err(e) = settings.validate() {
                    return Response::error(format!("настройки не прошли валидацию: {e}"));
                }
                // One lock transaction for the whole read-modify-write: reading
                // pending, checking the kind, editing, writing the file and setting
                // pending — no window for a concurrent ApplyProfile/
                // SetMotionSettings (audit 2026-12-13, P2-6). File I/O
                // under the lock is brief (atomic write); the session meanwhile
                // waits on lock_state in its frame. The lock order state →
                // PROFILE_SAVE_LOCK is one-way — deadlock is excluded.
                let mut s = match self.lock_state() {
                    Ok(s) => s,
                    Err(msg) => return Response::error(msg),
                };
                let pending = match s.pending_profile.clone() {
                    Some(p) => p,
                    None => {
                        return Response::error(
                            "профиль не применён: сначала примените профиль (apply)",
                        )
                    }
                };
                let mut profile = match input_engine::profile::Profile::from_toml(&pending.toml) {
                    Ok(p) => p,
                    Err(e) => return Response::error(format!("активный профиль не парсится: {e}")),
                };
                if let Err(e) = profile.validate() {
                    return Response::error(e);
                }
                if !input_engine::profile::profile_matches_connected(
                    &profile.device,
                    &s.device_kind,
                ) {
                    return Response::error(format!(
                        "профиль '{}' создан для {} и не подходит для подключённого геймпада ({})",
                        profile.name,
                        input_engine::profile::device_label(&profile.device),
                        input_engine::profile::device_label(&s.device_kind)
                    ));
                }
                profile.gyro = settings.gyro.clone();
                profile.stick_to_mouse = settings.stick_to_mouse;
                profile.mouse_to_stick = settings.mouse_to_stick;
                if let Err(e) = profile.validate() {
                    return Response::error(format!("профиль не прошёл валидацию: {e}"));
                }
                let toml = match profile.to_toml() {
                    Ok(t) => t,
                    Err(e) => {
                        return Response::error(format!("не удалось сериализовать профиль: {e}"))
                    }
                };
                if let Err(e) = save_profile_toml(&profile.name, &toml) {
                    return Response::error(format!("не удалось сохранить профиль: {e}"));
                }
                s.pending_profile = Some(PendingProfile {
                    name: profile.name.clone(),
                    toml,
                    stem: pending.stem.clone(),
                });
                s.active_profile_name = Some(profile.name.clone());
                s.active_profile_stem = pending.stem.clone();
                Response::motion_settings(settings)
            }
        }
    }

    /// The daemon's active profile: the last applied one (pending keeps its
    /// TOML even after a hot swap in the session).
    fn current_profile(&self) -> Result<input_engine::profile::Profile, String> {
        let pending = match self.state.lock() {
            Ok(s) => s.pending_profile.clone(),
            Err(e) => {
                tracing::error!(error = %e, "SharedState lock poisoned");
                return Err("IPC-состояние недоступно".to_string());
            }
        };
        let pending = pending
            .ok_or_else(|| "профиль не применён: сначала примените профиль (apply)".to_string())?;
        let profile = input_engine::profile::Profile::from_toml(&pending.toml)
            .map_err(|e| format!("активный профиль не парсится: {e}"))?;
        profile.validate()?;
        Ok(profile)
    }

    pub fn status(&self) -> DaemonStatus {
        let s = match self.state.lock() {
            Ok(guard) => Some(guard),
            Err(e) => {
                tracing::error!(error = %e, "SharedState lock poisoned");
                None
            }
        };
        DaemonStatus {
            protocol_version: flystation_ipc::PROTOCOL_VERSION,
            daemon_version: env!("CARGO_PKG_VERSION").to_string(),
            pid: std::process::id(),
            uptime_ms: self.started.elapsed().as_millis() as u64,
            device_connected: s.as_ref().map(|v| v.device_connected).unwrap_or(false),
            device_path: s.as_ref().and_then(|v| v.device_path.clone()),
            device_kind: s
                .as_ref()
                .map(|v| v.device_kind.clone())
                .unwrap_or_default(),
            frames_hz: s.as_ref().map(|v| v.frames_hz).unwrap_or(0),
            polling_rate_hz: s.as_ref().map(|v| v.polling_rate_hz).unwrap_or(0),
            output_device: s
                .as_ref()
                .map(|v| v.applied_output_device.clone())
                .unwrap_or_default(),
            virtual_pad_present: s.as_ref().map(|v| v.virtual_pad_present).unwrap_or(false),
            output_error: s.as_ref().and_then(|v| v.output_error.clone()),
            latency_p50_us: s.as_ref().map(|v| v.latency_p50_us).unwrap_or(0),
            latency_p95_us: s.as_ref().map(|v| v.latency_p95_us).unwrap_or(0),
            latency_max_us: s.as_ref().map(|v| v.latency_max_us).unwrap_or(0),
        }
    }
}

/// Directory of user profiles: ~/.config/flystation/profiles.
pub fn profiles_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(flystation_ipc::runtime_dir)
        .join("flystation")
        .join("profiles")
}

/// Profile for slot 1..=4. Priority — explicit mapping in
/// ~/.config/flystation/slots.toml (`slot1 = "stem"` etc., audit P3:
/// the position in the list silently shifted when a profile was added).
/// Without an entry/file — fallback: position in the sorted list of *.toml
/// (backward compatibility). An invalid or missing profile
/// returns None, and the daemon keeps working.
pub fn load_slot_profile(slot: usize) -> Option<PendingProfile> {
    if !(1..=4).contains(&slot) {
        return None;
    }
    let dir = profiles_dir();
    let path = resolve_slot_path(&dir, slot)?;
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.to_string());
    let toml = std::fs::read_to_string(&path).ok()?;
    let mut profile = input_engine::profile::Profile::parse_toml(&toml).ok()?;
    resolve_profile_rumble(&mut profile);
    profile.validate().ok()?;
    let resolved = profile.to_toml().ok()?;
    Some(PendingProfile {
        name: profile.name,
        toml: resolved,
        stem,
    })
}

/// Select the profile to activate for a connected device kind on session
/// start (user request 2026-12-20): the first compatible profile on disk
/// (list_profiles is sorted by stem). If none exists, create and persist a
/// basic profile (no remapped buttons) named "<device>-basic" for this kind.
/// Returns None only when kind is empty (no device connected). The returned
/// TOML has library rumble references resolved, like load_slot_profile.
pub fn auto_select_profile(kind: &str) -> Option<PendingProfile> {
    // Serialize with IPC saves while creating the basic profile file.
    let _guard = match PROFILE_SAVE_LOCK.lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    auto_select_profile_in(&profiles_dir(), kind)
}

/// Dir-parameterized core of `auto_select_profile` — testable with a temp dir.
pub fn auto_select_profile_in(dir: &std::path::Path, kind: &str) -> Option<PendingProfile> {
    if kind.is_empty() {
        return None;
    }
    if let Ok(summaries) = list_profiles_in(dir) {
        for s in summaries {
            if !input_engine::profile::profile_matches_connected(&s.device, kind) {
                continue;
            }
            if let Ok((name, raw)) = read_profile_toml_in(dir, &s.stem) {
                if let Ok(mut p) = input_engine::profile::Profile::parse_toml(&raw) {
                    resolve_profile_rumble(&mut p);
                    if let Ok(resolved) = p.to_toml() {
                        return Some(PendingProfile {
                            name,
                            toml: resolved,
                            stem: Some(s.stem),
                        });
                    }
                }
            }
        }
    }
    // No compatible profile on disk: create a basic one for this device kind.
    let mut profile = input_engine::profile::Profile::default_for_connected_kind(kind);
    let device = input_engine::profile::default_device_for_connected_kind(kind);
    profile.name = format!("{device}-basic");
    let toml = profile.to_toml().ok()?;
    if save_profile_toml_in(dir, &profile.name, &toml).is_err() {
        tracing::warn!(
            kind,
            "не удалось сохранить базовый профиль на диск; применяю в памяти"
        );
    }
    let stem = profile.name.clone();
    Some(PendingProfile {
        name: profile.name,
        toml,
        stem: Some(stem),
    })
}

/// Profile file for a slot: explicit slots.toml mapping, otherwise position
/// in the sorted list. Pure function of the directory — testable.
fn resolve_slot_path(dir: &std::path::Path, slot: usize) -> Option<PathBuf> {
    let slots_file = dir.parent()?.join("slots.toml");
    if let Ok(text) = std::fs::read_to_string(&slots_file) {
        if let Ok(table) = text.parse::<toml::Table>() {
            if let Some(stem) = table.get(&format!("slot{slot}")).and_then(|v| v.as_str()) {
                if !stem.is_empty()
                    && !stem.contains('/')
                    && !stem.contains('\\')
                    && !stem.contains("..")
                {
                    return Some(dir.join(format!("{stem}.toml")));
                }
            }
        }
    }
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("toml"))
        .collect();
    paths.sort();
    paths.get(slot - 1).cloned()
}

/// Atomic file write: temporary file in the same directory → fsync →
/// rename → fsync of the directory. A crash mid-write leaves the previous
/// contents, not a truncated file (audit 2026-12-10).
fn write_file_atomic(path: &Path, contents: &str) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "profile.toml".to_string());
    let tmp = dir.join(format!(".{file_name}.tmp-{}", std::process::id()));
    let write_result = (|| -> std::io::Result<()> {
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&tmp)?;
        f.write_all(contents.as_bytes())?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)?;
        if let Ok(d) = std::fs::File::open(dir) {
            let _ = d.sync_all();
        }
        Ok(())
    })();
    if write_result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    write_result
}

/// Save a profile TOML into the profiles directory. If a file with this
/// profile name already exists, it is overwritten; otherwise `<name>.toml`
/// is created (invalid characters in the file name are replaced with `-`).
/// The write is atomic and serialized across IPC threads (audit 2026-12-10).
fn save_profile_toml(name: &str, toml: &str) -> std::io::Result<String> {
    let _save_guard = match PROFILE_SAVE_LOCK.lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    save_profile_toml_in(&profiles_dir(), name, toml)
}

fn save_profile_toml_in(dir: &std::path::Path, name: &str, toml: &str) -> std::io::Result<String> {
    std::fs::create_dir_all(dir)?;
    let mut target: Option<PathBuf> = None;
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("toml") {
                continue;
            }
            if std::fs::metadata(&path)
                .map(|m| m.len() > MAX_PROFILE_FILE_BYTES)
                .unwrap_or(false)
            {
                continue;
            }
            if let Ok(text) = std::fs::read_to_string(&path) {
                if let Ok(p) = input_engine::profile::Profile::from_toml(&text) {
                    if p.name == name {
                        target = Some(path);
                        break;
                    }
                }
            }
        }
    }
    let path = target.unwrap_or_else(|| {
        let stem: String = name
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        dir.join(format!("{stem}.toml"))
    });
    write_file_atomic(&path, toml)?;
    Ok(path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(name)
        .to_string())
}

/// Global rumble pattern library (rumble patterns feature, stage 2).
/// File `~/.config/flystation/rumble-patterns.toml`; profiles reference
/// patterns by name, the daemon resolves references on apply.
/// Wall-clock milliseconds (cross-platform) — the base time of the preview player.
fn wall_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn rumble_library_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(flystation_ipc::runtime_dir)
        .join("flystation")
        .join("rumble-patterns.toml")
}

/// Reads the library; a missing/invalid file → the bundled defaults
/// (the daemon keeps working, as with profiles). Bundled defaults are
/// seeded ONCE per name (user request 2026-12-19): patterns the user
/// deleted or replaced are never resurrected — the `seeded` marker list
/// in the library file tracks what was already offered.
fn load_rumble_library() -> input_engine::rumble::RumblePatternLibrary {
    load_rumble_library_at(&rumble_library_path())
}

/// Path-parameterized load (testable). The merge happens in memory; it is
/// persisted on the next save (a Save/Delete request), so an untouched
/// library file is not rewritten just by reading it.
fn load_rumble_library_at(path: &std::path::Path) -> input_engine::rumble::RumblePatternLibrary {
    let mut lib: input_engine::rumble::RumblePatternLibrary = std::fs::read_to_string(path)
        .ok()
        .and_then(|text| toml::from_str(&text).ok())
        .unwrap_or_default();
    lib.merge_bundled_defaults();
    lib
}

fn save_rumble_library(lib: &input_engine::rumble::RumblePatternLibrary) -> std::io::Result<()> {
    save_rumble_library_to(&rumble_library_path(), lib)
}

/// Path-parameterized save (testable): atomic write, parent dirs created.
fn save_rumble_library_to(
    path: &std::path::Path,
    lib: &input_engine::rumble::RumblePatternLibrary,
) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = toml::to_string(lib)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    write_file_atomic(path, &text)
}

/// Resolves `Layer.rumble` references to patterns: definitions embedded in
/// the profile override library ones by name, missing ones are taken from
/// the global library. Called before validate when applying/saving
/// a profile. A pattern found neither in the profile nor in the library stays
/// unresolved — validate will return a "pattern not found" error.
pub fn resolve_profile_rumble(profile: &mut input_engine::profile::Profile) {
    let lib = load_rumble_library();
    resolve_profile_rumble_with(profile, &lib);
}

/// Pure part of resolution: injects library patterns for `Layer.rumble`
/// references not defined in the profile itself (embedded ones override).
pub fn resolve_profile_rumble_with(
    profile: &mut input_engine::profile::Profile,
    lib: &input_engine::rumble::RumblePatternLibrary,
) {
    profile.resolve_rumble_library(&lib.patterns);
}

/// Profile file path by stem from ListProfiles. The stem comes from
/// the client, so path separators and `..` are forbidden: the file always
/// stays inside the profiles directory.
fn profile_file_path(stem: &str) -> Option<PathBuf> {
    profile_file_path_in(&profiles_dir(), stem)
}

fn profile_file_path_in(dir: &std::path::Path, stem: &str) -> Option<PathBuf> {
    if stem.is_empty() || stem.contains('/') || stem.contains('\\') || stem.contains("..") {
        return None;
    }
    Some(dir.join(format!("{stem}.toml")))
}

/// Read and validate a profile by stem; returns the profile name
/// from its TOML and the TOML text itself.
fn read_profile_toml(stem: &str) -> Result<(String, String), String> {
    read_profile_toml_in(&profiles_dir(), stem)
}

fn read_profile_toml_in(dir: &std::path::Path, stem: &str) -> Result<(String, String), String> {
    let path = profile_file_path_in(dir, stem)
        .ok_or_else(|| format!("недопустимое имя профиля: {stem}"))?;
    let meta = std::fs::metadata(&path)
        .map_err(|e| format!("не удалось прочитать профиль {stem}: {e}"))?;
    if meta.len() > MAX_PROFILE_FILE_BYTES {
        return Err(format!(
            "профиль {stem} слишком большой ({} байт, лимит {MAX_PROFILE_FILE_BYTES})",
            meta.len()
        ));
    }
    let toml = std::fs::read_to_string(&path)
        .map_err(|e| format!("не удалось прочитать профиль {stem}: {e}"))?;
    let mut profile = input_engine::profile::Profile::parse_toml(&toml)
        .map_err(|e| format!("неверный профиль {stem}: {e}"))?;
    resolve_profile_rumble(&mut profile);
    profile.validate()?;
    Ok((profile.name, toml))
}

/// Delete a profile file by stem. The active profile cannot be deleted:
/// apply another one first.
fn delete_profile_toml(stem: &str, active_name: Option<&str>) -> Result<(), String> {
    let (profile_name, _) = read_profile_toml(stem)?;
    if active_name == Some(profile_name.as_str()) {
        return Err(format!(
            "нельзя удалить активный профиль {profile_name}: сначала примените другой"
        ));
    }
    let path =
        profile_file_path(stem).ok_or_else(|| format!("недопустимое имя профиля: {stem}"))?;
    std::fs::remove_file(&path).map_err(|e| format!("не удалось удалить профиль {stem}: {e}"))
}

fn list_profiles() -> std::io::Result<Vec<flystation_ipc::ProfileSummary>> {
    list_profiles_in(&profiles_dir())
}

fn list_profiles_in(dir: &std::path::Path) -> std::io::Result<Vec<flystation_ipc::ProfileSummary>> {
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut summaries = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().and_then(|e| e.to_str()) == Some("toml") {
            if std::fs::metadata(&path)
                .map(|m| m.len() > MAX_PROFILE_FILE_BYTES)
                .unwrap_or(false)
            {
                continue;
            }
            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                let (name, device) = std::fs::read_to_string(&path)
                    .ok()
                    .and_then(|text| input_engine::profile::Profile::from_toml(&text).ok())
                    .map(|p| (p.name, p.device))
                    .unwrap_or_else(|| (stem.to_string(), String::new()));
                summaries.push(flystation_ipc::ProfileSummary {
                    stem: stem.to_string(),
                    name,
                    device,
                });
            }
        }
    }
    summaries.sort_by(|a, b| a.stem.cmp(&b.stem));
    Ok(summaries)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_base(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "flystation-ipc-test-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(d.join("profiles")).unwrap();
        d
    }

    #[test]
    fn auto_select_picks_first_compatible_by_stem() {
        let base = tmp_base("auto-select-pick");
        let dir = base.join("profiles");
        // a = xinput, b/c = vader4pro (flydigi-v1 family). Sorted by stem.
        for (stem, device) in [("a", "xinput"), ("b", "vader4pro"), ("c", "vader4pro")] {
            let mut p = input_engine::profile::Profile::default_for_connected_kind(device);
            p.name = stem.to_string();
            std::fs::write(dir.join(format!("{stem}.toml")), p.to_toml().unwrap()).unwrap();
        }
        // flydigi-v1 → first compatible is "b" (a is foreign).
        let sel = auto_select_profile_in(&dir, "flydigi-v1").unwrap();
        assert_eq!(sel.stem.as_deref(), Some("b"));
        assert_eq!(sel.name, "b");
        // xinput → "a".
        let sel = auto_select_profile_in(&dir, "xinput").unwrap();
        assert_eq!(sel.stem.as_deref(), Some("a"));
        std::fs::remove_dir_all(base).ok();
    }

    #[test]
    fn auto_select_creates_basic_profile_when_none_compatible() {
        let base = tmp_base("auto-select-create");
        let dir = base.join("profiles");
        // Only a foreign (xinput) profile exists for a flydigi-v1 device.
        let mut foreign = input_engine::profile::Profile::default_for_connected_kind("xinput");
        foreign.name = "foreign".to_string();
        std::fs::write(dir.join("foreign.toml"), foreign.to_toml().unwrap()).unwrap();

        let sel = auto_select_profile_in(&dir, "flydigi-v1").unwrap();
        assert_eq!(sel.name, "vader4pro-basic");
        assert_eq!(sel.stem.as_deref(), Some("vader4pro-basic"));
        // Persisted to disk with the device-specific name.
        assert!(dir.join("vader4pro-basic.toml").exists());
        // Basic profile: correct device, no remapped buttons.
        let p = input_engine::profile::Profile::from_toml(&sel.toml).unwrap();
        assert_eq!(p.device, "vader4pro");
        assert!(p.layers.iter().all(|l| l.map.is_empty()));
        // A second call now selects the persisted basic profile (no duplicate).
        let sel2 = auto_select_profile_in(&dir, "flydigi-v1").unwrap();
        assert_eq!(sel2.stem.as_deref(), Some("vader4pro-basic"));
        std::fs::remove_dir_all(base).ok();
    }

    #[test]
    fn auto_select_empty_kind_is_none() {
        let base = tmp_base("auto-select-empty");
        let dir = base.join("profiles");
        assert!(auto_select_profile_in(&dir, "").is_none());
        std::fs::remove_dir_all(base).ok();
    }

    #[test]
    fn rumble_library_seeds_bundled_defaults_once() {
        let base = tmp_base("rumble-seed");
        let path = base.join("rumble-patterns.toml");
        // Missing file → the 12 bundled defaults appear.
        let lib = load_rumble_library_at(&path);
        assert_eq!(lib.patterns.len(), 12);
        assert!(lib.get("pistol").is_some());
        assert!(lib.get("sword").is_some());
        assert_eq!(lib.seeded.len(), 12);
        // Reading does not write the file.
        assert!(!path.exists());
        // Persisted library: a deleted default stays deleted (seeded marker).
        let mut lib = lib;
        assert!(lib.remove("pistol"));
        save_rumble_library_to(&path, &lib).unwrap();
        let back = load_rumble_library_at(&path);
        assert_eq!(back.patterns.len(), 11);
        assert!(back.get("pistol").is_none());
        // A user pattern with a bundled name is kept, not overwritten.
        let mut lib = back;
        let own = input_engine::rumble::RumblePattern {
            name: "rifle".into(),
            steps: vec![input_engine::rumble::RumbleStep::Rumble {
                left: 10,
                right: 10,
                left_trigger: 0,
                right_trigger: 0,
                duration_ms: 20,
            }],
            looped: false,
            description: Some("мой вариант".into()),
        };
        lib.upsert(own);
        save_rumble_library_to(&path, &lib).unwrap();
        let back = load_rumble_library_at(&path);
        assert_eq!(
            back.get("rifle").unwrap().description.as_deref(),
            Some("мой вариант")
        );
        assert_eq!(back.patterns.len(), 11);
        std::fs::remove_dir_all(base).ok();
    }

    #[test]
    fn slot_mapping_explicit_over_position() {
        let base = tmp_base("slots");
        let dir = base.join("profiles");
        for name in ["a", "b", "c"] {
            std::fs::write(dir.join(format!("{name}.toml")), "x").unwrap();
        }
        // Without slots.toml — position in the sorted list.
        assert_eq!(resolve_slot_path(&dir, 1), Some(dir.join("a.toml")));
        assert_eq!(resolve_slot_path(&dir, 3), Some(dir.join("c.toml")));
        // Explicit mapping beats position; adding a profile does not shift slots.
        std::fs::write(base.join("slots.toml"), "slot1 = \"c\"\nslot2 = \"a\"\n").unwrap();
        std::fs::write(dir.join("0-new.toml"), "x").unwrap();
        assert_eq!(resolve_slot_path(&dir, 1), Some(dir.join("c.toml")));
        assert_eq!(resolve_slot_path(&dir, 2), Some(dir.join("a.toml")));
        // A slot without an entry — fallback to position.
        assert_eq!(resolve_slot_path(&dir, 4), Some(dir.join("c.toml")));
        std::fs::remove_dir_all(&base).ok();
    }

    #[test]
    fn slot_mapping_rejects_path_traversal() {
        let base = tmp_base("traversal");
        let dir = base.join("profiles");
        std::fs::write(dir.join("a.toml"), "x").unwrap();
        std::fs::write(base.join("slots.toml"), "slot1 = \"../evil\"\n").unwrap();
        assert_eq!(resolve_slot_path(&dir, 1), Some(dir.join("a.toml")));
        std::fs::remove_dir_all(&base).ok();
    }

    #[test]
    fn read_line_capped_limits_size() {
        // In-memory stream: the cap/deadline logic is transport-independent
        // (Unix socket and Windows named pipe share this generic reader).
        let mut data = b"{\"type\":\"ping\"}\n".to_vec();
        data.extend_from_slice(&vec![b'x'; 2048]);
        data.extend_from_slice(b"late\n");
        let mut reader = BufReader::new(std::io::Cursor::new(data));
        let deadline = || Instant::now() + Duration::from_secs(5);
        assert_eq!(
            read_line_capped(&mut reader, 1024, deadline())
                .unwrap()
                .unwrap(),
            "{\"type\":\"ping\"}"
        );
        // A line without a newline longer than the limit — an error, not buffer growth.
        assert!(read_line_capped(&mut reader, 1024, deadline()).is_err());
        // Overall deadline in the past — TimedOut even with data ready.
        let err = read_line_capped(&mut reader, 1024, Instant::now()).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::TimedOut);
    }

    #[test]
    fn device_op_ttl_expires_stale_queue() {
        let now = Instant::now();
        assert!(!device_op_expired(None, now));
        assert!(!device_op_expired(Some(now), now));
        assert!(!device_op_expired(
            Some(now - DEVICE_OP_TTL + Duration::from_secs(1)),
            now
        ));
        assert!(device_op_expired(
            Some(now - DEVICE_OP_TTL - Duration::from_secs(1)),
            now
        ));
    }

    #[test]
    fn write_file_atomic_replaces_and_leaves_no_tmp() {
        let dir = tmp_base("atomic");
        let path = dir.join("profiles").join("p.toml");
        write_file_atomic(&path, "first").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "first");
        write_file_atomic(&path, "second-content").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "second-content");
        let leftovers: Vec<_> = std::fs::read_dir(dir.join("profiles"))
            .unwrap()
            .filter_map(|e| e.ok())
            .collect();
        assert_eq!(leftovers.len(), 1, "tmp-файлов остаться не должно");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn input_event_buffer_filters_by_seq_and_caps() {
        let mut s = SharedState::default();
        push_input_event(&mut s, 1000, "A", true);
        push_input_event(&mut s, 1120, "A", false);
        push_input_event(&mut s, 1500, "B", true);
        let all = events_since(&s, 0);
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].seq, 1);
        let tail = events_since(&s, 2);
        assert_eq!(tail.len(), 1);
        assert_eq!(tail[0].button, "B");
        assert!(events_since(&s, 3).is_empty());
        // Ring buffer: old events are evicted, seq keeps growing.
        for i in 0..INPUT_EVENT_CAP + 10 {
            push_input_event(&mut s, 2000 + i as u64, "X", true);
        }
        assert_eq!(s.input_events.len(), INPUT_EVENT_CAP);
        assert_eq!(s.input_events.front().unwrap().seq, 14);
        assert_eq!(s.input_event_seq, 3 + INPUT_EVENT_CAP as u64 + 10);
    }

    #[test]
    fn mute_expires_without_refresh() {
        assert!(!mute_active(None, 1000));
        assert!(mute_active(Some(11_000), 10_999));
        assert!(!mute_active(Some(11_000), 11_000));
    }

    fn state_with_device_type(device_type: Option<u16>) -> SharedState {
        let mut s = SharedState {
            device_connected: true,
            device_kind: "flydigi-v1".to_string(),
            ..SharedState::default()
        };
        s.device_info = device_type.map(|t| DeviceInfo {
            device_type: t,
            firmware: 0,
            battery: 0,
            cpu: 0,
            connection: 0,
            sensor: 0,
            mac: [0; 4],
        });
        s
    }

    /// IpcServer on a temporary endpoint — never the real socket/pipe (a
    /// live daemon may own it; bind() removes the socket file). Returns the
    /// server and the directory to clean up (empty path on Windows).
    fn test_ipc_server(
        tag: &str,
        state: SharedState,
        shutdown: Arc<AtomicBool>,
    ) -> (IpcServer, PathBuf) {
        let state = Arc::new(Mutex::new(state));
        #[cfg(unix)]
        let (listener, dir) = {
            let dir = tmp_base(tag);
            let l = UnixListener::bind(dir.join("test.sock")).unwrap();
            l.set_nonblocking(true).unwrap();
            (l, dir)
        };
        #[cfg(windows)]
        let (listener, dir) = {
            let name = format!(
                r"\\.\pipe\flystation-test-{tag}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            );
            (PipeListener::bind_named(&name).unwrap(), PathBuf::new())
        };
        (IpcServer::with_listener(state, shutdown, listener), dir)
    }

    /// Regression (audit 2026-12-18, P2-2): the packed-gyro V1 branch of
    /// SetLedSteady/SetLedStreamlined used to queue the operation without
    /// the general device-op gate — on Windows a Vader 2 (device_type 22)
    /// got `ok` although all config/LED operations must be blocked there.
    #[test]
    fn led_v1_branch_honors_the_device_op_gate() {
        let (server, dir) = test_ipc_server(
            "gate",
            state_with_device_type(Some(22)),
            Arc::new(AtomicBool::new(false)),
        );
        for req in [
            Request::SetLedSteady {
                rgb: [255, 0, 0],
                brightness: Some(80),
            },
            Request::SetLedStreamlined {
                speed: 50,
                brightness: None,
            },
        ] {
            let resp = server.dispatch(req);
            if cfg!(target_os = "windows") {
                assert!(
                    !resp.ok,
                    "Windows: LED-операция должна быть запрещена гейтом"
                );
                assert!(resp.error.unwrap_or_default().contains("Windows"));
                assert!(server.state.lock().unwrap().pending_device_op.is_none());
            } else {
                assert!(resp.ok, "Linux: Vader 2 LED разрешён: {:?}", resp.error);
                assert!(server.state.lock().unwrap().pending_device_op.is_some());
                // Free the slot for the next request in the loop.
                server.state.lock().unwrap().pending_device_op = None;
            }
        }
        std::fs::remove_dir_all(&dir).ok();
        // A disconnected device is blocked on every OS: the V1 branch must
        // not bypass the connected-device gate either.
        let mut off = state_with_device_type(Some(22));
        off.device_connected = false;
        let (server, dir) = test_ipc_server("gate-off", off, Arc::new(AtomicBool::new(false)));
        let resp = server.dispatch(Request::SetLedSteady {
            rgb: [1, 2, 3],
            brightness: None,
        });
        assert!(!resp.ok, "отключённое устройство: V1-ветка не обходит гейт");
        assert!(server.state.lock().unwrap().pending_device_op.is_none());
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Regression (audit 2026-12-18, P2-7): Request::Shutdown sets the
    /// daemon-wide flag the session loops watch — the graceful stop path
    /// for a console-less Windows daemon (UI button / CLI stop).
    #[test]
    fn shutdown_request_sets_the_flag() {
        let shutdown = Arc::new(AtomicBool::new(false));
        let (server, dir) = test_ipc_server("shutdown", SharedState::default(), shutdown.clone());
        let resp = server.dispatch(Request::Shutdown);
        assert!(resp.ok, "Shutdown должен отвечать ok: {:?}", resp.error);
        assert!(shutdown.load(Ordering::SeqCst));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn select_device_pins_and_bumps_selection_seq() {
        let (server, dir) = test_ipc_server(
            "select-dev",
            SharedState::default(),
            Arc::new(AtomicBool::new(false)),
        );
        let resp = server.dispatch(Request::SelectDevice {
            id: Some("/dev/hidraw5".into()),
        });
        assert!(resp.ok);
        let s = server.state.lock().unwrap();
        assert_eq!(s.selected_device.as_deref(), Some("/dev/hidraw5"));
        assert_eq!(s.device_selection_seq, 1, "смена выбора сигналит сессии");
        drop(s);
        // Same selection again: no-op, seq unchanged.
        let _ = server.dispatch(Request::SelectDevice {
            id: Some("/dev/hidraw5".into()),
        });
        assert_eq!(server.state.lock().unwrap().device_selection_seq, 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn select_device_pinning_active_pad_does_not_restart() {
        let state = SharedState {
            device_path: Some("/dev/hidraw3".into()),
            ..SharedState::default()
        };
        let (server, dir) =
            test_ipc_server("select-active", state, Arc::new(AtomicBool::new(false)));
        // Selecting the already-active pad pins it without bumping the seq.
        let _ = server.dispatch(Request::SelectDevice {
            id: Some("/dev/hidraw3".into()),
        });
        let s = server.state.lock().unwrap();
        assert_eq!(s.selected_device.as_deref(), Some("/dev/hidraw3"));
        assert_eq!(
            s.device_selection_seq, 0,
            "пин активного пада не рестартит сессию"
        );
        drop(s);
        // Selecting a different pad bumps the seq (session must exit).
        let _ = server.dispatch(Request::SelectDevice {
            id: Some("/dev/hidraw9".into()),
        });
        assert_eq!(server.state.lock().unwrap().device_selection_seq, 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn select_device_auto_clears_selection() {
        let state = SharedState {
            selected_device: Some("/dev/hidraw3".into()),
            ..SharedState::default()
        };
        let (server, dir) = test_ipc_server("select-auto", state, Arc::new(AtomicBool::new(false)));
        let _ = server.dispatch(Request::SelectDevice { id: None });
        let s = server.state.lock().unwrap();
        assert!(s.selected_device.is_none());
        assert_eq!(s.device_selection_seq, 1);
        drop(s);
        // Auto when already auto: no-op.
        let _ = server.dispatch(Request::SelectDevice { id: None });
        assert_eq!(server.state.lock().unwrap().device_selection_seq, 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    #[cfg(not(target_os = "windows"))]
    fn sleep_gate_allows_only_vader4_pro() {
        // Vader 4 Pro (device_type 85/91/105) — allowed; Vader 2 / Apex 4 /
        // Vader 3 Pro / unknown — refused, since only f4's status layout
        // (raw[5]) is hardware-verified.
        for t in [Some(85u16), Some(91), Some(105)] {
            assert!(
                device_op_sleep_gate_error(&state_with_device_type(t)).is_none(),
                "device_type={t:?} должен разрешать таймер сна"
            );
        }
        for t in [
            Some(22u16),
            Some(20),
            Some(21),
            Some(23),
            Some(84),
            Some(80),
            Some(81),
            Some(28),
            None,
        ] {
            let err = device_op_sleep_gate_error(&state_with_device_type(t));
            assert!(
                err.is_some(),
                "device_type={t:?} должен блокировать таймер сна"
            );
        }
        let mut off = state_with_device_type(Some(85));
        off.device_connected = false;
        assert!(device_op_sleep_gate_error(&off).is_some());
        let mut xi = state_with_device_type(Some(85));
        xi.device_kind = "xinput".to_string();
        assert!(device_op_sleep_gate_error(&xi).is_some());
    }

    #[test]
    #[cfg(not(target_os = "windows"))]
    fn sleep_requests_validate_gate_and_queue_one_op() {
        let (server, dir) = test_ipc_server(
            "sleep-queue",
            state_with_device_type(Some(85)),
            Arc::new(AtomicBool::new(false)),
        );
        // Invalid minutes are rejected before touching the queue.
        for bad in [31u8, 59, 61, 120, 179, 181, 255] {
            let resp = server.dispatch(Request::SetSleepTimeout { minutes: bad });
            assert!(!resp.ok, "minutes={bad} must be rejected");
            assert!(server.state.lock().unwrap().pending_device_op.is_none());
        }
        // Any minute in the 0..=30 slider range is accepted.
        for good in [0u8, 7, 30] {
            let resp = server.dispatch(Request::SetSleepTimeout { minutes: good });
            assert!(resp.ok, "minutes={good}: {:?}", resp.error);
            match server.state.lock().unwrap().pending_device_op.take() {
                Some(DeviceConfigOp::SetSleep { minutes }) => assert_eq!(minutes, good),
                other => panic!("ожидался SetSleep({good}), получено {other:?}"),
            }
        }
        // A valid set is queued as SetSleep and clears the cached value.
        {
            let mut s = server.state.lock().unwrap();
            s.sleep_timeout_minutes = Some(180);
        }
        let resp = server.dispatch(Request::SetSleepTimeout { minutes: 15 });
        assert!(resp.ok, "{:?}", resp.error);
        {
            let mut s = server.state.lock().unwrap();
            match s.pending_device_op.take() {
                Some(DeviceConfigOp::SetSleep { minutes }) => assert_eq!(minutes, 15),
                other => panic!("ожидался SetSleep, получено {other:?}"),
            }
            assert_eq!(s.sleep_timeout_minutes, None);
        }
        // Get with cached value answers directly without queueing.
        {
            let mut s = server.state.lock().unwrap();
            s.sleep_timeout_minutes = Some(60);
        }
        let resp = server.dispatch(Request::GetSleepTimeout { force: false });
        assert!(resp.ok);
        assert_eq!(resp.sleep_timeout_minutes, Some(60));
        assert!(server.state.lock().unwrap().pending_device_op.is_none());
        // Cache miss queues exactly one ReadSleep and answers "читается…".
        let resp = server.dispatch(Request::GetSleepTimeout { force: true });
        assert!(!resp.ok);
        assert!(resp
            .error
            .unwrap_or_default()
            .contains("читается из устройства"));
        assert!(matches!(
            server.state.lock().unwrap().pending_device_op,
            Some(DeviceConfigOp::ReadSleep)
        ));
        let resp = server.dispatch(Request::GetSleepTimeout { force: false });
        assert!(!resp.ok);
        assert!(resp
            .error
            .unwrap_or_default()
            .contains("читается из устройства"));
        // Gate: another model gets an error and nothing is queued.
        let (server2, dir2) = test_ipc_server(
            "sleep-gate",
            state_with_device_type(Some(22)),
            Arc::new(AtomicBool::new(false)),
        );
        for req in [
            Request::GetSleepTimeout { force: true },
            Request::SetSleepTimeout { minutes: 15 },
        ] {
            let resp = server2.dispatch(req);
            assert!(!resp.ok);
            assert!(server2.state.lock().unwrap().pending_device_op.is_none());
        }
        std::fs::remove_dir_all(&dir).ok();
        std::fs::remove_dir_all(&dir2).ok();
    }

    #[test]
    #[cfg(not(target_os = "windows"))]
    fn config_write_gate_blocks_new_models_and_unknown_model() {
        // Vader 4 Pro and unknown V1 devices: writes allowed
        // (previous behavior).
        assert!(device_op_write_gate_error(&state_with_device_type(Some(85))).is_none());
        assert!(device_op_write_gate_error(&state_with_device_type(Some(105))).is_none());
        assert!(device_op_write_gate_error(&state_with_device_type(Some(28))).is_none());
        // Apex 4 and Vader 3 Pro: config layout not verified — reads only.
        for t in [84u16, 80, 81] {
            let s = state_with_device_type(Some(t));
            assert!(
                device_op_write_gate_error(&s).is_some(),
                "device_type={t} должен блокировать запись"
            );
            assert!(
                device_op_gate_error(&s).is_none(),
                "device_type={t}: чтение должно оставаться доступным"
            );
        }
        // Vader 2 / 2 Pro: writes allowed — the full blob with read-back
        // was verified on hardware via the LED patch (2026-12-13).
        for t in [22u16, 20, 21, 23] {
            let s = state_with_device_type(Some(t));
            assert!(
                device_op_write_gate_error(&s).is_none(),
                "device_type={t}: запись должна быть разрешена"
            );
        }
        // Until a device info response arrives, writes are forbidden (we don't guess the model).
        let s = state_with_device_type(None);
        assert!(device_op_write_gate_error(&s).is_some());
        assert!(device_op_gate_error(&s).is_none());
        // Non-V1 and disconnected devices are already blocked by the common gate.
        let mut x = state_with_device_type(Some(85));
        x.device_kind = "xinput".to_string();
        assert!(device_op_write_gate_error(&x).is_some());
        assert!(device_op_gate_error(&x).is_some());
        let mut off = state_with_device_type(Some(85));
        off.device_connected = false;
        assert!(device_op_write_gate_error(&off).is_some());
    }

    /// Windows safety rule: every config/LED operation is blocked until the
    /// write path is verified on real hardware there — even for models whose
    /// Linux layout is confirmed.
    #[test]
    #[cfg(target_os = "windows")]
    fn windows_blocks_all_config_operations() {
        for t in [Some(85u16), Some(22), Some(84), None] {
            let s = state_with_device_type(t);
            assert!(device_op_gate_error(&s).is_some());
            assert!(device_op_write_gate_error(&s).is_some());
            assert!(device_op_sleep_gate_error(&s).is_some());
        }
    }

    #[test]
    fn resolve_profile_rumble_injects_library_patterns() {
        use input_engine::rumble::{
            RumbleBinding, RumbleMode, RumblePattern, RumblePatternLibrary, RumbleStep,
        };
        let recoil = RumblePattern {
            name: "recoil".into(),
            steps: vec![RumbleStep::Rumble {
                left: 200,
                right: 200,
                left_trigger: 0,
                right_trigger: 0,
                duration_ms: 60,
            }],
            looped: true,
            description: None,
        };
        // The profile references a pattern but does not embed it.
        let mut p = input_engine::profile::Profile::default();
        p.layers[0].rumble.insert(
            "RB".into(),
            RumbleBinding {
                pattern: "recoil".into(),
                mode: RumbleMode::WhileHeld,
            },
        );
        assert!(p.validate().is_err(), "без библиотеки ссылка не разрешена");
        let mut lib = RumblePatternLibrary::default();
        lib.upsert(recoil.clone());
        resolve_profile_rumble_with(&mut p, &lib);
        assert_eq!(p.rumble_patterns.len(), 1);
        assert!(p.validate().is_ok());
        // Repeated resolution does not duplicate.
        resolve_profile_rumble_with(&mut p, &lib);
        assert_eq!(p.rumble_patterns.len(), 1);
        // An embedded pattern overrides the library one.
        let mut p2 = input_engine::profile::Profile::default();
        p2.rumble_patterns.push(RumblePattern {
            name: "recoil".into(),
            steps: vec![RumbleStep::Pause { ms: 10 }],
            looped: false,
            description: None,
        });
        p2.layers[0].rumble.insert(
            "RB".into(),
            RumbleBinding {
                pattern: "recoil".into(),
                mode: RumbleMode::Toggle,
            },
        );
        resolve_profile_rumble_with(&mut p2, &lib);
        assert_eq!(p2.rumble_patterns.len(), 1, "встроенный не дублируется");
        assert!(
            !p2.rumble_patterns[0].looped,
            "встроенный перекрыл библиотеку"
        );
    }
}
