//! IPC-сервер демона: Unix-сокет, один запрос — один ответ (NDJSON).
//! Состояние демона (подключение, метрики, device info, pending rumble)
//! хранится в SharedState и обновляется из run_session.

use flystation_ipc::{DaemonStatus, DeviceInfo, InputEvent, MotionSettings, Request, Response};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Максимальный размер одного IPC-запроса: TOML профиля с записанным
/// макросом (до ~4000 шагов) помещается с запасом; защита от
/// неограниченной аллокации (аудит P3).
/// Лимит размера запроса — общий с клиентами, из flystation-ipc (P1).
const MAX_REQUEST_BYTES: usize = flystation_ipc::MAX_REQUEST_BYTES;

/// Максимум одновременных IPC-соединений: лишние отклоняются сразу,
/// чтобы локальный процесс не мог исчерпать потоки демона (аудит P1).
const MAX_CONNECTIONS: usize = 16;

/// Кольцевой буфер событий кнопок для записи макросов: ~4096 переходов
/// (минуты активной игры). UI опрашивает буфер каждые 100 мс во время
/// записи, поэтому переполнение возможно только без записи.
pub const INPUT_EVENT_CAP: usize = 4096;

/// Mute вывода снимается сам через 10 с без продления: краш UI во время
/// записи макроса не оставляет виртуальные устройства заглушёнными.
pub const OUTPUT_MUTE_TTL_MS: u64 = 10_000;

pub fn now_wall_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Mute активен, пока не истёк дедлайн (настенные часы демона).
pub fn mute_active(until_ms: Option<u64>, now_ms: u64) -> bool {
    until_ms.map(|t| now_ms < t).unwrap_or(false)
}

/// Записать переход кнопки в кольцевой буфер сессии. Вызывается только
/// на изменениях (не каждый кадр) — аллокации вне горячего пути.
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

/// Записать снимок аналога (стики/триггеры) в тот же буфер. Вызывается
/// во время записи макроса с прореживанием по времени и deadband.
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

/// События буфера новее since_seq, в порядке возникновения.
fn events_since(s: &SharedState, since_seq: u64) -> Vec<InputEvent> {
    s.input_events
        .iter()
        .filter(|e| e.seq > since_seq)
        .cloned()
        .collect()
}

/// read_line с лимитом размера: строка длиннее cap — ошибка, а не
/// неограниченный рост буфера.
fn read_line_capped(
    reader: &mut BufReader<UnixStream>,
    cap: usize,
) -> std::io::Result<Option<String>> {
    let mut out: Vec<u8> = Vec::new();
    loop {
        let buf = reader.fill_buf()?;
        if buf.is_empty() {
            if out.is_empty() {
                return Ok(None);
            }
            return String::from_utf8(out).map(Some).map_err(|_| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "IPC-запрос не является валидным UTF-8",
                )
            });
        }
        if let Some(pos) = buf.iter().position(|b| *b == b'\n') {
            if out.len() + pos > cap {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "IPC-запрос слишком длинный",
                ));
            }
            out.extend_from_slice(&buf[..pos]);
            reader.consume(pos + 1);
            break;
        }
        if out.len() + buf.len() > cap {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "IPC-запрос слишком длинный",
            ));
        }
        out.extend_from_slice(buf);
        let n = buf.len();
        reader.consume(n);
    }
    String::from_utf8(out).map(Some).map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "IPC-запрос не является валидным UTF-8",
        )
    })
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
}

/// Операция с конфигом устройства для сессии демона (этап 6.5).
/// IPC только ставит её в очередь — сессия выполняет чтение/запись
/// на том же hidraw, что и ввод, чтобы не было двух владельцев HID.
/// Чтение/запись занимают секунды, поэтому ответ IPC — сразу, а
/// результат появляется в led_summary/device_summary/device_op_error.
#[derive(Debug, Clone)]
pub enum DeviceConfigOp {
    ReadLed,
    ReadDevice,
    SetLedSteady {
        rgb: [u8; 3],
        brightness: Option<u8>,
    },
    SetLedStreamlined {
        speed: u8,
        brightness: Option<u8>,
    },
}

