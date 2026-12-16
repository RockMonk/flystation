//! Общий IPC-контракт FlyStation: демон, CLI и UI используют одни типы,
//! пути сокета/лока и формат сообщений.
//!
//! Транспорт на Linux — Unix-сокет в XDG_RUNTIME_DIR, сообщения —
//! newline-delimited JSON: один запрос на соединение, один ответ.

use input_engine::gyro::GyroSettings;
use input_engine::profile::Profile;
use input_engine::rumble::RumblePattern;
use input_engine::stick_mouse::{MouseToStickSettings, StickToMouseSettings};
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;
#[cfg(unix)]
use std::time::Instant;

#[cfg(unix)]
use std::io::{BufRead, BufReader};
#[cfg(unix)]
use std::os::unix::io::AsRawFd;
#[cfg(unix)]
use std::os::unix::net::UnixStream;

pub const PROTOCOL_VERSION: u16 = 1;
/// Максимальный размер одного IPC-запроса в байтах (P1): общий лимит
/// для демона (read_line_capped) и клиентов (проверка перед отправкой),
/// чтобы обе стороны не расходились в цифрах.
pub const MAX_REQUEST_BYTES: usize = 256 * 1024;
/// Максимальный размер одного IPC-ответа в байтах (аудит 2026-12-10):
/// клиент читает ответ с этим капом вместо неограниченного `read_line` —
/// поток без newline от битого/подменённого демона не растит память.
pub const MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
pub const SOCKET_FILE_NAME: &str = "flystation.sock";
pub const LOCK_FILE_NAME: &str = "flystation.lock";

/// Каталог runtime-файлов текущего пользователя.
pub fn runtime_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR") {
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    if let Some(dir) = dirs::runtime_dir() {
        return dir;
    }
    // Аудит 2026-12-10: без XDG_RUNTIME_DIR раньше был предсказуемый путь
    // прямо в общем /tmp. Теперь — per-uid подкаталог temp (демон создаёт
    // его с режимом 0700, см. IpcServer::bind).
    #[cfg(unix)]
    {
        let uid = unsafe { libc::getuid() };
        fallback_runtime_dir(std::env::temp_dir(), uid)
    }
    #[cfg(not(unix))]
    {
        std::env::temp_dir()
    }
}

#[allow(dead_code)] // на не-unix используется только тестом
fn fallback_runtime_dir(temp: PathBuf, uid: u32) -> PathBuf {
    temp.join(format!("flystation-{uid}"))
}

pub fn socket_path() -> PathBuf {
    runtime_dir().join(SOCKET_FILE_NAME)
}

pub fn lock_path() -> PathBuf {
    runtime_dir().join(LOCK_FILE_NAME)
}

/// Допустимые частоты хост-опроса геймпада демоном (Гц); 0 — авто
/// (нативная частота потока устройства). Сам Flydigi частоту своего
/// стрима не меняет: ограничение задаёт демон прореживанием потока.
pub const POLLING_RATES_HZ: [u16; 4] = [125, 250, 500, 1000];

