//! Общий IPC-контракт FlyStation: демон, CLI и UI используют одни типы,
//! пути сокета/лока и формат сообщений.
//!
//! Транспорт на Linux — Unix-сокет в XDG_RUNTIME_DIR, сообщения —
//! newline-delimited JSON: один запрос на соединение, один ответ.

use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[cfg(unix)]
use std::io::{BufRead, BufReader};
#[cfg(unix)]
use std::os::unix::io::AsRawFd;
#[cfg(unix)]
use std::os::unix::net::UnixStream;

pub const PROTOCOL_VERSION: u16 = 1;
pub const SOCKET_FILE_NAME: &str = "flystation.sock";
pub const LOCK_FILE_NAME: &str = "flystation.lock";

/// Каталог runtime-файлов текущего пользователя.
pub fn runtime_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR") {
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    dirs::runtime_dir().unwrap_or_else(std::env::temp_dir)
}

pub fn socket_path() -> PathBuf {
    runtime_dir().join(SOCKET_FILE_NAME)
}

pub fn lock_path() -> PathBuf {
    runtime_dir().join(LOCK_FILE_NAME)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    Ping,
    Status,
    DeviceInfo,
    Rumble {
        left: u8,
        right: u8,
        left_trigger: u8,
        right_trigger: u8,
        duration_ms: u64,
    },
    /// Список профилей, известных демону (имена без расширения .toml).
    ListProfiles,
    /// Применить профиль: TOML-текст целиком, демон валидирует его сам
    /// через input-engine и ставит в pending для горячей замены в сессии.
    ApplyProfile {
        toml: String,
    },
    /// Имя активного профиля.
    CurrentProfile,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonStatus {
    pub protocol_version: u16,
    pub daemon_version: String,
    pub pid: u32,
    pub uptime_ms: u64,
    pub device_connected: bool,
    pub device_path: Option<String>,
    pub frames_hz: u64,
    pub latency_p50_us: u64,
    pub latency_p95_us: u64,
    pub latency_max_us: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub device_type: u16,
    pub firmware: u16,
    pub battery: u8,
    pub cpu: u8,
    pub connection: u8,
    pub sensor: u8,
    pub mac: [u8; 4],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Response {
    pub ok: bool,
    pub error: Option<String>,
    pub status: Option<DaemonStatus>,
    pub device_info: Option<DeviceInfo>,
    #[serde(default)]
    pub profiles: Option<Vec<String>>,
    #[serde(default)]
    pub profile_name: Option<String>,
}

impl Response {
    pub fn status(status: DaemonStatus) -> Self {
        Self {
            ok: true,
            error: None,
            status: Some(status),
            device_info: None,
            profiles: None,
            profile_name: None,
        }
    }

    pub fn device_info(info: DeviceInfo) -> Self {
        Self {
            ok: true,
            error: None,
            status: None,
            device_info: Some(info),
            profiles: None,
            profile_name: None,
        }
    }

    pub fn profiles(profiles: Vec<String>) -> Self {
        Self {
            ok: true,
            error: None,
            status: None,
            device_info: None,
            profiles: Some(profiles),
            profile_name: None,
        }
    }

    pub fn profile_name(name: String) -> Self {
        Self {
            ok: true,
            error: None,
            status: None,
            device_info: None,
            profiles: None,
            profile_name: Some(name),
        }
    }

    pub fn ok() -> Self {
        Self {
            ok: true,
            error: None,
            status: None,
            device_info: None,
            profiles: None,
            profile_name: None,
        }
    }

    pub fn error(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            error: Some(message.into()),
            status: None,
            device_info: None,
            profiles: None,
            profile_name: None,
        }
    }
}

pub fn encode_request(request: &Request) -> Result<String, serde_json::Error> {
    let mut line = serde_json::to_string(request)?;
    line.push('\n');
    Ok(line)
}

pub fn decode_request(line: &str) -> Result<Request, serde_json::Error> {
    serde_json::from_str(line.trim())
}

pub fn encode_response(response: &Response) -> Result<String, serde_json::Error> {
    let mut line = serde_json::to_string(response)?;
    line.push('\n');
    Ok(line)
}

pub fn decode_response(line: &str) -> Result<Response, serde_json::Error> {
    serde_json::from_str(line.trim())
}

/// Single-instance lock демона. Объект нужно держать живым весь жизненный
/// цикл процесса: на Unix lock снимается закрытием fd, а не удалением файла.
#[allow(dead_code)]
pub struct SingleInstance {
    file: File,
    path: PathBuf,
}

impl SingleInstance {
    pub fn acquire() -> io::Result<Self> {
        Self::acquire_at(&lock_path())
    }

    pub fn acquire_at(path: &Path) -> io::Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }

        #[cfg(unix)]
        {
            let mut file = OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(false)
                .open(path)?;
            let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
            if rc != 0 {
                let err = io::Error::last_os_error();
                if err.raw_os_error() == Some(libc::EWOULDBLOCK) {
                    return Err(io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        format!("flystationd уже запущен (lock: {})", path.display()),
                    ));
                }
                return Err(err);
            }
            file.set_len(0)?;
            writeln!(file, "{}", std::process::id())?;
            Ok(Self {
                file,
                path: path.to_path_buf(),
            })
        }

        #[cfg(not(unix))]
        {
            let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
            writeln!(file, "{}", std::process::id())?;
            Ok(Self {
                file,
                path: path.to_path_buf(),
            })
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn lock_file(&self) -> &File {
        &self.file
    }
}

