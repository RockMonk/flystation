//! IPC-сервер демона: Unix-сокет, один запрос — один ответ (NDJSON).
//! Состояние демона (подключение, метрики, device info, pending rumble)
//! хранится в SharedState и обновляется из run_session.

use flystation_ipc::{DaemonStatus, DeviceInfo, InputEvent, MotionSettings, Request, Response};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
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

/// Общий дедлайн чтения одного IPC-запроса (аудит 2026-12-10):
/// сокетный таймаут 2 с на каждый fill_buf не спасал от slow-loris —
/// клиент, присылающий по байту чаще раза в 2 с, держал соединение
/// и слот бесконечно. Теперь всё сообщение — не дольше этого бюджета.
const REQUEST_READ_DEADLINE: Duration = Duration::from_secs(5);

/// TTL queued-операции с конфигом устройства (аудит 2026-12-10): операция,
/// поставленная при отключённом паде и «отправленная» в ok-ответе,
/// раньше выполнялась при следующем подключении спустя любое время.
/// Теперь протухшую операцию отменяем с явной ошибкой.
pub const DEVICE_OP_TTL: Duration = Duration::from_secs(10);

/// Кап размера файла профиля на диске при чтении/перечислении:
/// огромный или специальный файл не должен удерживать IPC-поток.
const MAX_PROFILE_FILE_BYTES: u64 = 1024 * 1024;

/// Сериализация записи профилей между IPC-потоками (tmp+rename внутри — атомарно).
static PROFILE_SAVE_LOCK: Mutex<()> = Mutex::new(());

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

/// read_line с лимитом размера и общим дедлайном: строка длиннее cap
/// или сообщение дольше deadline — ошибка, а не неограниченный рост
/// буфера/удержание соединения (slow-loris, аудит 2026-12-10).
fn read_line_capped(
    reader: &mut BufReader<UnixStream>,
    cap: usize,
    deadline: Instant,
) -> std::io::Result<Option<String>> {
    let mut out: Vec<u8> = Vec::new();
    loop {
        if Instant::now() >= deadline {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "IPC: общий дедлайн чтения запроса истёк",
            ));
        }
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
    /// Запись подсветки V1-моделей (Vader 2 / 2 Pro): LED-блоба у них нет,
    /// патчим Basic LED в основном конфиге (транспорт — команды 235/234,
    /// результат — в LED-слот). Ставит IPC-хендлер вместо SetLedSteady,
    /// когда модель определена как packed-gyro.
    SetLedV1Steady {
        rgb: [u8; 3],
        brightness: Option<u8>,
    },
    /// См. SetLedV1Steady (режим streamlined: mode=1, period от скорости).
    SetLedV1Streamlined {
        speed: u8,
        brightness: Option<u8>,
    },
    /// Сырой LED-блоб целиком (CLI restore через демона, этап 2 аудита).
    SetLedBlob {
        blob: Vec<u8>,
    },
    /// Сырой основной config-блоб целиком (CLI restore/stick-curve).
    SetDeviceConfig {
        blob: Vec<u8>,
    },
    /// Аварийный откат LED-блоба из журнала намерения (device_op):
    /// в IPC-очередь извне не ставится, только сессией при старте.
    RollbackLed {
        backup: Vec<u8>,
    },
    /// Аварийный откат основного конфига из журнала (см. RollbackLed).
    RollbackDeviceConfig {
        backup: Vec<u8>,
    },
}

impl DeviceConfigOp {
    /// LED-операция (true) или основной конфиг (false): определяет,
    /// в какой слот результата/ошибки писать итог.
    pub fn is_led(&self) -> bool {
        !matches!(
            self,
            DeviceConfigOp::ReadDevice
                | DeviceConfigOp::SetDeviceConfig { .. }
                | DeviceConfigOp::RollbackDeviceConfig { .. }
        )
    }
}