/// Валидна ли запрошенная частота опроса (0 = авто разрешён).
pub fn polling_rate_valid(hz: u16) -> bool {
    hz == 0 || POLLING_RATES_HZ.contains(&hz)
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
    /// Настройки gyro/mouse активного профиля.
    GetMotionSettings,
    /// Заменить настройки gyro/mouse активного профиля: демон валидирует,
    /// сохраняет TOML и применяет на лету через pending-профиль.
    SetMotionSettings {
        settings: MotionSettings,
    },
    /// Полный активный профиль демона: имя и TOML-текст. Нужен UI как
    /// исходник для DraftConfig редакторов фаз 6.2-6.4.
    GetProfile,
    /// Последнее живое состояние пада из сессии демона (кнопки, стики,
    /// триггеры, gyro, активный слой). Только для визуализации в UI:
    /// опрос 10-20 Гц, никакой логики ремапа на этих данных нет.
    GetLiveState,
    /// Сохранить профиль в файл каталога профилей БЕЗ применения:
    /// демон валидирует TOML и пишет его, активный профиль не меняется.
    /// Применение — отдельный запрос ApplyProfile.
    SaveProfile {
        toml: String,
    },
    /// Профиль по имени файла (stem из ListProfiles) из каталога
    /// профилей: демон читает TOML, парсит и валидирует его и отдаёт
    /// имя профиля и TOML-текст. Нужен UI для применения, дублирования
    /// и экспорта профилей из списка.
    GetNamedProfile {
        name: String,
    },
    /// Удалить профиль по имени файла (stem из ListProfiles). Демон
    /// отказывает в удалении активного профиля.
    DeleteProfile {
        name: String,
    },
    /// Текущий LED-конфиг устройства: демон ставит операцию чтения
    /// в очередь сессии (config_id = 0, как в CLI фазы 5) и отдаёт
    /// последнее прочитанное состояние в Response::led_summary.
    /// force=true — перечитать с устройства заново, сбросив кэш.
    GetLedConfig {
        force: bool,
    },
    /// Основной config-блоб устройства (только чтение): версия,
    /// кривые, моторы и motion одной сводкой в device_summary.
    /// force=true — перечитать с устройства заново, сбросив кэш.
    GetDeviceConfig {
        force: bool,
    },
    /// LED steady одним цветом: запись в сессии демона по
    /// safety-модели фазы 5 (бэкап → запись → read-back → откат).
    SetLedSteady {
        rgb: [u8; 3],
        brightness: Option<u8>,
    },
    /// LED streamlined: скорость 0..=100, запись — та же safety-модель.
    SetLedStreamlined {
        speed: u8,
        brightness: Option<u8>,
    },
    /// Сырой config-блоб устройства (LED или основной) через сессию
    /// демона: демон ставит чтение в очередь, сырой блоб возвращается
    /// в `Response::device_blob`. force=true — перечитать с устройства
    /// в обход кэша. Нужен CLI для прямого чтения/записи через демона
    /// (прямая запись CLI удалена в аудите 2026-12-10, этап 2).
    GetDeviceBlob {
        led: bool,
        force: bool,
    },
    /// Записать сырой config-блоб через сессию демона по полной
    /// safety-модели (бэкап → запись → read-back → откат, журнал
    /// намерения). Ответ ok — операция поставлена в очередь; итог
    /// клиент поллит GetLedConfig/GetDeviceConfig.
    SetDeviceBlob {
        led: bool,
        blob: Vec<u8>,
    },
    /// События кнопок из кольцевого буфера сессии (запись макросов):
    /// все события с seq > since_seq, в порядке возникновения.
    /// since_seq = 0 — весь буфер (UI отсекает историю по timestamp).
    GetInputEvents {
        since_seq: u64,
    },
    /// Заглушить вывод движка в виртуальные устройства (на время записи
    /// макроса нажатия не должны уходить в систему). Демон сам снимает
    /// mute через 10 с без продления — защита от краша UI.
    SetOutputMute {
        muted: bool,
    },
    /// Установить частоту хост-опроса геймпада демоном (Гц):
    /// 0 — авто (нативный поток), иначе одно из POLLING_RATES_HZ.
    /// Применяется сессиями Flydigi V1 (hidraw) и XInput (evdev):
    /// цикл демона пейсится на заданную частоту. Для Switch Pro
    /// значение сохраняется, но поток не прореживается.
    SetPollingRate {
        hz: u16,
    },
    /// Глобальная библиотека паттернов вибрации: вернуть список.
    ListRumblePatterns,
    /// Сохранить/обновить паттерн в глобальной библиотеке (upsert по имени).
    SaveRumblePattern {
        pattern: RumblePattern,
    },
    /// Удалить паттерн из глобальной библиотеки по имени.
    DeleteRumblePattern {
        name: String,
    },
    /// Превью паттерна вибрации: плеер крутится до StopRumblePreview
    /// (looped) или до завершения (один раз). События идут в микшер.
    TestRumblePattern {
        steps: Vec<input_engine::rumble::RumbleStep>,
        looped: bool,
    },
    /// Остановить превью паттерна вибрации.
    StopRumblePreview,
}

/// Настройки движения активного профиля: gyro, stick→mouse и mouse→stick.
/// Поля — те же типы, что в модели профиля input-engine, поэтому roundtrip
/// через TOML профиля не теряет значений.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MotionSettings {
    pub gyro: GyroSettings,
    pub stick_to_mouse: StickToMouseSettings,
    pub mouse_to_stick: MouseToStickSettings,
}

impl From<&Profile> for MotionSettings {
    fn from(profile: &Profile) -> Self {
        Self {
            gyro: profile.gyro.clone(),
            stick_to_mouse: profile.stick_to_mouse,
            mouse_to_stick: profile.mouse_to_stick,
        }
    }
}

