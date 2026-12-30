//! Shared daemon state: SharedState, device-op queue, rumble requests
//! and the event ring buffer helpers.

use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Instant;

use flystation_ipc::{DeviceInfo, InputEvent};

use super::{IpcServer, DEVICE_OP_TTL, INPUT_EVENT_CAP};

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

/// Buffer events newer than since_seq, in order of occurrence. The ring is
/// seq-ordered, so binary-search the first newer entry instead of scanning
/// (and filtering) the whole buffer on every poll.
pub(crate) fn events_since(s: &SharedState, since_seq: u64) -> Vec<InputEvent> {
    let start = s.input_events.partition_point(|e| e.seq <= since_seq);
    s.input_events.iter().skip(start).cloned().collect()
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
    pub led_blob: Option<Arc<Vec<u8>>>,
    pub device_blob: Option<Arc<Vec<u8>>>,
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
pub(crate) fn device_op_gate_error(s: &SharedState) -> Option<String> {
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
pub(crate) fn v1_model_from_state(s: &SharedState) -> Option<flydigi_proto::v1::V1Model> {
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
pub(crate) fn device_op_write_gate_error(s: &SharedState) -> Option<String> {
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
pub(crate) fn device_op_sleep_gate_error(s: &SharedState) -> Option<String> {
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
pub(crate) fn queue_device_op(s: &mut SharedState, op: DeviceConfigOp) {
    s.pending_device_op = Some(op);
    s.pending_device_op_queued_at = Some(Instant::now());
}

/// RAII counter of active IPC connections: the decrement is guaranteed even
/// if the handler panics (audit 2026-12-10).
pub(crate) struct ConnectionGuard {
    pub(crate) server: Arc<IpcServer>,
}

impl Drop for ConnectionGuard {
    fn drop(&mut self) {
        self.server
            .active_connections
            .fetch_sub(1, Ordering::SeqCst);
    }
}