/// Истекла ли queued-операция по TTL (аудит 2026-12-10): now >= queued + TTL.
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
    /// Тип подключённого устройства: "flydigi-v1" или "xinput".
    pub device_kind: String,
    pub frames_hz: u64,
    /// Установленная частота хост-опроса (Гц); 0 — авто (нативный поток).
    pub polling_rate_hz: u16,
    pub latency_p50_us: u64,
    pub latency_p95_us: u64,
    pub latency_max_us: u64,
    pub device_info: Option<DeviceInfo>,
    pub pending_rumble: Option<RumbleRequest>,
    /// Превью паттерна вибрации (панель «Паттерны вибрации»): плеер
    /// крутится в сессии до «Стоп» или завершения. None — превью нет.
    pub rumble_preview: Option<input_engine::combos::ComboPlayer>,
    pub active_profile_name: Option<String>,
    pub pending_profile: Option<PendingProfile>,
    pub live_state: Option<flystation_ipc::LiveState>,
    pub pending_device_op: Option<DeviceConfigOp>,
    /// Когда операция поставлена в очередь (TTL DEVICE_OP_TTL).
    pub pending_device_op_queued_at: Option<Instant>,
    pub led_summary: Option<String>,
    pub device_summary: Option<String>,
    /// Ошибки операций раздельно по типу (аудит 2026-12-10): общий слот
    /// «съедался» первым опросившим клиентом чужой операции.
    pub led_op_error: Option<String>,
    pub device_cfg_error: Option<String>,
    pub device_op_busy: bool,
    /// Тип активной (выполняющейся) операции для маршрутизации ошибки
    /// при отключении устройства посреди неё.
    pub busy_device_op_is_led: bool,
    /// Последний прочитанный сырой блоб (GetDeviceBlob).
    pub led_blob: Option<Vec<u8>>,
    pub device_blob: Option<Vec<u8>>,
    /// Кольцевой буфер переходов кнопок (запись макросов) и счётчик seq.
    pub input_events: VecDeque<InputEvent>,
    pub input_event_seq: u64,
    /// Дедлайн mute вывода (настенные мс); None — вывод активен.
    pub output_mute_until_ms: Option<u64>,
}

/// Отменить queued-операцию с истёкшим TTL, положив ошибку в её слот.
/// Вызывать под локом SharedState на точках постановки/подбора операции.
pub fn expire_pending_device_op(s: &mut SharedState, now: Instant) {
    if s.pending_device_op.is_some() && device_op_expired(s.pending_device_op_queued_at, now) {
        let op = s.pending_device_op.take();
        s.pending_device_op_queued_at = None;
        let msg = "операция с конфигом отменена: устройство не подключилось вовремя (TTL истёк)"
            .to_string();
        tracing::warn!(op = ?op, "queued-операция конфига протухла по TTL");
        if op.map(|o| o.is_led()).unwrap_or(true) {
            s.led_op_error = Some(msg);
        } else {
            s.device_cfg_error = Some(msg);
        }
    }
}

/// Гейт постановки операции: устройство должно быть подключено именно
/// Flydigi V1 (сессия Switch/XInput операции не выполняют).
fn device_op_gate_error(s: &SharedState) -> Option<String> {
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

/// Модель V1 из последнего ответа device info. None — ответа ещё не было
/// (или это не V1): для записи конфига это запрет, для чтения — нет.
fn v1_model_from_state(s: &SharedState) -> Option<flydigi_proto::v1::V1Model> {
    if s.device_kind != "flydigi-v1" {
        return None;
    }
    s.device_info
        .as_ref()
        .map(|i| flydigi_proto::v1::V1Model::from_device_type(i.device_type as u8))
}

/// Дополнительный гейт только для записи config/LED-блоба: у Apex 4 и
/// Vader 3 Pro раскладка конфига не проверена на железе, поэтому им
/// разрешено только чтение. Пока device info не получена, модель
/// неизвестна — запись тоже отклоняем (безопаснее, чем угадывать).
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

/// Поставить операцию в очередь с отметкой времени (вызывать под локом).
fn queue_device_op(s: &mut SharedState, op: DeviceConfigOp) {
    s.pending_device_op = Some(op);
    s.pending_device_op_queued_at = Some(Instant::now());
}

/// RAII-счётчик активных IPC-соединений: декремент гарантирован даже
/// при панике обработчика (аудит 2026-12-10).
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
    listener: UnixListener,
    state: Arc<Mutex<SharedState>>,
    started: Instant,
    active_connections: AtomicUsize,
}