#[cfg(not(unix))]
impl Drop for SingleInstance {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// Синхронный IPC-запрос к демону. Используется CLI и UI.
#[cfg(unix)]
pub fn request(request: &Request, timeout: Duration) -> io::Result<Response> {
    request_at(&socket_path(), request, timeout)
}

#[cfg(unix)]
pub fn request_at(path: &Path, request: &Request, timeout: Duration) -> io::Result<Response> {
    let mut stream = UnixStream::connect(path)?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    let payload = encode_request(request).map_err(io::Error::other)?;
    stream.write_all(payload.as_bytes())?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    if reader.read_line(&mut line)? == 0 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "демон закрыл IPC-соединение без ответа",
        ));
    }
    decode_response(&line).map_err(io::Error::other)
}

#[cfg(not(unix))]
pub fn request(_request: &Request, _timeout: Duration) -> io::Result<Response> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "IPC FlyStation пока реализован через Unix-сокеты",
    ))
}

pub fn daemon_available() -> bool {
    #[cfg(unix)]
    {
        matches!(request(&Request::Ping, Duration::from_millis(200)), Ok(response) if response.ok)
    }
    #[cfg(not(unix))]
    {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_response_json_roundtrip() {
        let request = Request::Rumble {
            left: 10,
            right: 20,
            left_trigger: 30,
            right_trigger: 40,
            duration_ms: 500,
        };
        let line = encode_request(&request).unwrap();
        assert!(line.ends_with('\n'));
        assert_eq!(decode_request(&line).unwrap(), request);

        let response = Response::error("test error");
        let line = encode_response(&response).unwrap();
        assert_eq!(decode_response(&line).unwrap(), response);
    }

    #[test]
    fn runtime_paths_use_flystation_names() {
        assert_eq!(socket_path().file_name().unwrap(), SOCKET_FILE_NAME);
        assert_eq!(lock_path().file_name().unwrap(), LOCK_FILE_NAME);
    }

    #[test]
    fn single_instance_lock_is_exclusive() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "flystation-ipc-test-{}-{nonce}.lock",
            std::process::id()
        ));
        let _ = fs::remove_file(&path);

        let first = SingleInstance::acquire_at(&path).unwrap();
        let second = SingleInstance::acquire_at(&path);
        assert!(second.is_err(), "второй экземпляр не должен получить lock");
        drop(first);

        let third = SingleInstance::acquire_at(&path).unwrap();
        drop(third);
        let _ = fs::remove_file(path);
    }
}
