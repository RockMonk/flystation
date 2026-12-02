//! IPC-сервер демона: Unix-сокет, один запрос — один ответ (NDJSON).
//! Состояние демона (подключение, метрики, device info, pending rumble)
//! хранится в SharedState и обновляется из run_session.

use flystation_ipc::{DaemonStatus, DeviceInfo, Request, Response};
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
        }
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
