//! IPC-сервер демона: Unix-сокет, один запрос — один ответ (NDJSON).
//! Состояние демона (подключение, метрики, device info, pending rumble)
//! хранится в SharedState и обновляется из run_session.

use flystation_ipc::{DaemonStatus, DeviceInfo, MotionSettings, Request, Response};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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
}

pub struct IpcServer {
    listener: UnixListener,
    state: Arc<Mutex<SharedState>>,
    started: Instant,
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
        })
    }

    /// IPC живёт в отдельном потоке: главный цикл демона блокируется
    /// в run_session на всё время сессии, и poll оттуда не вызывался бы.
    pub fn spawn(self) {
        std::thread::spawn(move || loop {
            self.poll();
            std::thread::sleep(Duration::from_millis(10));
        });
    }

    pub fn poll(&self) {
        loop {
            match self.listener.accept() {
                Ok((stream, _)) => self.handle(stream),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(e) => {
                    tracing::warn!(error = %e, "IPC accept");
                    break;
                }
            }
        }
    }

    fn handle(&self, mut stream: UnixStream) {
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
        let mut reader = match stream.try_clone() {
            Ok(c) => BufReader::new(c),
            Err(_) => return,
        };
        let mut line = String::new();
        let response = match reader.read_line(&mut line) {
            Ok(0) => return,
            Ok(_) => match flystation_ipc::decode_request(&line) {
                Ok(req) => self.dispatch(req),
                Err(e) => Response::error(format!("неверный IPC-запрос: {e}")),
            },
            Err(e) => Response::error(format!("ошибка чтения IPC: {e}")),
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
                Ok(names) => Response::profiles(names),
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
                let pending = self
                    .state
                    .lock()
                    .ok()
                    .and_then(|s| s.pending_profile.clone());
                match pending {
                    Some(p) => Response::profile(p.name, p.toml),
                    None => {
                        Response::error("профиль не применён: сначала примените профиль (apply)")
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

/// Профиль слота 1..=4: файлы *.toml в каталоге профилей, отсортированные
/// по имени; слот — позиция в этом списке. Невалидный или отсутствующий
/// профиль возвращает None, демон при этом продолжает работу.
pub fn load_slot_profile(slot: usize) -> Option<PendingProfile> {
    if !(1..=4).contains(&slot) {
        return None;
    }
    let dir = profiles_dir();
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("toml"))
        .collect();
    paths.sort();
    let toml = std::fs::read_to_string(paths.get(slot - 1)?).ok()?;
    let profile = input_engine::profile::Profile::from_toml(&toml).ok()?;
    profile.validate().ok()?;
    Some(PendingProfile {
        name: profile.name,
        toml,
    })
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

fn list_profiles() -> std::io::Result<Vec<String>> {
    let dir = profiles_dir();
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut names = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().and_then(|e| e.to_str()) == Some("toml") {
            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                names.push(stem.to_string());
            }
        }
    }
    names.sort();
    Ok(names)
}