#[derive(Debug, Default)]
pub struct SharedState {
    pub device_connected: bool,
    pub device_path: Option<String>,
    /// Тип подключённого устройства: "flydigi-v1" или "xinput".
    pub device_kind: String,
    pub frames_hz: u64,
    pub latency_p50_us: u64,
    pub latency_p95_us: u64,
    pub latency_max_us: u64,
    pub device_info: Option<DeviceInfo>,
    pub pending_rumble: Option<RumbleRequest>,
    pub active_profile_name: Option<String>,
    pub pending_profile: Option<PendingProfile>,
    pub live_state: Option<flystation_ipc::LiveState>,
    pub pending_device_op: Option<DeviceConfigOp>,
    pub led_summary: Option<String>,
    pub device_summary: Option<String>,
    pub device_op_error: Option<String>,
    pub device_op_busy: bool,
    /// Кольцевой буфер переходов кнопок (запись макросов) и счётчик seq.
    pub input_events: VecDeque<InputEvent>,
    pub input_event_seq: u64,
    /// Дедлайн mute вывода (настенные мс); None — вывод активен.
    pub output_mute_until_ms: Option<u64>,
}

pub struct IpcServer {
    listener: UnixListener,
    state: Arc<Mutex<SharedState>>,
    started: Instant,
    active_connections: AtomicUsize,
}