impl MotionSettings {
    /// Валидация диапазонов — та же, что при загрузке профиля.
    pub fn validate(&self) -> Result<(), String> {
        if !self.gyro.is_valid() {
            return Err("невалидные настройки gyro".into());
        }
        if !self.stick_to_mouse.is_valid() {
            return Err("невалидные настройки stick_to_mouse".into());
        }
        if !self.mouse_to_stick.is_valid() {
            return Err("невалидные настройки mouse_to_stick".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonStatus {
    pub protocol_version: u16,
    pub daemon_version: String,
    pub pid: u32,
    pub uptime_ms: u64,
    pub device_connected: bool,
    pub device_path: Option<String>,
    /// Тип подключённого устройства: "flydigi-v1" или "xinput".
    /// Пустая строка — устройство не подключено или старый демон.
    #[serde(default)]
    pub device_kind: String,
    pub frames_hz: u64,
    /// Установленная частота хост-опроса (Гц); 0 — авто.
    #[serde(default)]
    pub polling_rate_hz: u16,
    pub latency_p50_us: u64,
    pub latency_p95_us: u64,
    pub latency_max_us: u64,
}

/// Живое состояние пада для монитора ввода в UI. Кнопки — именами из
/// input_engine::engine::ALL_BUTTONS (A, B, M1, LT и т.д.), без зависимости
/// IPC-крейта от bitflags flydigi-proto.
/// Открытое radial-меню (Фаза 4b) для оверлея в UI: имя меню,
/// подписи секторов по порядку и выбранный сектор (None — стик
/// в мёртвой зоне). Пустой None в LiveState — меню закрыто.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RadialLive {
    pub name: String,
    pub labels: Vec<String>,
    pub selected: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveState {
    pub buttons: Vec<String>,
    pub hat: String,
    pub lx: i16,
    pub ly: i16,
    pub rx: i16,
    pub ry: i16,
    pub lt: u8,
    pub rt: u8,
    pub gyro: [f32; 3],
    pub accel: [f32; 3],
    pub battery: Option<u8>,
    pub active_layer: String,
    pub timestamp_ms: u64,
    /// Открытое radial-меню; отсутствует у старых демонов.
    #[serde(default)]
    pub radial_menu: Option<RadialLive>,
}

/// Снимок аналоговых осей для записи макросов (стики/триггеры).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnalogSample {
    pub lx: i16,
    pub ly: i16,
    pub rx: i16,
    pub ry: i16,
    pub lt: u8,
    pub rt: u8,
}

/// Событие ввода из сессии демона для записи макросов: переход кнопки
/// (button/pressed) либо снимок аналога (analog, button пустой).
/// seq монотонно растёт в пределах процесса демона; timestamp_ms —
/// настенные часы демона (SystemTime), как в LiveState.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputEvent {
    pub seq: u64,
    pub timestamp_ms: u64,
    pub button: String,
    pub pressed: bool,
    /// Some — аналоговый снимок; None — переход кнопки.
    #[serde(default)]
    pub analog: Option<AnalogSample>,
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

/// Сводка профиля для списка в UI: stem файла, имя из TOML и тип
/// геймпада (`Profile.device`), чтобы UI мог запретить применение
/// профиля, созданного для другого геймпада, и показать его схему
/// только для просмотра.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileSummary {
    pub stem: String,
    pub name: String,
    pub device: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Response {
    pub ok: bool,
    pub error: Option<String>,
    pub status: Option<DaemonStatus>,
    pub device_info: Option<DeviceInfo>,
    #[serde(default)]
    pub profiles: Option<Vec<String>>,
    #[serde(default)]
    pub profile_summaries: Option<Vec<ProfileSummary>>,
    #[serde(default)]
    pub profile_name: Option<String>,
    #[serde(default)]
    pub motion_settings: Option<MotionSettings>,
    #[serde(default)]
    pub profile_toml: Option<String>,
    #[serde(default)]
    pub live_state: Option<LiveState>,
    /// Человекочитаемая сводка LED-конфига из сессии демона.
    #[serde(default)]
    pub led_summary: Option<String>,
    /// Человекочитаемая сводка основного конфига устройства.
    #[serde(default)]
    pub device_summary: Option<String>,
    /// События кнопок для записи макросов (GetInputEvents).
    #[serde(default)]
    pub input_events: Option<Vec<InputEvent>>,
    /// Сырой config-блоб устройства (GetDeviceBlob, этап 2 аудита).
    #[serde(default)]
    pub device_blob: Option<Vec<u8>>,
    /// Глобальная библиотека паттернов вибрации (ListRumblePatterns).
    #[serde(default)]
    pub rumble_patterns: Option<Vec<RumblePattern>>,
}

impl Response {
    pub fn status(status: DaemonStatus) -> Self {
        Self {
            ok: true,
            error: None,
            status: Some(status),
            device_info: None,
            profiles: None,
            profile_summaries: None,
            profile_name: None,
            motion_settings: None,
            profile_toml: None,
            live_state: None,
            led_summary: None,
            device_summary: None,
            input_events: None,
            device_blob: None,
            rumble_patterns: None,
        }
    }

    pub fn device_info(info: DeviceInfo) -> Self {
        Self {
            ok: true,
            error: None,
            status: None,
            device_info: Some(info),
            profiles: None,
            profile_summaries: None,
            profile_name: None,
            motion_settings: None,
            profile_toml: None,
            live_state: None,
            led_summary: None,
            device_summary: None,
            input_events: None,
            device_blob: None,
            rumble_patterns: None,
        }
    }

    pub fn profile_summaries(summaries: Vec<ProfileSummary>) -> Self {
        Self {
            ok: true,
            error: None,
            status: None,
            device_info: None,
            profiles: None,
            profile_summaries: Some(summaries),
            profile_name: None,
            motion_settings: None,
            profile_toml: None,
            live_state: None,
            led_summary: None,
            device_summary: None,
            input_events: None,
            device_blob: None,
            rumble_patterns: None,
        }
    }

    pub fn profiles(profiles: Vec<String>) -> Self {
        Self {
            ok: true,
            error: None,
            status: None,
            device_info: None,
            profiles: Some(profiles),
            profile_summaries: None,
            profile_name: None,
            motion_settings: None,
            profile_toml: None,
            live_state: None,
            led_summary: None,
            device_summary: None,
            input_events: None,
            device_blob: None,
            rumble_patterns: None,
        }
    }

    pub fn rumble_patterns(patterns: Vec<RumblePattern>) -> Self {
        Self {
            ok: true,
            error: None,
            status: None,
            device_info: None,
            profiles: None,
            profile_summaries: None,
            profile_name: None,
            motion_settings: None,
            profile_toml: None,
            live_state: None,
            led_summary: None,
            device_summary: None,
            input_events: None,
            device_blob: None,
            rumble_patterns: Some(patterns),
        }
    }

    pub fn profile_name(name: String) -> Self {
        Self {
            ok: true,
            error: None,
            status: None,
            device_info: None,
            profiles: None,
            profile_summaries: None,
            profile_name: Some(name),
            motion_settings: None,
            profile_toml: None,
            live_state: None,
            led_summary: None,
            device_summary: None,
            input_events: None,
            device_blob: None,
            rumble_patterns: None,
        }
    }

    pub fn motion_settings(settings: MotionSettings) -> Self {
        Self {
            ok: true,
            error: None,
            status: None,
            device_info: None,
            profiles: None,
            profile_summaries: None,
            profile_name: None,
            motion_settings: Some(settings),
            profile_toml: None,
            live_state: None,
            led_summary: None,
            device_summary: None,
            input_events: None,
            device_blob: None,
            rumble_patterns: None,
        }
    }

    pub fn profile(name: String, toml: String) -> Self {
        Self {
            ok: true,
            error: None,
            status: None,
            device_info: None,
            profiles: None,
            profile_summaries: None,
            profile_name: Some(name),
            motion_settings: None,
            profile_toml: Some(toml),
            live_state: None,
            led_summary: None,
            device_summary: None,
            input_events: None,
            device_blob: None,
            rumble_patterns: None,
        }
    }

    pub fn live_state(state: LiveState) -> Self {
        Self {
            ok: true,
            error: None,
            status: None,
            device_info: None,
            profiles: None,
            profile_summaries: None,
            profile_name: None,
            motion_settings: None,
            profile_toml: None,
            live_state: Some(state),
            led_summary: None,
            device_summary: None,
            input_events: None,
            device_blob: None,
            rumble_patterns: None,
        }
    }

    pub fn led_summary(summary: String) -> Self {
        Self {
            ok: true,
            error: None,
            status: None,
            device_info: None,
            profiles: None,
            profile_summaries: None,
            profile_name: None,
            motion_settings: None,
            profile_toml: None,
            live_state: None,
            led_summary: Some(summary),
            device_summary: None,
            input_events: None,
            device_blob: None,
            rumble_patterns: None,
        }
    }

    pub fn device_summary(summary: String) -> Self {
        Self {
            ok: true,
            error: None,
            status: None,
            device_info: None,
            profiles: None,
            profile_summaries: None,
            profile_name: None,
            motion_settings: None,
            profile_toml: None,
            live_state: None,
            led_summary: None,
            device_summary: Some(summary),
            input_events: None,
            device_blob: None,
            rumble_patterns: None,
        }
    }

    pub fn input_events(events: Vec<InputEvent>) -> Self {
        Self {
            input_events: Some(events),
            ..Self::ok()
        }
    }

    pub fn device_blob(blob: Vec<u8>) -> Self {
        Self {
            device_blob: Some(blob),
            ..Self::ok()
        }
    }

    pub fn ok() -> Self {
        Self {
            ok: true,
            error: None,
            status: None,
            device_info: None,
            profiles: None,
            profile_summaries: None,
            profile_name: None,
            motion_settings: None,
            profile_toml: None,
            live_state: None,
            led_summary: None,
            device_summary: None,
            input_events: None,
            device_blob: None,
            rumble_patterns: None,
        }
    }

    pub fn error(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            error: Some(message.into()),
            status: None,
            device_info: None,
            profiles: None,
            profile_summaries: None,
            profile_name: None,
            motion_settings: None,
            profile_toml: None,
            live_state: None,
            led_summary: None,
            device_summary: None,
            input_events: None,
            device_blob: None,
            rumble_patterns: None,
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

/// Чтение одной NDJSON-строки с капом размера и общим дедлайном
/// (аудит 2026-12-10): поток без newline не растит буфер бесконечно,
/// а `timeout` — бюджет на всё сообщение, не на каждый кусок.
#[cfg(unix)]
fn read_line_capped<R: BufRead>(
    reader: &mut R,
    cap: usize,
    deadline: Instant,
) -> io::Result<String> {
    let mut out: Vec<u8> = Vec::new();
    loop {
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "IPC: общий дедлайн чтения ответа истёк",
            ));
        }
        let buf = reader.fill_buf()?;
        if buf.is_empty() {
            break;
        }
        if let Some(pos) = buf.iter().position(|b| *b == b'\n') {
            if out.len() + pos > cap {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "IPC-ответ слишком длинный",
                ));
            }
            out.extend_from_slice(&buf[..pos]);
            reader.consume(pos + 1);
            break;
        }
        if out.len() + buf.len() > cap {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "IPC-ответ слишком длинный",
            ));
        }
        out.extend_from_slice(buf);
        let n = buf.len();
        reader.consume(n);
    }
    if out.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "демон закрыл IPC-соединение без ответа",
        ));
    }
    String::from_utf8(out).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "IPC-ответ не является валидным UTF-8",
        )
    })
}