impl IpcServer {
    pub fn bind(state: Arc<Mutex<SharedState>>) -> anyhow::Result<Self> {
        let path = flystation_ipc::socket_path();
        if let Some(parent) = path.parent() {
            // Каталог runtime — только владельцу (0700), аудит 2026-12-10:
            // при fallback в temp это единственный рубеж до peercred.
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(parent)?;
        }
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path)?;
        // Явный режим сокета 0600 вместо зависящего от umask (аудит P1).
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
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
                        // RAII: счётчик вернётся даже при панике handle.
                        let _guard = ConnectionGuard {
                            server: server.clone(),
                        };
                        server.handle(stream);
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
            // Аудит 2026-12-10: fail-closed. Раньше ошибка getsockopt
            // пропускала соединение, а ошибка metadata подменяла ожидаемый
            // uid uid'ом клиента — проверка проходила всегда при сбое.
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
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
        let mut reader = match stream.try_clone() {
            Ok(c) => BufReader::new(c),
            Err(_) => return,
        };
        let line = match read_line_capped(
            &mut reader,
            MAX_REQUEST_BYTES,
            Instant::now() + REQUEST_READ_DEADLINE,
        ) {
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
            Ok(req) => {
                // Паника обработчика не должна оставлять poisoned lock
                // и висячий счётчик молча: ловим, логируем, отвечаем ошибкой.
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
    }

    /// Лок SharedState с явной ошибкой при poison вместо тихих дефолтов
    /// (аудит 2026-12-10): паника под локом раньше превращала все `.ok()`
    /// в молчаливые no-op/default на весь остаток жизни демона.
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
            Request::Status => Response::status(self.status()),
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
                let name = match self.lock_state() {
                    Ok(s) => s.active_profile_name.clone(),
                    Err(msg) => return Response::error(msg),
                };
                match name {
                    Some(name) => Response::profile_name(name),
                    None => {
                        Response::error("профиль не применён: активен passthrough по умолчанию")
                    }
                }
            }
            Request::ApplyProfile { toml } => {
                let mut profile = match input_engine::profile::Profile::from_toml(&toml) {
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
                        // Внедрённые паттерны — в применяемый TOML: движок
                        // получает разрешённые ссылки на библиотеку.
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
                        });
                        Response::profile_name(profile.name)
                    }
                    Err(_) => Response::error("IPC-состояние недоступно"),
                }
            }
            Request::SaveProfile { toml } => {
                let mut profile = match input_engine::profile::Profile::from_toml(&toml) {
                    Ok(p) => p,
                    Err(e) => return Response::error(format!("неверный профиль: {e}")),
                };
                resolve_profile_rumble(&mut profile);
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
                // Поколение V1 (Vader 2/2 Pro, версия 0.1) разбирается
                // своим парсером — новый parse_config его отклоняет.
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
            Request::SetLedSteady { rgb, brightness } => {
                if let Some(b) = brightness {
                    if b > 100 {
                        return Response::error("яркость вне диапазона 0..=100");
                    }
                }
                match self.state.lock() {
                    Ok(mut s) => {
                        expire_pending_device_op(&mut s, Instant::now());
                        // V1-модели (V2/V2P): LED-блоба нет — патч Basic LED
                        // в основном конфиге; writable-гейт их не касается,
                        // но модель должна быть определена и слот свободен.
                        if v1_model_from_state(&s).is_some_and(|m| m.has_packed_gyro()) {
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
                        // V1-модели: см. SetLedSteady выше.
                        if v1_model_from_state(&s).is_some_and(|m| m.has_packed_gyro()) {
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
                // Pending отдаём только если движок реально его применил:
                // чужой, непарсящийся или невалидный профиль сессия
                // отклоняет в пользу default для подключённого типа
                // (validate добавлен аудитом 2026-12-13, P2-6).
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
                // Одна lock-транзакция на весь read-modify-write: чтение
                // pending, проверка типа, правка, запись файла и установка
                // pending — без окна для параллельного ApplyProfile/
                // SetMotionSettings (аудит 2026-12-13, P2-6). Файловый I/O
                // под локом краткий (атомарная запись); сессия в это время
                // ждёт lock_state в своём кадре. Порядок локов state →
                // PROFILE_SAVE_LOCK односторонний — deadlock исключён.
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
                });
                s.active_profile_name = Some(profile.name.clone());
                Response::motion_settings(settings)
            }
        }
    }

    /// Активный профиль демона: последний применённый (pending хранит его
    /// TOML и после горячей замены в сессии).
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
    let mut profile = input_engine::profile::Profile::from_toml(&toml).ok()?;
    resolve_profile_rumble(&mut profile);
    profile.validate().ok()?;
    let resolved = profile.to_toml().ok()?;
    Some(PendingProfile {
        name: profile.name,
        toml: resolved,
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

/// Атомарная запись файла: временный файл в том же каталоге → fsync →
/// rename → fsync каталога. Падение посреди записи оставляет прежнее
/// содержимое, а не обрезанный файл (аудит 2026-12-10).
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

/// Сохранить TOML профиля в каталог профилей. Если файл с таким именем
/// профиля уже есть — перезаписывается он, иначе создаётся `<name>.toml`
/// (в имени файла недопустимые символы заменяются на `-`).
/// Запись атомарна и сериализована между IPC-потоками (аудит 2026-12-10).
fn save_profile_toml(name: &str, toml: &str) -> std::io::Result<()> {
    let _save_guard = match PROFILE_SAVE_LOCK.lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    let dir = profiles_dir();
    std::fs::create_dir_all(&dir)?;
    let mut target: Option<PathBuf> = None;
    if let Ok(entries) = std::fs::read_dir(&dir) {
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
    write_file_atomic(&path, toml)
}

/// Глобальная библиотека паттернов вибрации (фича rumble patterns, этап 2).
/// Файл `~/.config/flystation/rumble-patterns.toml`; профили ссылаются на
/// паттерны по имени, демон разрешает ссылки при применении.
/// Настенные миллисекунды (кроссплатформенно) — базовое время плеера превью.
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

/// Читает библиотеку; отсутствующий/невалидный файл → пустая библиотека
/// (демон продолжает работу, как с профилями).
fn load_rumble_library() -> input_engine::rumble::RumblePatternLibrary {
    let Ok(text) = std::fs::read_to_string(rumble_library_path()) else {
        return Default::default();
    };
    toml::from_str(&text).unwrap_or_default()
}

fn save_rumble_library(lib: &input_engine::rumble::RumblePatternLibrary) -> std::io::Result<()> {
    let path = rumble_library_path();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = toml::to_string(lib)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    write_file_atomic(&path, &text)
}

/// Разрешает ссылки `Layer.rumble` на паттерны: встроенные в профиль
/// определения перекрывают библиотечные по имени, недостающие берутся из
/// глобальной библиотеки. Вызывается до validate при применении/сохранении
/// профиля. Паттерн, не найденный ни в профиле, ни в библиотеке, остаётся
/// неразрешённым — validate вернёт ошибку «паттерн не найден».
pub fn resolve_profile_rumble(profile: &mut input_engine::profile::Profile) {
    let lib = load_rumble_library();
    resolve_profile_rumble_with(profile, &lib);
}

/// Чистая часть разрешения: внедряет паттерны из библиотеки для ссылок
/// `Layer.rumble`, не определённых в самом профиле (встроенные перекрывают).
pub fn resolve_profile_rumble_with(
    profile: &mut input_engine::profile::Profile,
    lib: &input_engine::rumble::RumblePatternLibrary,
) {
    let needed: std::collections::BTreeSet<String> = profile
        .layers
        .iter()
        .flat_map(|l| l.rumble.values().map(|b| b.pattern.clone()))
        .filter(|name| !profile.rumble_patterns.iter().any(|p| &p.name == name))
        .collect();
    for name in needed {
        if let Some(p) = lib.get(&name) {
            profile.rumble_patterns.push(p.clone());
        }
    }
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
        let deadline = || Instant::now() + Duration::from_secs(5);
        writer.write_all(b"{\"type\":\"ping\"}\n").unwrap();
        assert_eq!(
            read_line_capped(&mut reader, 1024, deadline())
                .unwrap()
                .unwrap(),
            "{\"type\":\"ping\"}"
        );
        // Строка без newline длиннее лимита — ошибка, не рост буфера.
        writer.write_all(&vec![b'x'; 2048]).unwrap();
        assert!(read_line_capped(&mut reader, 1024, deadline()).is_err());
        // Общий дедлайн в прошлом — TimedOut даже при готовых данных.
        writer.write_all(b"late\n").unwrap();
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

    #[test]
    fn config_write_gate_blocks_new_models_and_unknown_model() {
        // Vader 4 Pro и неизвестные V1-устройства: запись разрешена
        // (прежнее поведение).
        assert!(device_op_write_gate_error(&state_with_device_type(Some(85))).is_none());
        assert!(device_op_write_gate_error(&state_with_device_type(Some(105))).is_none());
        assert!(device_op_write_gate_error(&state_with_device_type(Some(28))).is_none());
        // Apex 4 и Vader 3 Pro: раскладка конфига не проверена — только чтение.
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
        // Vader 2 / 2 Pro: запись разрешена — полный блоб с read-back
        // проверен на железе LED-патчем (2026-12-13).
        for t in [22u16, 20, 21, 23] {
            let s = state_with_device_type(Some(t));
            assert!(
                device_op_write_gate_error(&s).is_none(),
                "device_type={t}: запись должна быть разрешена"
            );
        }
        // Пока ответа device info нет, запись запрещена (модель не угадываем).
        let s = state_with_device_type(None);
        assert!(device_op_write_gate_error(&s).is_some());
        assert!(device_op_gate_error(&s).is_none());
        // Не-V1 и отключённое устройство блокируются уже общим гейтом.
        let mut x = state_with_device_type(Some(85));
        x.device_kind = "xinput".to_string();
        assert!(device_op_write_gate_error(&x).is_some());
        assert!(device_op_gate_error(&x).is_some());
        let mut off = state_with_device_type(Some(85));
        off.device_connected = false;
        assert!(device_op_write_gate_error(&off).is_some());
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
        };
        // Профиль ссылается на паттерн, но не встраивает его.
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
        // Повторное разрешение не дублирует.
        resolve_profile_rumble_with(&mut p, &lib);
        assert_eq!(p.rumble_patterns.len(), 1);
        // Встроенный паттерн перекрывает библиотечный.
        let mut p2 = input_engine::profile::Profile::default();
        p2.rumble_patterns.push(RumblePattern {
            name: "recoil".into(),
            steps: vec![RumbleStep::Pause { ms: 10 }],
            looped: false,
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