impl IpcServer {
    pub fn bind(state: Arc<Mutex<SharedState>>) -> anyhow::Result<Self> {
        let path = flystation_ipc::socket_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path)?;
        listener.set_nonblocking(true)?;
        tracing::info!(socket = %path.display(), "IPC-сервер запущен");
        Ok(Self {
            listener,
            state,
            started: Instant::now(),
            active_connections: AtomicUsize::new(0),
        })
    }

    /// IPC живёт в отдельном потоке: главный цикл демона блокируется
    /// в run_session на всё время сессии, и poll оттуда не вызывался бы.
    pub fn spawn(self) {
        let server = Arc::new(self);
        let s = server.clone();
        std::thread::spawn(move || loop {
            s.poll();
            std::thread::sleep(Duration::from_millis(10));
        });
    }

    /// Каждое соединение — в отдельном потоке: медленный клиент (таймаут
    /// чтения до 2 с) не блокирует запросы остальных клиентов (аудит P3).
    pub fn poll(self: &Arc<Self>) {
        loop {
            match self.listener.accept() {
                Ok((stream, _)) => {
                    if self.active_connections.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
                        self.active_connections.fetch_sub(1, Ordering::SeqCst);
                        tracing::warn!("IPC: лимит соединений достигнут, соединение отклонено");
                        continue;
                    }
                    let server = self.clone();
                    std::thread::spawn(move || {
                        server.handle(stream);
                        server.active_connections.fetch_sub(1, Ordering::SeqCst);
                    });
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(e) => {
                    tracing::warn!(error = %e, "IPC accept");
                    break;
                }
            }
        }
    }

    fn handle(&self, mut stream: UnixStream) {
        // P1: проверяем peer credentials сокета — чужой uid не наш клиент.
        // `UnixStream::peer_cred` на stable недоступен, читаем SO_PEERCRED
        // напрямую через libc. Сокет и так лежит в XDG_RUNTIME_DIR (0700),
        // это второй рубеж.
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
            if rc == 0 {
                let own_uid = std::fs::metadata(flystation_ipc::socket_path())
                    .map(|m| m.uid())
                    .unwrap_or(cred.uid);
                if cred.uid != own_uid {
                    tracing::warn!(
                        uid = cred.uid,
                        "IPC: отклонено соединение от чужого пользователя"
                    );
                    return;
                }
            }
        }
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
        let mut reader = match stream.try_clone() {
            Ok(c) => BufReader::new(c),
            Err(_) => return,
        };
        let line = match read_line_capped(&mut reader, MAX_REQUEST_BYTES) {
            Ok(Some(line)) => line,
            Ok(None) => return,
            Err(e) => {
                let response = Response::error(format!("ошибка чтения IPC: {e}"));
                if let Ok(payload) = flystation_ipc::encode_response(&response) {
                    let _ = stream.write_all(payload.as_bytes());
                }
                return;
            }
        };
        let response = match flystation_ipc::decode_request(&line) {
            Ok(req) => self.dispatch(req),
            Err(e) => Response::error(format!("неверный IPC-запрос: {e}")),
        };
        if let Ok(payload) = flystation_ipc::encode_response(&response) {
            let _ = stream.write_all(payload.as_bytes());
        }
    }

    fn dispatch(&self, req: Request) -> Response {
        match req {
            Request::Ping => Response::ok(),
            Request::Status => Response::status(self.status()),
            Request::DeviceInfo => {
                let info = self.state.lock().ok().and_then(|s| s.device_info.clone());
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
                let name = self
                    .state
                    .lock()
                    .ok()
                    .and_then(|s| s.active_profile_name.clone());
                match name {
                    Some(name) => Response::profile_name(name),
                    None => {
                        Response::error("профиль не применён: активен passthrough по умолчанию")
                    }
                }
            }
            Request::ApplyProfile { toml } => {
                let profile = match input_engine::profile::Profile::from_toml(&toml) {
                    Ok(p) => p,
                    Err(e) => return Response::error(format!("неверный профиль: {e}")),
                };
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
                            if kind == "xinput" {
                                "XInput Controller"
                            } else {
                                "Vader 4 Pro"
                            }
                        ));
                    }
                }
                match self.state.lock() {
                    Ok(mut s) => {
                        s.pending_profile = Some(PendingProfile {
                            name: profile.name.clone(),
                            toml,
                        });
                        Response::profile_name(profile.name)
                    }
                    Err(_) => Response::error("IPC-состояние недоступно"),
                }
            }
            Request::SaveProfile { toml } => {
                let profile = match input_engine::profile::Profile::from_toml(&toml) {
                    Ok(p) => p,
                    Err(e) => return Response::error(format!("неверный профиль: {e}")),
                };
                if let Err(e) = profile.validate() {
                    return Response::error(format!("профиль не прошёл валидацию: {e}"));
                }
                match save_profile_toml(&profile.name, &toml) {
                    Ok(()) => Response::profile_name(profile.name),
                    Err(e) => Response::error(format!("не удалось сохранить профиль: {e}")),
                }
            }
            Request::GetNamedProfile { name } => match read_profile_toml(&name) {
                Ok((profile_name, toml)) => Response::profile(profile_name, toml),
                Err(e) => Response::error(e),
            },
            Request::DeleteProfile { name } => {
                let active = self
                    .state
                    .lock()
                    .ok()
                    .and_then(|s| s.active_profile_name.clone());
                match delete_profile_toml(&name, active.as_deref()) {
                    Ok(()) => Response::ok(),
                    Err(e) => Response::error(e),
                }
            }
            Request::GetLedConfig { force } => match self.state.lock() {
                Ok(mut s) => {
                    if force {
                        s.led_summary = None;
                        s.device_op_error = None;
                    }
                    if let Some(summary) = s.led_summary.clone() {
                        Response::led_summary(summary)
                    } else if let Some(e) = s.device_op_error.take() {
                        Response::error(e)
                    } else {
                        if s.pending_device_op.is_none() && !s.device_op_busy {
                            s.pending_device_op = Some(DeviceConfigOp::ReadLed);
                        }
                        Response::error("LED читается из устройства, повторите через секунду")
                    }
                }
                Err(_) => Response::error("IPC-состояние недоступно"),
            },
            Request::GetDeviceConfig { force } => match self.state.lock() {
                Ok(mut s) => {
                    if force {
                        s.device_summary = None;
                        s.device_op_error = None;
                    }
                    if let Some(summary) = s.device_summary.clone() {
                        Response::device_summary(summary)
                    } else if let Some(e) = s.device_op_error.take() {
                        Response::error(e)
                    } else {
                        if s.pending_device_op.is_none() && !s.device_op_busy {
                            s.pending_device_op = Some(DeviceConfigOp::ReadDevice);
                        }
                        Response::error("конфиг читается из устройства, повторите через секунду")
                    }
                }
                Err(_) => Response::error("IPC-состояние недоступно"),
            },
            Request::SetLedSteady { rgb, brightness } => {
                if let Some(b) = brightness {
                    if b > 100 {
                        return Response::error("яркость вне диапазона 0..=100");
                    }
                }
                match self.state.lock() {
                    Ok(mut s) => {
                        if s.device_op_busy || s.pending_device_op.is_some() {
                            Response::error("операция с устройством уже выполняется, подождите")
                        } else {
                            s.led_summary = None;
                            s.device_op_error = None;
                            s.pending_device_op =
                                Some(DeviceConfigOp::SetLedSteady { rgb, brightness });
                            Response::ok()
                        }
                    }
                    Err(_) => Response::error("IPC-состояние недоступно"),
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
                        if s.device_op_busy || s.pending_device_op.is_some() {
                            Response::error("операция с устройством уже выполняется, подождите")
                        } else {
                            s.led_summary = None;
                            s.device_op_error = None;
                            s.pending_device_op =
                                Some(DeviceConfigOp::SetLedStreamlined { speed, brightness });
                            Response::ok()
                        }
                    }
                    Err(_) => Response::error("IPC-состояние недоступно"),
                }
            }
            Request::GetProfile => {
                let (pending, kind) = self
                    .state
                    .lock()
                    .ok()
                    .map(|s| (s.pending_profile.clone(), s.device_kind.clone()))
                    .unwrap_or_default();
                // Pending отдаём только если движок реально его применил:
                // чужой или непарсящийся профиль сессия отклоняет в пользу
                // default для подключённого типа.
                let usable = pending.and_then(|p| {
                    let profile = input_engine::profile::Profile::from_toml(&p.toml).ok()?;
                    if input_engine::profile::profile_matches_connected(&profile.device, &kind) {
                        Some(p)
                    } else {
                        None
                    }
                });
                match usable {
                    Some(p) => Response::profile(p.name, p.toml),
                    None => {
                        // Ничего применимого нет — активен passthrough-default
                        // для подключённого типа; UI может редактировать и
                        // применить его (аудит P3).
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
                let live = self.state.lock().ok().and_then(|s| s.live_state.clone());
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
                let mut profile = match self.current_profile() {
                    Ok(p) => p,
                    Err(e) => return Response::error(e),
                };
                if let Ok(s) = self.state.lock() {
                    let kind = s.device_kind.clone();
                    if !input_engine::profile::profile_matches_connected(&profile.device, &kind) {
                        return Response::error(format!(
                            "профиль '{}' создан для {} и не подходит для подключённого геймпада ({})",
                            profile.name,
                            input_engine::profile::device_label(&profile.device),
                            if kind == "xinput" {
                                "XInput Controller"
                            } else {
                                "Vader 4 Pro"
                            }
                        ));
                    }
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
                match self.state.lock() {
                    Ok(mut s) => {
                        s.pending_profile = Some(PendingProfile {
                            name: profile.name.clone(),
                            toml,
                        });
                        s.active_profile_name = Some(profile.name.clone());
                        Response::motion_settings(settings)
                    }
                    Err(_) => Response::error("IPC-состояние недоступно"),
                }
            }
        }
    }

    /// Активный профиль демона: последний применённый (pending хранит его
    /// TOML и после горячей замены в сессии).
    fn current_profile(&self) -> Result<input_engine::profile::Profile, String> {
        let pending = self
            .state
            .lock()
            .ok()
            .and_then(|s| s.pending_profile.clone());
        let pending = pending
            .ok_or_else(|| "профиль не применён: сначала примените профиль (apply)".to_string())?;
        let profile = input_engine::profile::Profile::from_toml(&pending.toml)
            .map_err(|e| format!("активный профиль не парсится: {e}"))?;
        profile.validate()?;
        Ok(profile)
    }

    pub fn status(&self) -> DaemonStatus {
        let s = self.state.lock().ok();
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
            latency_p50_us: s.as_ref().map(|v| v.latency_p50_us).unwrap_or(0),
            latency_p95_us: s.as_ref().map(|v| v.latency_p95_us).unwrap_or(0),
            latency_max_us: s.as_ref().map(|v| v.latency_max_us).unwrap_or(0),
        }
    }
}