#[cfg(unix)]
pub fn request_at(path: &Path, request: &Request, timeout: Duration) -> io::Result<Response> {
    // Сначала кодируем и проверяем размер — не подключаемся ради заведомо
    // слишком большого запроса (аудит 2026-12-10, P3).
    let payload = encode_request(request).map_err(io::Error::other)?;
    if payload.len() > MAX_REQUEST_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "IPC-запрос превышает лимит {MAX_REQUEST_BYTES} байт ({} байт): профиль слишком большой",
                payload.len()
            ),
        ));
    }
    let mut stream = UnixStream::connect(path)?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    stream.write_all(payload.as_bytes())?;
    let mut reader = BufReader::new(stream);
    let budget = if timeout.is_zero() {
        Duration::from_secs(2)
    } else {
        timeout
    };
    let line = read_line_capped(&mut reader, MAX_RESPONSE_BYTES, Instant::now() + budget)?;
    decode_response(&line).map_err(io::Error::other)
}

#[cfg(not(unix))]
pub fn request(_request: &Request, _timeout: Duration) -> io::Result<Response> {
    Err(ipc_unsupported())
}

#[cfg(not(unix))]
pub fn request_at(_path: &Path, _request: &Request, _timeout: Duration) -> io::Result<Response> {
    Err(ipc_unsupported())
}

/// Честная ошибка не-unix транспорта (аудит 2026-12-10, этап 6): named
/// pipes — Фаза 9, автономно на Windows демон пока не работает.
#[cfg(not(unix))]
fn ipc_unsupported() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "IPC на этой ОС не реализован (named pipes — Фаза 9): \
         автономно на Windows FlyStation пока не поддерживается",
    )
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
    fn motion_settings_from_profile_and_validation() {
        let text = include_str!("../../../profiles/advanced.toml");
        let profile = Profile::from_toml(text).unwrap();
        let settings = MotionSettings::from(&profile);
        assert_eq!(settings.gyro.sensitivity_x, 6.0);
        assert!(settings.gyro.invert_x);
        assert!(settings.gyro.invert_y);
        assert!(settings.stick_to_mouse.right.enabled);
        assert!(settings.mouse_to_stick.enabled);
        assert_eq!(settings.mouse_to_stick.decay_ms, 300);
        settings.validate().unwrap();

        let mut bad = settings.clone();
        bad.gyro.sensitivity_x = 1000.0;
        assert!(bad.validate().is_err());
        let mut bad = settings.clone();
        bad.stick_to_mouse.right.deadzone = 1.5;
        assert!(bad.validate().is_err());
        let mut bad = settings.clone();
        bad.mouse_to_stick.sensitivity = 0.0;
        assert!(bad.validate().is_err());
    }

    #[test]
    fn motion_settings_request_response_roundtrip() {
        let text = include_str!("../../../profiles/advanced.toml");
        let profile = Profile::from_toml(text).unwrap();
        let settings = MotionSettings::from(&profile);
        let request = Request::SetMotionSettings {
            settings: settings.clone(),
        };
        let line = encode_request(&request).unwrap();
        assert_eq!(decode_request(&line).unwrap(), request);
        let response = Response::motion_settings(settings);
        let line = encode_response(&response).unwrap();
        assert_eq!(decode_response(&line).unwrap(), response);
    }

    #[cfg(unix)]
    #[test]
    fn response_read_is_capped_and_deadline_bounded() {
        use std::io::{BufRead, Cursor};
        // Кап размера: строка длиннее лимита — ошибка, не рост буфера.
        let data = vec![b'x'; 2048];
        let mut reader: Box<dyn BufRead> = Box::new(Cursor::new(data));
        let err = read_line_capped(&mut reader, 1024, Instant::now() + Duration::from_secs(5))
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        // Общий дедлайн в прошлом — TimedOut сразу, до чтения.
        let mut reader: Box<dyn BufRead> = Box::new(Cursor::new(b"{}\n".to_vec()));
        let err = read_line_capped(&mut reader, 1024, Instant::now()).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        // Нормальная строка читается целиком до newline.
        let mut reader: Box<dyn BufRead> = Box::new(Cursor::new(b"{\"ok\":true}\n".to_vec()));
        let line =
            read_line_capped(&mut reader, 1024, Instant::now() + Duration::from_secs(5)).unwrap();
        assert_eq!(line, "{\"ok\":true}");
    }

    #[test]
    fn device_blob_requests_roundtrip() {
        for request in [
            Request::GetDeviceBlob {
                led: true,
                force: true,
            },
            Request::GetDeviceBlob {
                led: false,
                force: false,
            },
            Request::SetDeviceBlob {
                led: false,
                blob: vec![1, 2, 3],
            },
        ] {
            let line = encode_request(&request).unwrap();
            assert_eq!(decode_request(&line).unwrap(), request);
        }
        let response = Response::device_blob(vec![9, 8, 7]);
        let line = encode_response(&response).unwrap();
        assert_eq!(decode_response(&line).unwrap(), response);
        assert_eq!(
            fallback_runtime_dir(PathBuf::from("/tmp"), 1000),
            PathBuf::from("/tmp/flystation-1000")
        );
    }

    #[test]
    fn profile_and_live_state_roundtrip() {
        for request in [
            Request::GetProfile,
            Request::GetLiveState,
            Request::SaveProfile {
                toml: "name = \"advanced\"\n".into(),
            },
        ] {
            let line = encode_request(&request).unwrap();
            assert_eq!(decode_request(&line).unwrap(), request);
        }
        let response = Response::profile("advanced".into(), "name = \"advanced\"\n".into());
        let line = encode_response(&response).unwrap();
        assert_eq!(decode_response(&line).unwrap(), response);
        let live = LiveState {
            buttons: vec!["A".into(), "M1".into()],
            hat: "Center".into(),
            lx: -129,
            ly: 0,
            rx: 100,
            ry: -100,
            lt: 12,
            rt: 34,
            gyro: [1.0, -2.0, 3.5],
            accel: [0.0, 0.0, 1.0],
            battery: Some(4),
            active_layer: "base".into(),
            timestamp_ms: 42,
            radial_menu: None,
        };
        let response = Response::live_state(live);
        let line = encode_response(&response).unwrap();
        assert_eq!(decode_response(&line).unwrap(), response);
    }

    #[test]
    fn input_events_and_mute_roundtrip() {
        for request in [
            Request::GetInputEvents { since_seq: 7 },
            Request::SetOutputMute { muted: true },
            Request::SetOutputMute { muted: false },
        ] {
            let line = encode_request(&request).unwrap();
            assert_eq!(decode_request(&line).unwrap(), request);
        }
        let events = vec![
            InputEvent {
                seq: 8,
                timestamp_ms: 1000,
                button: "A".into(),
                pressed: true,
                analog: None,
            },
            InputEvent {
                seq: 9,
                timestamp_ms: 1120,
                button: "A".into(),
                pressed: false,
                analog: None,
            },
            InputEvent {
                seq: 10,
                timestamp_ms: 1130,
                button: String::new(),
                pressed: false,
                analog: Some(AnalogSample {
                    lx: 1000,
                    ly: -2000,
                    rx: 0,
                    ry: 0,
                    lt: 0,
                    rt: 128,
                }),
            },
        ];
        let response = Response::input_events(events.clone());
        let line = encode_response(&response).unwrap();
        assert_eq!(decode_response(&line).unwrap(), response);
        // Старый демон без поля input_events: serde(default) даёт None.
        let old = r#"{"ok":true,"error":null,"status":null,"device_info":null}"#;
        assert_eq!(decode_response(old).unwrap().input_events, None);
        // Старое событие кнопки без поля analog: serde(default) даёт None.
        let old_event = r#"{"seq":1,"timestamp_ms":5,"button":"B","pressed":true}"#;
        let parsed: InputEvent = serde_json::from_str(old_event).unwrap();
        assert_eq!(parsed.analog, None);
        assert_eq!(parsed.button, "B");
    }

    #[cfg(not(unix))]
    #[test]
    fn non_unix_transport_is_honest_unsupported() {
        // Аудит 2026-12-10, этап 6: на Windows IPC — Фаза 9 (named pipes),
        // а не молчаливый false/успех.
        let err = request(&Request::Ping, Duration::from_millis(10)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::Unsupported);
        assert!(!daemon_available());
    }

    #[test]
    fn polling_rate_validation_and_roundtrip() {
        assert!(polling_rate_valid(0));
        for hz in POLLING_RATES_HZ {
            assert!(polling_rate_valid(hz));
        }
        assert!(!polling_rate_valid(1));
        assert!(!polling_rate_valid(60));
        assert!(!polling_rate_valid(2000));
        let req = Request::SetPollingRate { hz: 500 };
        let line = encode_request(&req).unwrap();
        assert_eq!(decode_request(&line).unwrap(), req);
        // Старый демон без поля polling_rate_hz: статус десериализуется с 0.
        let old = r#"{"protocol_version":1,"daemon_version":"0.1.0","pid":1,"uptime_ms":2,"device_connected":true,"device_path":null,"device_kind":"flydigi-v1","frames_hz":1000,"latency_p50_us":1,"latency_p95_us":2,"latency_max_us":3}"#;
        let status: DaemonStatus = serde_json::from_str(old).unwrap();
        assert_eq!(status.polling_rate_hz, 0);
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

    /// Тесты IPC-клиента против мок-сервера на Unix-сокете
    /// (аудит 2026-12-13, P3-8): roundtrip, дедлайн, обрыв, мусор,
    /// лимиты размера в обе стороны.
    #[cfg(unix)]
    mod client {
        use super::*;
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixListener;

        fn mock_socket(tag: &str) -> (PathBuf, UnixListener) {
            let nonce = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "flystation-ipc-mock-{tag}-{}-{nonce}.sock",
                std::process::id()
            ));
            let _ = fs::remove_file(&path);
            let listener = UnixListener::bind(&path).unwrap();
            (path, listener)
        }

        /// Принять одно соединение, прочитать запрос, ответить функцией.
        fn serve_once(
            listener: UnixListener,
            respond: impl FnOnce(Request) -> Response + Send + 'static,
        ) -> std::thread::JoinHandle<()> {
            std::thread::spawn(move || {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut line = String::new();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                if reader.read_line(&mut line).is_err() {
                    return;
                }
                let req = decode_request(&line).expect("валидный запрос клиента");
                let payload = encode_response(&respond(req)).unwrap();
                let _ = stream.write_all(payload.as_bytes());
                let _ = stream.flush();
            })
        }

        fn status_fixture() -> DaemonStatus {
            DaemonStatus {
                protocol_version: PROTOCOL_VERSION,
                daemon_version: "0.1.0".into(),
                pid: 4242,
                uptime_ms: 1000,
                device_connected: true,
                device_path: Some("/dev/hidraw3".into()),
                device_kind: "flydigi-v1".into(),
                frames_hz: 1000,
                polling_rate_hz: 0,
                latency_p50_us: 100,
                latency_p95_us: 200,
                latency_max_us: 300,
            }
        }

        #[test]
        fn request_at_roundtrip_ping_and_status() {
            let (path, listener) = mock_socket("roundtrip");
            let server = serve_once(listener, |req| {
                assert!(matches!(req, Request::Ping));
                Response::ok()
            });
            let resp = request_at(&path, &Request::Ping, Duration::from_secs(2)).unwrap();
            assert!(resp.ok);
            server.join().unwrap();

            let (path2, listener2) = mock_socket("status");
            let server2 = serve_once(listener2, |req| {
                assert!(matches!(req, Request::Status));
                Response::status(status_fixture())
            });
            let resp = request_at(&path2, &Request::Status, Duration::from_secs(2)).unwrap();
            let s = resp.status.expect("статус в ответе");
            assert_eq!(s.pid, 4242);
            assert_eq!(s.device_kind, "flydigi-v1");
            server2.join().unwrap();
            let _ = fs::remove_file(&path);
            let _ = fs::remove_file(&path2);
        }

        #[test]
        fn request_at_times_out_on_silent_server() {
            let (path, listener) = mock_socket("timeout");
            let server = std::thread::spawn(move || {
                let Ok((_stream, _)) = listener.accept() else {
                    return;
                };
                // Держим соединение открытым дольше клиентского дедлайна.
                std::thread::sleep(Duration::from_millis(400));
            });
            let err = request_at(&path, &Request::Ping, Duration::from_millis(100))
                .expect_err("молчащий сервер должен дать таймаут");
            // SO_RCVTIMEO на Linux даёт EAGAIN (WouldBlock), общий дедлайн — TimedOut.
            assert!(
                matches!(
                    err.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ),
                "kind={:?}",
                err.kind()
            );
            server.join().unwrap();
            let _ = fs::remove_file(&path);
        }

        #[test]
        fn request_at_eof_and_garbage_are_errors() {
            let (path, listener) = mock_socket("eof");
            let server = std::thread::spawn(move || {
                let Ok((stream, _)) = listener.accept() else {
                    return;
                };
                // Запрос прочитан (иначе закрытие даст RST вместо EOF),
                // ответ не отправлен — чистое закрытие без ответа.
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                let _ = reader.read_line(&mut line);
            });
            let err = request_at(&path, &Request::Ping, Duration::from_secs(2))
                .expect_err("обрыв без ответа — ошибка");
            assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
            server.join().unwrap();
            let _ = fs::remove_file(&path);

            let (path2, listener2) = mock_socket("garbage");
            let server2 = std::thread::spawn(move || {
                let Ok((mut stream, _)) = listener2.accept() else {
                    return;
                };
                let _ = stream.write_all(b"not-json\n");
            });
            assert!(request_at(&path2, &Request::Ping, Duration::from_secs(2)).is_err());
            server2.join().unwrap();
            let _ = fs::remove_file(&path2);
        }

        #[test]
        fn response_size_cap_enforced() {
            let (path, listener) = mock_socket("oversize");
            let server = std::thread::spawn(move || {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                // Поток без newline больше лимита: клиент обязан оборвать чтение.
                let junk = vec![b'x'; MAX_RESPONSE_BYTES + 1];
                let _ = stream.write_all(&junk);
            });
            let err = request_at(&path, &Request::Ping, Duration::from_secs(5))
                .expect_err("ответ сверх лимита должен отклоняться");
            assert_eq!(err.kind(), io::ErrorKind::InvalidData);
            server.join().unwrap();
            let _ = fs::remove_file(&path);
        }

        #[test]
        fn oversized_request_rejected_before_connect() {
            let req = Request::ApplyProfile {
                toml: "x".repeat(MAX_REQUEST_BYTES + 1),
            };
            // Пути заведомо нет: проверка размера обязана сработать до connect.
            let path = std::env::temp_dir().join("flystation-ipc-mock-absent.sock");
            let _ = fs::remove_file(&path);
            let err = request_at(&path, &req, Duration::from_secs(2))
                .expect_err("запрос сверх лимита должен отклоняться");
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        }

        #[test]
        fn absent_socket_is_connection_error() {
            let path = std::env::temp_dir().join("flystation-ipc-mock-absent2.sock");
            let _ = fs::remove_file(&path);
            assert!(request_at(&path, &Request::Ping, Duration::from_secs(2)).is_err());
        }
    }
}