/// Каталог пользовательских профилей: ~/.config/flystation/profiles.
pub fn profiles_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(flystation_ipc::runtime_dir)
        .join("flystation")
        .join("profiles")
}

/// Профиль слота 1..=4. Приоритет — явное сопоставление в
/// ~/.config/flystation/slots.toml (`slot1 = "stem"` и т.д., аудит P3:
/// позиция в списке молча сдвигалась при добавлении профиля). Без
/// записи/файла — fallback: позиция в отсортированном списке *.toml
/// (обратная совместимость). Невалидный или отсутствующий профиль
/// возвращает None, демон при этом продолжает работу.
pub fn load_slot_profile(slot: usize) -> Option<PendingProfile> {
    if !(1..=4).contains(&slot) {
        return None;
    }
    let dir = profiles_dir();
    let path = resolve_slot_path(&dir, slot)?;
    let toml = std::fs::read_to_string(path).ok()?;
    let profile = input_engine::profile::Profile::from_toml(&toml).ok()?;
    profile.validate().ok()?;
    Some(PendingProfile {
        name: profile.name,
        toml,
    })
}

/// Файл профиля для слота: явный маппинг slots.toml, иначе позиция
/// в отсортированном списке. Чистая функция от каталога — тестируема.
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

/// Сохранить TOML профиля в каталог профилей. Если файл с таким именем
/// профиля уже есть — перезаписывается он, иначе создаётся `<name>.toml`
/// (в имени файла недопустимые символы заменяются на `-`).
fn save_profile_toml(name: &str, toml: &str) -> std::io::Result<()> {
    let dir = profiles_dir();
    std::fs::create_dir_all(&dir)?;
    let mut target: Option<PathBuf> = None;
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("toml") {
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
    std::fs::write(path, toml)
}

/// Путь файла профиля по stem из ListProfiles. Stem приходит от
/// клиента, поэтому запрещаем разделители путей и `..`: файл всегда
/// остаётся внутри каталога профилей.
fn profile_file_path(stem: &str) -> Option<PathBuf> {
    if stem.is_empty() || stem.contains('/') || stem.contains('\\') || stem.contains("..") {
        return None;
    }
    Some(profiles_dir().join(format!("{stem}.toml")))
}

/// Прочитать и провалидировать профиль по stem; возвращает имя
/// профиля из его TOML и сам TOML-текст.
fn read_profile_toml(stem: &str) -> Result<(String, String), String> {
    let path =
        profile_file_path(stem).ok_or_else(|| format!("недопустимое имя профиля: {stem}"))?;
    let toml = std::fs::read_to_string(&path)
        .map_err(|e| format!("не удалось прочитать профиль {stem}: {e}"))?;
    let profile = input_engine::profile::Profile::from_toml(&toml)
        .map_err(|e| format!("неверный профиль {stem}: {e}"))?;
    profile.validate()?;
    Ok((profile.name, toml))
}

/// Удалить файл профиля по stem. Активный профиль удалять нельзя:
/// сначала применяется другой.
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
    let dir = profiles_dir();
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut summaries = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().and_then(|e| e.to_str()) == Some("toml") {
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
    fn slot_mapping_explicit_over_position() {
        let base = tmp_base("slots");
        let dir = base.join("profiles");
        for name in ["a", "b", "c"] {
            std::fs::write(dir.join(format!("{name}.toml")), "x").unwrap();
        }
        // Без slots.toml — позиция в отсортированном списке.
        assert_eq!(resolve_slot_path(&dir, 1), Some(dir.join("a.toml")));
        assert_eq!(resolve_slot_path(&dir, 3), Some(dir.join("c.toml")));
        // Явный маппинг важнее позиции; добавление профиля не сдвигает слоты.
        std::fs::write(base.join("slots.toml"), "slot1 = \"c\"\nslot2 = \"a\"\n").unwrap();
        std::fs::write(dir.join("0-new.toml"), "x").unwrap();
        assert_eq!(resolve_slot_path(&dir, 1), Some(dir.join("c.toml")));
        assert_eq!(resolve_slot_path(&dir, 2), Some(dir.join("a.toml")));
        // Слот без записи — fallback на позицию.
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
        let (writer, reader) = UnixStream::pair().unwrap();
        let mut writer = writer;
        let mut reader = BufReader::new(reader);
        writer.write_all(b"{\"type\":\"ping\"}\n").unwrap();
        assert_eq!(
            read_line_capped(&mut reader, 1024).unwrap().unwrap(),
            "{\"type\":\"ping\"}"
        );
        // Строка без newline длиннее лимита — ошибка, не рост буфера.
        writer.write_all(&vec![b'x'; 2048]).unwrap();
        assert!(read_line_capped(&mut reader, 1024).is_err());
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
        // Кольцевой буфер: старые события вытесняются, seq растёт.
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
}
