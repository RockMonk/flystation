//! Пошаговые операции с конфигом устройства (аудит 2026-12-04, P3).
//!
//! Раньше чтение/запись блоба блокировали цикл сессии на секунды — ввод
//! в игре замерзал. Теперь операция — машина состояний: каждый кадр сессии
//! вызывает `tick` (отправка пакета/проверка дедлайна) и `feed` (разбор
//! пришедших репортов), а входные репорты продолжают идти в виртуальный
//! пад между пакетами конфига. Safety-модель фазы 5 сохранена полностью:
//! бэкап → запись → read-back → проверяемый откат.
//!
//! Чистая логика поверх trait ConfigIo: тестируется на mock без железа.

use crate::ipc::DeviceConfigOp;
use flydigi_proto::config::{
    config_name_v1, is_v1_config, parse_config, parse_config_v1, parse_led_config,
    read_config_request, serialize_config_v1, serialize_led_write_blob, write_ack, ConfigReader,
    ConfigWriteSession,
};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Сколько ждать пакеты конфига в одном запросе.
pub const READ_TIMEOUT: Duration = Duration::from_millis(1200);
/// Сколько ждать ACK на один пакет записи (потеря ACK — штатная ситуация).
pub const ACK_TIMEOUT: Duration = Duration::from_millis(800);
/// Пауза перед повторным запросом чтения.
pub const SETTLE: Duration = Duration::from_millis(300);
/// Осушение очереди hidraw перед запросом/после потерянного ACK.
pub const DRAIN: Duration = Duration::from_millis(30);
/// Попыток чтения подряд БЕЗ прогресса (ни одного нового пакета) до
/// отказа. Живой Vader 2 теряет ~15% пакетов передачи в каждой попытке,
/// а отдельные пакеты приходят редко (в живом слиянии блоб собрался
/// только с 11-й передачи) — поэтому failures сбрасывается при любом
/// прогрессе, а не считается суммарно.
const MAX_READ_ATTEMPTS: u8 = 3;
/// Общий потолок попыток чтения одного блоба: страховка от вечного
/// «по одному новому пакету за попытку».
const MAX_TOTAL_READ_ATTEMPTS: u8 = 20;

/// Транспорт записи: реализован HidRaw, в тестах — mock.
pub trait ConfigIo {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize>;
}

impl ConfigIo for platform::linux::HidRaw {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        platform::linux::HidRaw::write(self, data)
    }
}

/// Что делаем в текущей фазе операции.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// ReadLed/ReadDevice: просто чтение и сводка.
    ReadInfo,
    /// SetLed*: чтение текущего блоба (бэкап).
    ReadBackup,
    /// SetLed*: запись нового блоба.
    WriteNew,
    /// SetLed*: read-back записанного.
    ReadBack,
    /// Откат: запись бэкапа.
    RollbackWrite,
    /// Откат: read-back бэкапа.
    RollbackRead,
}

impl Phase {
    fn is_write(self) -> bool {
        matches!(self, Phase::WriteNew | Phase::RollbackWrite)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Drain,
    Settle,
    Read,
    Write,
}

pub struct DeviceOpRunner {
    op: DeviceConfigOp,
    /// Маршрут результата: LED-слот (true) или конфиг (false).
    led: bool,
    /// Транспорт блоба: LED-блоб (229/231) vs основной конфиг (235/234).
    /// У V1-операций записи LED (V2/V2P) транспорт — основной конфиг
    /// (патч Basic LED), маршрут результата — LED-слот.
    blob_led: bool,
    phase: Phase,
    stage: Stage,
    deadline: Instant,
    /// Попыток чтения подряд без нового пакета (сброс при прогрессе).
    failures: u8,
    /// Всего попыток текущего чтения.
    total_attempts: u8,
    /// Аккумулятор ридера начат для текущего чтения: между попытками
    /// НЕ сбрасывается (пакеты дособираются с разных передач).
    primed: bool,
    /// Уникальных пакетов было на момент начала текущей попытки.
    progress_mark: usize,
    reader: ConfigReader,
    session: Option<ConfigWriteSession>,
    acked: bool,
    backup: Vec<u8>,
    new_blob: Vec<u8>,
    write_blob: Vec<u8>,
    backup_dir: PathBuf,
    result: Option<Result<String, String>>,
    /// Журнал намерения записан (backup на диске до первой записи в
    /// устройство): падение посреди записи восстанавливается следующей
    /// сессией откатом из журнала (аудит 2026-12-10, этап 2).
    journal_written: bool,
    backup_path_str: Option<String>,
    /// Модель V1, под которую выполняется запись: пишется в журнал,
    /// чтобы recovery-откат не достался другой модели (аудит P3-2).
    device_model: Option<String>,
    /// Последний прочитанный блоб (кэш для GetDeviceBlob).
    last_blob: Vec<u8>,
}

impl DeviceOpRunner {
    pub fn new(op: DeviceConfigOp, now: Instant) -> Self {
        let led = op.is_led();
        let blob_led = led
            && !matches!(
                op,
                DeviceConfigOp::SetLedV1Steady { .. } | DeviceConfigOp::SetLedV1Streamlined { .. }
            );
        // Аварийный откат (Rollback*): бэкап уже на руках — сразу запись.
        let (phase, backup, journal_written) = match &op {
            DeviceConfigOp::RollbackLed { backup }
            | DeviceConfigOp::RollbackDeviceConfig { backup } => {
                (Phase::WriteNew, backup.clone(), true)
            }
            DeviceConfigOp::ReadLed | DeviceConfigOp::ReadDevice => {
                (Phase::ReadInfo, Vec::new(), false)
            }
            _ => (Phase::ReadBackup, Vec::new(), false),
        };
        let is_rollback = phase == Phase::WriteNew;
        Self {
            reader: ConfigReader::new(blob_led),
            write_blob: if is_rollback {
                backup.clone()
            } else {
                Vec::new()
            },
            new_blob: if is_rollback {
                backup.clone()
            } else {
                Vec::new()
            },
            op,
            led,
            blob_led,
            phase,
            backup,
            journal_written,
            backup_path_str: None,
            device_model: None,
            last_blob: Vec::new(),
            stage: Stage::Drain,
            deadline: now + DRAIN,
            failures: 0,
            total_attempts: 0,
            primed: false,
            progress_mark: 0,
            session: None,
            acked: false,
            backup_dir: default_backup_dir(),
            result: None,
        }
    }

    /// Модель устройства, под которую пишется блоб (журнал намерения).
    pub fn set_device_model(&mut self, model: &str) {
        self.device_model = Some(model.to_string());
    }

    /// Последний прочитанный блоб (для кэша GetDeviceBlob в демоне).
    pub fn read_blob(&self) -> Option<&[u8]> {
        if self.last_blob.is_empty() {
            None
        } else {
            Some(&self.last_blob)
        }
    }

    /// Каталог бэкапов (в тестах — временный).
    #[cfg(test)]
    pub fn with_backup_dir(mut self, dir: PathBuf) -> Self {
        self.backup_dir = dir;
        self
    }

    pub fn is_led(&self) -> bool {
        self.led
    }

    /// Скормить очередной репорт с hidraw. Во время Drain/Settle пакеты
    /// игнорируются (осушаем очередь); входные репорты сессия продолжает
    /// пересылать в виртуальный пад независимо от операции.
    pub fn feed(&mut self, report: &[u8]) {
        match self.stage {
            Stage::Read => {
                self.reader.feed(report, self.blob_led);
            }
            Stage::Write => {
                if let Some(ack) = write_ack(report, self.blob_led) {
                    if let Some(session) = self.session.as_mut() {
                        if session.on_ack(ack) {
                            self.acked = true;
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// Шаг операции: отправить пакет/запрос, проверить дедлайны.
    /// Some(result) — операция завершена (успех-сводка или ошибка).
    /// На терминале с подтверждённым итогом журнал намерения очищается;
    /// при неподтверждённом откате журнал остаётся для следующей сессии.
    pub fn tick(&mut self, io: &mut impl ConfigIo, now: Instant) -> Option<Result<String, String>> {
        let result = self.tick_inner(io, now);
        if let Some(res) = &result {
            let verified_rollback = matches!(res, Err(e) if e.contains("проверенный откат"));
            if res.is_ok() || verified_rollback {
                self.clear_journal();
            }
        }
        result
    }

    fn tick_inner(
        &mut self,
        io: &mut impl ConfigIo,
        now: Instant,
    ) -> Option<Result<String, String>> {
        if self.result.is_some() {
            return self.result.take();
        }
        match self.stage {
            Stage::Drain | Stage::Settle => {
                if now < self.deadline {
                    return None;
                }
                if self.phase.is_write() {
                    self.begin_or_resume_write(io, now);
                } else {
                    self.begin_read(io, now);
                }
            }
            Stage::Read => {
                if self.reader.is_finished() {
                    match self.reader.data() {
                        Some(data) => {
                            let blob = data.to_vec();
                            self.on_read_done(blob, now);
                        }
                        None => self.fail("ридер конфига завершён без данных".to_string()),
                    }
                } else if now >= self.deadline {
                    // Прогресс = хотя бы один новый пакет за эту попытку:
                    // тогда серия failures сбрасывается (живой Vader 2
                    // дособирает блоб с многих передач по частям).
                    if self.reader.received() > self.progress_mark {
                        self.failures = 0;
                    } else {
                        self.failures += 1;
                    }
                    if self.failures >= MAX_READ_ATTEMPTS
                        || self.total_attempts >= MAX_TOTAL_READ_ATTEMPTS
                    {
                        let msg = format!(
                            "устройство не прислало все пакеты конфига (попытки исчерпаны: {} без прогресса подряд, всего {})",
                            self.failures, self.total_attempts
                        );
                        match self.phase {
                            // Аудит 2026-12-10: несобранный read-back после
                            // записи раньше завершался ошибкой без отката —
                            // в устройстве оставался новый/частичный блоб.
                            // Теперь read-back-таймаут — тоже повод для отката.
                            Phase::ReadBack => {
                                tracing::warn!(
                                    "read-back после записи не собрался (попытки исчерпаны), откат к бэкапу"
                                );
                                self.write_blob = self.backup.clone();
                                self.phase = Phase::RollbackWrite;
                                self.session = None;
                                self.reset_read_state();
                                self.stage = Stage::Drain;
                                self.deadline = now + DRAIN;
                            }
                            Phase::RollbackRead => {
                                self.fail(format!("откат не подтверждён чтением: {msg}"))
                            }
                            _ => self.fail(msg),
                        }
                    } else {
                        tracing::warn!(
                            attempt = self.total_attempts,
                            failures = self.failures,
                            received = self.reader.received(),
                            phase = ?self.phase,
                            "чтение конфига не собралось, повтор запроса после паузы"
                        );
                        self.stage = Stage::Settle;
                        self.deadline = now + SETTLE;
                    }
                }
            }
            Stage::Write => {
                let finished = self
                    .session
                    .as_ref()
                    .map(|s| s.is_finished())
                    .unwrap_or(true);
                if finished {
                    self.on_write_done(now);
                    return self.result.take();
                }
                if self.acked {
                    self.acked = false;
                    self.send_current_packet(io, now);
                } else if now >= self.deadline {
                    let Some(session) = self.session.as_mut() else {
                        self.fail("сессия записи конфига потеряна".to_string());
                        return self.result.take();
                    };
                    // Последний пакет устройство штатно не подтверждает —
                    // решение принимает read-back.
                    if session.index() + 1 >= session.parcel_count() {
                        tracing::info!(
                            "последний пакет не подтверждён (штатно), проверяю read-back"
                        );
                        self.on_write_done(now);
                        return self.result.take();
                    }
                    if session.on_timeout() {
                        self.send_current_packet(io, now);
                    } else {
                        // ACK потерян после повторов: пропускаем пакет,
                        // продолжаем запись; совпадение проверит read-back.
                        tracing::warn!(
                            packet = session.index() + 1,
                            total = session.parcel_count(),
                            "ACK не пришёл после повторов — пропускаю пакет, проверю read-back"
                        );
                        session.skip_unacked();
                        self.stage = Stage::Drain;
                        self.deadline = now + DRAIN;
                    }
                }
            }
        }
        self.result.take()
    }

    /// Сброс состояния чтения: следующее чтение начнётся с чистого ридера.
    fn reset_read_state(&mut self) {
        self.failures = 0;
        self.total_attempts = 0;
        self.primed = false;
        self.progress_mark = 0;
    }

    fn begin_read(&mut self, io: &mut impl ConfigIo, now: Instant) {
        if let Err(e) = io.write(&read_config_request(self.blob_led, 0)) {
            self.fail(format!("не удалось отправить запрос чтения конфига: {e}"));
            return;
        }
        // Повторные попытки НЕ сбрасывают аккумулятор: пакеты с разных
        // передач дособирают один блоб (живой Vader 2 теряет пакеты
        // в каждой передаче). Сброс — только в начале нового чтения.
        if !self.primed {
            self.reader.reset();
            self.primed = true;
        }
        self.total_attempts += 1;
        self.progress_mark = self.reader.received();
        self.stage = Stage::Read;
        self.deadline = now + READ_TIMEOUT;
    }

    fn begin_or_resume_write(&mut self, io: &mut impl ConfigIo, now: Instant) {
        if self.session.is_none() {
            match ConfigWriteSession::try_new(&self.write_blob, 0, self.blob_led) {
                Ok(session) => {
                    self.session = Some(session);
                }
                Err(e) => {
                    self.fail(format!("конфиг не помещается в протокол записи: {e}"));
                    return;
                }
            }
        }
        self.acked = false;
        self.send_current_packet(io, now);
    }

    fn send_current_packet(&mut self, io: &mut impl ConfigIo, now: Instant) {
        let packet = self.session.as_ref().and_then(|s| s.next_packet().copied());
        let Some(packet) = packet else {
            self.on_write_done(now);
            return;
        };
        if let Err(e) = io.write(&packet) {
            tracing::warn!(error = %e, "запись пакета конфига не удалась, проверяю read-back");
            // Как и при потерянных ACK: фактическое состояние решает
            // read-back; при несовпадении будет откат.
            match self.phase {
                Phase::WriteNew => {
                    self.phase = Phase::ReadBack;
                    self.reset_read_state();
                    self.session = None;
                    self.stage = Stage::Drain;
                    self.deadline = now + DRAIN;
                }
                _ => {
                    self.phase = Phase::RollbackRead;
                    self.reset_read_state();
                    self.session = None;
                    self.stage = Stage::Drain;
                    self.deadline = now + DRAIN;
                }
            }
            return;
        }
        self.stage = Stage::Write;
        self.deadline = now + ACK_TIMEOUT;
    }

    fn on_read_done(&mut self, blob: Vec<u8>, now: Instant) {
        self.last_blob = blob.clone();
        match self.phase {
            Phase::ReadInfo => {
                let summary = if self.blob_led {
                    parse_led_config(&blob).map(|cfg| led_summary(&cfg, blob.len()))
                } else {
                    device_summary_any(&blob)
                };
                self.result = Some(summary);
            }
            Phase::ReadBackup => {
                self.backup = blob;
                let prepared = (|| -> Result<Vec<u8>, String> {
                    match &self.op {
                        DeviceConfigOp::SetLedBlob { blob } => return Ok(blob.clone()),
                        DeviceConfigOp::SetDeviceConfig { blob } => return Ok(blob.clone()),
                        // V1 (Vader 2/2 Pro): патчим только Basic LED в
                        // прочитанном основном конфиге, остальное — байт-в-байт.
                        DeviceConfigOp::SetLedV1Steady { rgb, brightness } => {
                            let mut cfg = parse_config_v1(&self.backup)?;
                            cfg.led.color0 = *rgb;
                            cfg.led.color1 = *rgb;
                            if let Some(b) = brightness {
                                cfg.led.light = basic_led_light(*b);
                            }
                            // mode не трогаем: прошивка рендерит цвет и при
                            // сохранённом mode (живой V2: mode=0, period=30).
                            return Ok(serialize_config_v1(&cfg));
                        }
                        DeviceConfigOp::SetLedV1Streamlined { speed, brightness } => {
                            let mut cfg = parse_config_v1(&self.backup)?;
                            cfg.led.mode = 1; // LedModeStreamlined (enum flydigictl)
                            cfg.led.period = led_speed_to_period(*speed);
                            if let Some(b) = brightness {
                                cfg.led.light = basic_led_light(*b);
                            }
                            return Ok(serialize_config_v1(&cfg));
                        }
                        _ => {}
                    }
                    let mut cfg = parse_led_config(&self.backup)?;
                    match &self.op {
                        DeviceConfigOp::SetLedSteady { rgb, brightness } => {
                            cfg.set_steady(*rgb, brightness.unwrap_or(cfg.light_scale));
                        }
                        DeviceConfigOp::SetLedStreamlined { speed, brightness } => {
                            cfg.set_streamlined(*speed, brightness.unwrap_or(cfg.light_scale));
                        }
                        _ => return Err("внутренняя ошибка: фаза бэкапа у read-операции".into()),
                    }
                    Ok(serialize_led_write_blob(&cfg))
                })();
                match prepared {
                    Ok(new_blob) => {
                        let path = self.backup_path();
                        if let Err(e) = std::fs::create_dir_all(&self.backup_dir)
                            .and_then(|_| std::fs::write(&path, &self.backup))
                        {
                            self.fail(format!(
                                "не удалось сохранить бэкап {}: {e}",
                                path.display()
                            ));
                            return;
                        }
                        tracing::info!(path = %path.display(), bytes = self.backup.len(), "бэкап перед записью");
                        // Журнал намерения ДО первой записи в устройство:
                        // падение/отключение посреди записи восстановит
                        // откат из этого бэкапа в следующей сессии.
                        if let Err(e) = self.write_journal(&path) {
                            self.fail(format!(
                                "не удалось записать журнал операции {}: {e}; запись отменена",
                                self.journal_path().display()
                            ));
                            return;
                        }
                        self.journal_written = true;
                        self.backup_path_str = Some(path.display().to_string());
                        self.new_blob = new_blob.clone();
                        self.write_blob = new_blob;
                        self.phase = Phase::WriteNew;
                        self.session = None;
                        self.reset_read_state();
                        self.stage = Stage::Drain;
                        self.deadline = now + DRAIN;
                    }
                    Err(e) => self.fail(format!("разбор конфига для записи не удался: {e}")),
                }
            }
            Phase::ReadBack => {
                if config_blobs_match(&self.new_blob, &blob) {
                    let summary = if self.blob_led {
                        parse_led_config(&blob).map(|cfg| led_summary(&cfg, blob.len()))
                    } else {
                        device_summary_any(&blob)
                    };
                    self.result = Some(summary.map(|s| match &self.backup_path_str {
                        Some(p) => format!("{s}\nбэкап: {p}"),
                        None => s,
                    }));
                } else {
                    tracing::warn!("read-back не совпал с записанным, откат к бэкапу");
                    self.write_blob = self.backup.clone();
                    self.phase = Phase::RollbackWrite;
                    self.session = None;
                    self.reset_read_state();
                    self.stage = Stage::Drain;
                    self.deadline = now + DRAIN;
                }
            }
            Phase::RollbackRead => {
                let kind = if self.blob_led {
                    "LED-блобом"
                } else {
                    "конфигом"
                };
                if config_blobs_match(&self.backup, &blob) {
                    tracing::info!("откат подтверждён read-back");
                    self.fail(format!(
                        "read-back не совпал с записанным {kind}; выполнен проверенный откат к бэкапу"
                    ));
                } else {
                    self.fail(format!(
                        "read-back не совпал с записанным {kind}; откат не подтверждён: read-back после отката не совпал с бэкапом"
                    ));
                }
            }
            _ => self.fail("внутренняя ошибка: неожиданная фаза чтения".into()),
        }
    }

    fn on_write_done(&mut self, now: Instant) {
        match self.phase {
            Phase::WriteNew => {
                self.phase = Phase::ReadBack;
            }
            Phase::RollbackWrite => {
                self.phase = Phase::RollbackRead;
            }
            _ => {
                self.fail("внутренняя ошибка: неожиданная фаза записи".into());
                return;
            }
        }
        self.session = None;
        self.reset_read_state();
        self.stage = Stage::Drain;
        self.deadline = now + DRAIN;
    }

    fn fail(&mut self, msg: String) {
        self.result = Some(Err(msg));
    }

    fn backup_path(&self) -> PathBuf {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let prefix = if self.blob_led { "led" } else { "config" };
        self.backup_dir.join(format!("{prefix}-{stamp}.bin"))
    }

    fn journal_path(&self) -> PathBuf {
        self.backup_dir.join(JOURNAL_FILE_NAME)
    }

    fn write_journal(&self, backup_path: &std::path::Path) -> std::io::Result<()> {
        let mut text = format!(
            "kind={}\nbackup_path={}\nbackup_len={}\ndevice=flydigi-v1\n",
            if self.blob_led { "led" } else { "config" },
            backup_path.display(),
            self.backup.len()
        );
        if let Some(model) = &self.device_model {
            text.push_str(&format!("model={model}\n"));
        }
        std::fs::write(self.journal_path(), text)
    }

    fn clear_journal(&mut self) {
        if self.journal_written {
            let _ = std::fs::remove_file(self.journal_path());
            self.journal_written = false;
        }
    }
}

/// Файл журнала намерения записи в каталоге бэкапов.
pub const JOURNAL_FILE_NAME: &str = "pending-device-write.txt";

/// Операция аварийного отката из журнала намерения в дальнейшей сессии.
/// None — журнала нет или он битый (битый журнал удаляется с предупреждением,
/// чтобы не зацикливаться на старте каждой сессии).
pub fn recovery_op_from_journal(backup_dir: &std::path::Path) -> Option<DeviceConfigOp> {
    let journal = backup_dir.join(JOURNAL_FILE_NAME);
    let text = std::fs::read_to_string(&journal).ok()?;
    let mut kind: Option<String> = None;
    let mut backup_path: Option<PathBuf> = None;
    let mut backup_len: Option<usize> = None;
    for line in text.lines() {
        if let Some((k, v)) = line.split_once('=') {
            match k.trim() {
                "kind" => kind = Some(v.trim().to_string()),
                "backup_path" => backup_path = Some(PathBuf::from(v.trim())),
                "backup_len" => backup_len = v.trim().parse().ok(),
                _ => {}
            }
        }
    }
    let invalid = |why: &str| {
        tracing::warn!(
            journal = %journal.display(),
            "журнал незавершённой записи битый ({why}), удаляю"
        );
        let _ = std::fs::remove_file(&journal);
        None
    };
    let (Some(kind), Some(path)) = (kind, backup_path) else {
        return invalid("нет kind/backup_path");
    };
    let Ok(backup) = std::fs::read(&path) else {
        return invalid("файл бэкапа не читается");
    };
    if let Some(len) = backup_len {
        if backup.len() != len {
            return invalid("длина бэкапа не совпадает с журналом");
        }
    }
    match kind.as_str() {
        "led" => Some(DeviceConfigOp::RollbackLed { backup }),
        "config" => Some(DeviceConfigOp::RollbackDeviceConfig { backup }),
        _ => invalid("неизвестный kind"),
    }
}

/// Восстановление незавершённой записи из штатного каталога бэкапов.
pub fn recovery_op() -> Option<DeviceConfigOp> {
    recovery_op_from_journal(&default_backup_dir())
}

/// Модель устройства из журнала намерения (строка `model=`). None —
/// журнала нет или строки нет: журналы до 2026-12-13 модель не записывали,
/// их откат выполняется как раньше (аудит 2026-12-13, P3-2).
pub fn recovery_journal_model() -> Option<String> {
    let text = std::fs::read_to_string(default_backup_dir().join(JOURNAL_FILE_NAME)).ok()?;
    text.lines()
        .find_map(|l| l.strip_prefix("model="))
        .map(|m| m.trim().to_string())
}

/// Журнал незавершённой записи от другой модели устройства: откат
/// пропускается, журнал архивируется с warn. Блоб LED/конфига поколения V1
/// не переносим между моделями — чужой откат давал вечный «откат не
/// подтверждён» и журнал, переживающий все сессии (аудит 2026-12-13, P3-2).
pub fn archive_mismatched_journal(
    backup_dir: &std::path::Path,
    journal_model: &str,
    current_model: &str,
) {
    let journal = backup_dir.join(JOURNAL_FILE_NAME);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let archive = backup_dir.join(format!("pending-device-write.archived-{stamp}.txt"));
    match std::fs::rename(&journal, &archive) {
        Ok(()) => tracing::warn!(
            journal_model,
            current_model,
            archive = %archive.display(),
            "журнал незавершённой записи относится к другой модели устройства: откат пропущен, журнал архивирован"
        ),
        Err(e) => tracing::warn!(
            error = %e,
            journal_model,
            current_model,
            "не удалось архивировать журнал чужой модели; откат пропущен"
        ),
    }
}

pub fn default_backup_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("flystation")
        .join("device-backups")
}

/// Сколько бэкапов конфигов хранить (аудит 2026-12-13, P2-4).
pub const BACKUPS_KEEP: usize = 10;

/// Retention бэкапов: оставить keep новейших led-*.bin/config-*.bin.
/// Бэкап, на который ссылается журнал незавершённой записи, защищён от
/// удаления (аварийный откат обязан его найти). Чужие файлы не трогаются.
pub fn prune_backups(dir: &std::path::Path, keep: usize) {
    let protected: Option<PathBuf> = std::fs::read_to_string(dir.join(JOURNAL_FILE_NAME))
        .ok()
        .and_then(|text| {
            text.lines()
                .find_map(|l| l.strip_prefix("backup_path="))
                .map(|p| PathBuf::from(p.trim()))
        });
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    // Имя несёт millis-штамп; сортируем по нему (численно, не лексически).
    let mut files: Vec<(u64, PathBuf)> = paths
        .iter()
        .filter_map(|p| {
            let name = p.file_name()?.to_str()?;
            let rest = name
                .strip_prefix("led-")
                .or_else(|| name.strip_prefix("config-"))?;
            let stamp = rest.strip_suffix(".bin")?.parse::<u64>().ok()?;
            Some((stamp, p.clone()))
        })
        .collect();
    files.sort_by_key(|(stamp, _)| *stamp);
    let excess = files.len().saturating_sub(keep);
    for (_, path) in files.into_iter().take(excess) {
        if protected.as_deref() == Some(path.as_path()) {
            continue;
        }
        let _ = std::fs::remove_file(&path);
    }
    // Архивы журналов чужой модели (P3-2) — тоже с лимитом.
    let mut archived: Vec<(u64, PathBuf)> = paths
        .iter()
        .filter_map(|p| {
            let name = p.file_name()?.to_str()?;
            let stamp = name
                .strip_prefix("pending-device-write.archived-")?
                .strip_suffix(".txt")?
                .parse::<u64>()
                .ok()?;
            Some((stamp, p.clone()))
        })
        .collect();
    archived.sort_by_key(|(stamp, _)| *stamp);
    let excess = archived.len().saturating_sub(keep);
    for (_, path) in archived.into_iter().take(excess) {
        let _ = std::fs::remove_file(&path);
    }
}

/// Retention в штатном каталоге бэкапов (вызов при старте демона и после
/// завершения операции с конфигом).
pub fn prune_default_backups() {
    prune_backups(&default_backup_dir(), BACKUPS_KEEP);
}

/// Сравнение записанного блоба с read-back: общий префикс обязан
/// совпасть, хвосты за его пределами — быть нулевыми.
pub fn config_blobs_match(written: &[u8], readback: &[u8]) -> bool {
    let n = written.len().min(readback.len());
    written[..n] == readback[..n]
        && written[n..].iter().all(|b| *b == 0)
        && readback[n..].iter().all(|b| *b == 0)
}

/// Яркость Basic LED из UI-процентов (0..100) в байт устройства:
/// шкала Light у V1 — полный диапазон байта (дефолт SDK 150).
fn basic_led_light(brightness_pct: u8) -> u8 {
    ((brightness_pct as u16 * 255) / 100) as u8
}

/// Скорость streamlined (UI 0..100) → период Basic LED. Та же
/// логарифмическая шкала, что `speed_to_loop_time` на странице
/// подсветки UI: 0 — медленно (50), 100 — предельно быстро (0).
fn led_speed_to_period(speed: u8) -> u8 {
    let v = speed as f32;
    if v >= 100.0 {
        return 0;
    }
    let lt = 50.0_f32.powf((100.0 - v) / 100.0);
    lt.round().clamp(1.0, 50.0) as u8
}

pub fn led_summary(cfg: &flydigi_proto::config::LedConfig, bytes: usize) -> String {
    let colors: Vec<String> = cfg
        .units
        .iter()
        .enumerate()
        .filter(|(_, u)| **u != [0, 0, 0])
        .take(12)
        .map(|(i, u)| format!("#{i}: {:02X}{:02X}{:02X}", u[0], u[1], u[2]))
        .collect();
    format!(
        "LED-конфиг устройства ({bytes} байт)\nверсия: {}.{}\nрежим (mode): {}\nяркость (light_scale): {}\nrgb_num: {}\nloop: {}..={}, время {}\nнечёрные юниты: {}",
        cfg.version[0],
        cfg.version[1],
        cfg.mode,
        cfg.light_scale,
        cfg.rgb_num,
        cfg.loop_start,
        cfg.loop_end,
        cfg.loop_time,
        if colors.is_empty() {
            "нет".to_string()
        } else {
            colors.join(", ")
        }
    )
}

/// Сводка основного конфига любого поколения: V2 — `parse_config`,
/// V1 (Vader 2 / 2 Pro, версия 0.1) — `parse_config_v1`. Отдельного
/// LED-блоба у V1 нет: подсветка показывается из Basic LED секции.
pub fn device_summary_any(blob: &[u8]) -> Result<String, String> {
    if is_v1_config(blob) {
        parse_config_v1(blob).map(|cfg| device_summary_v1(&cfg, blob.len()))
    } else {
        parse_config(blob).map(|cfg| device_summary(&cfg))
    }
}

pub fn device_summary_v1(cfg: &flydigi_proto::config::DeviceConfigV1, bytes: usize) -> String {
    let remapped: Vec<String> = cfg
        .keys
        .iter()
        .enumerate()
        .filter(|(_, t)| **t != 0xFF)
        .take(12)
        .map(|(i, t)| format!("{i}→{t}"))
        .collect();
    format!(
        "Основной конфиг устройства (поколение V1, {bytes} байт)\nверсия: {}.{}\nимя профиля: {}\nбазовый LED: режим {}, период {}, яркость {}, цвета {:02X?} и {:02X?}\nклавиш с ремапом: {}{}\nкривые стиков [zero,p0x,p0y,p1x,p1y]: левый {:?}; правый {:?}\nmotion устройства: тип {}, кнопка {}, метод {}, zero {}, чувствительность {}\nуровень мотора: {}\nхвост макросов: {} байт",
        cfg.version[0],
        cfg.version[1],
        config_name_v1(&cfg.name_raw),
        cfg.led.mode,
        cfg.led.period,
        cfg.led.light,
        cfg.led.color0,
        cfg.led.color1,
        remapped.len(),
        if remapped.is_empty() {
            String::new()
        } else {
            format!(" ({})", remapped.join(", "))
        },
        &cfg.joy[0..5],
        &cfg.joy[5..10],
        cfg.motion.map_type,
        cfg.motion.open_key_id,
        cfg.motion.open_map_method,
        cfg.motion.zero,
        cfg.motion.sensitivity,
        cfg.motor_level,
        cfg.macro_tail.len(),
    )
}

pub fn device_summary(cfg: &flydigi_proto::config::DeviceConfig) -> String {
    format!(
        "Основной конфиг устройства\nверсия: {}.{}\nдлина пакета: {}\nбазовый LED: режим {}, период {}, яркость {}, цвета {:02X?} и {:02X?}\nкривые: левый стик {:?}; правый стик {:?}; LT {:?}; RT {:?}\nmotion устройства: {:?}\nмоторы: {:?}\nхвост макросов: {} байт",
        cfg.version[0],
        cfg.version[1],
        cfg.package_length,
        cfg.led.mode,
        cfg.led.period,
        cfg.led.light,
        cfg.led.color0,
        cfg.led.color1,
        cfg.left_curve,
        cfg.right_curve,
        cfg.left_trigger_curve,
        cfg.right_trigger_curve,
        cfg.motion,
        cfg.motor,
        cfg.macro_tail.len()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use flydigi_proto::config::{
        parse_config, parse_config_v1, serialize_config, serialize_config_v1,
        serialize_led_write_blob, BasicLed, DeviceConfigV1, MotionConfigV1, CONFIG_BLOB_LEN,
        LED_BLOB_LEN,
    };

    #[derive(Default)]
    struct MockIo {
        written: Vec<Vec<u8>>,
    }

    impl ConfigIo for MockIo {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            self.written.push(data.to_vec());
            Ok(data.len())
        }
    }

    fn steady_blob(rgb: [u8; 3]) -> Vec<u8> {
        let mut cfg = parse_led_config(&vec![0u8; LED_BLOB_LEN]).unwrap();
        cfg.set_steady(rgb, 100);
        serialize_led_write_blob(&cfg)
    }

    fn read_packets(blob: &[u8], led: bool) -> Vec<[u8; 32]> {
        let cmd = if led { 229 } else { 235 };
        blob.chunks(10)
            .enumerate()
            .map(|(i, chunk)| {
                let mut p = [0u8; 32];
                p[0] = 0x04;
                p[1] = 0xFF;
                p[2] = 0xF0;
                p[3] = i as u8;
                p[5..5 + chunk.len()].copy_from_slice(chunk);
                p[15] = cmd;
                p
            })
            .collect()
    }

    fn ack_packet(idx: u8) -> [u8; 32] {
        ack_packet_for(idx, true)
    }

    fn ack_packet_for(idx: u8, led: bool) -> [u8; 32] {
        let mut p = [0u8; 32];
        p[0] = 0x04;
        p[1] = 0xFF;
        p[3] = idx;
        p[15] = if led { 231 } else { 234 }; // CMD_WRITE_LED/DEVICE_CONFIG
        p
    }

    fn tmp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "flystation-op-test-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Прокрутить Drain/Settle до отправки запроса/пакета.
    fn advance(io: &mut MockIo, r: &mut DeviceOpRunner, now: &mut Instant) {
        *now += DRAIN + Duration::from_millis(1);
        assert!(r.tick(io, *now).is_none());
    }

    /// Аудит 2026-12-13 (P2-4): retention бэкапов хранит keep новейших,
    /// не трогает чужие файлы и защищает бэкап активного журнала.
    #[test]
    fn prune_backups_keeps_newest_and_protects_journal_backup() {
        let dir = tmp_dir("prune");
        for i in 0..12u64 {
            std::fs::write(dir.join(format!("config-{}.bin", 1000 + i)), b"x").unwrap();
        }
        for i in 0..4u64 {
            std::fs::write(dir.join(format!("led-{}.bin", 2000 + i)), b"x").unwrap();
        }
        std::fs::write(dir.join("notes.txt"), b"x").unwrap();
        // Архивы журналов чужой модели (P3-2) — тоже с лимитом keep.
        for i in 0..12u64 {
            std::fs::write(
                dir.join(format!("pending-device-write.archived-{}.txt", 3000 + i)),
                b"kind=led\n",
            )
            .unwrap();
        }
        // Журнал ссылается на самый старый бэкап — он защищён.
        let protected = dir.join("config-1000.bin");
        std::fs::write(
            dir.join(JOURNAL_FILE_NAME),
            format!(
                "kind=config\nbackup_path={}\nbackup_len=1\n",
                protected.display()
            ),
        )
        .unwrap();
        prune_backups(&dir, 10);
        let left: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        // 16 бэкапов − 6 лишних = 10, но защищённый старый остаётся сверх
        // лимита: 11 бэкапов + журнал + notes.txt.
        assert!(left.contains(&"config-1000.bin".to_string()));
        assert!(left.contains(&"led-2003.bin".to_string()));
        assert!(left.contains(&"notes.txt".to_string()));
        assert!(left.contains(&JOURNAL_FILE_NAME.to_string()));
        assert!(!left.contains(&"config-1001.bin".to_string()));
        let bins = left.iter().filter(|n| n.ends_with(".bin")).count();
        assert_eq!(bins, 11);
        // 12 архивов − 2 лишних = 10 новейших.
        assert!(!left.contains(&"pending-device-write.archived-3000.txt".to_string()));
        assert!(!left.contains(&"pending-device-write.archived-3001.txt".to_string()));
        assert!(left.contains(&"pending-device-write.archived-3011.txt".to_string()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn read_led_success() {
        let now = Instant::now();
        let mut r = DeviceOpRunner::new(DeviceConfigOp::ReadLed, now);
        let mut io = MockIo::default();
        let mut t = now;
        advance(&mut io, &mut r, &mut t);
        assert_eq!(io.written.len(), 1);
        assert_eq!(io.written[0][1], 229);
        for p in read_packets(&steady_blob([0, 0, 255]), true) {
            r.feed(&p);
        }
        let res = r.tick(&mut io, t).unwrap().unwrap();
        assert!(res.contains("LED-конфиг устройства"));
        assert!(res.contains("0000FF"));
    }

    #[test]
    fn read_retries_then_fails() {
        let now = Instant::now();
        let mut r = DeviceOpRunner::new(DeviceConfigOp::ReadLed, now);
        let mut io = MockIo::default();
        let mut t = now;
        for attempt in 0..MAX_READ_ATTEMPTS {
            advance(&mut io, &mut r, &mut t);
            // Пакеты не приходят — таймаут чтения.
            t += READ_TIMEOUT + Duration::from_millis(1);
            let res = r.tick(&mut io, t);
            if attempt + 1 < MAX_READ_ATTEMPTS {
                assert!(res.is_none());
                t += SETTLE; // Settle выдерживаем в advance
            } else {
                assert!(res.unwrap().unwrap_err().contains("попытки исчерпаны"));
            }
        }
        assert_eq!(io.written.len(), MAX_READ_ATTEMPTS as usize);
    }

    #[test]
    fn read_merges_packets_across_retries() {
        // Живой Vader 2 теряет пакеты передачи 235 в каждой попытке:
        // попытка 1 приносит половину, попытка 2 досылает остальное —
        // ридер между попытками НЕ сбрасывается и блоб собирается.
        let now = Instant::now();
        let mut r = DeviceOpRunner::new(DeviceConfigOp::ReadDevice, now);
        let mut io = MockIo::default();
        let mut t = now;
        let mut raw = vec![0u8; CONFIG_BLOB_LEN];
        raw[0] = 1; // версия 1.x принимается parse_config (0.0 — нет)
        let blob = serialize_config(&parse_config(&raw).unwrap());
        let packets = read_packets(&blob, false);
        advance(&mut io, &mut r, &mut t);
        assert_eq!(io.written.len(), 1);
        for (i, p) in packets.iter().enumerate() {
            if i % 2 == 0 {
                r.feed(p);
            }
        }
        assert!(r.tick(&mut io, t).is_none());
        t += READ_TIMEOUT + Duration::from_millis(1);
        assert!(
            r.tick(&mut io, t).is_none(),
            "таймаут → повтор после Settle"
        );
        t += SETTLE;
        advance(&mut io, &mut r, &mut t);
        assert_eq!(
            io.written.len(),
            2,
            "вторая попытка отправляет запрос снова"
        );
        for (i, p) in packets.iter().enumerate() {
            if i % 2 == 1 {
                r.feed(p);
            }
        }
        let res = r.tick(&mut io, t).unwrap().unwrap();
        assert!(res.contains("Основной конфиг устройства"), "{res}");
    }

    #[test]
    fn read_fails_after_stalled_retries_despite_early_progress() {
        // Прогресс был, но потом устройство перестало присылать новое:
        // отказ после MAX_READ_ATTEMPTS попыток подряд без прогресса.
        let now = Instant::now();
        let mut r = DeviceOpRunner::new(DeviceConfigOp::ReadDevice, now);
        let mut io = MockIo::default();
        let mut t = now;
        let mut raw = vec![0u8; CONFIG_BLOB_LEN];
        raw[0] = 1;
        let blob = serialize_config(&parse_config(&raw).unwrap());
        let packets = read_packets(&blob, false);
        advance(&mut io, &mut r, &mut t);
        for p in packets.iter().take(10) {
            r.feed(p);
        }
        // Попытка 1 с прогрессом → не отказ, а повтор.
        t += READ_TIMEOUT + Duration::from_millis(1);
        assert!(r.tick(&mut io, t).is_none());
        let mut result = None;
        for a in 0..MAX_READ_ATTEMPTS {
            t += SETTLE;
            advance(&mut io, &mut r, &mut t);
            t += READ_TIMEOUT + Duration::from_millis(1);
            result = r.tick(&mut io, t);
            if a + 1 < MAX_READ_ATTEMPTS {
                assert!(result.is_none(), "попытка {a} без прогресса — ещё не отказ");
            }
        }
        let err = result.unwrap().unwrap_err();
        assert!(err.contains("попытки исчерпаны"), "{err}");
    }

    #[test]
    fn device_summary_any_dispatches_v1_blob() {
        // Живой Vader 2: версия 0.1, LED в основном блобе (команды 229 нет).
        let mut blob = vec![0xFFu8; CONFIG_BLOB_LEN];
        blob[0] = 0;
        blob[1] = 1;
        blob[14..24].copy_from_slice(&[32, 0, 30, 0, 0, 116, 255, 0, 116, 255]);
        blob[76] = 2; // motion type
        blob[80] = 25; // motion sensitivity
        let s = device_summary_any(&blob).unwrap();
        assert!(s.contains("поколение V1"), "{s}");
        assert!(s.contains("период 30"), "{s}");
        assert!(s.contains("[00, 74, FF]"), "{s}");
        // V2-блоб по-прежнему идёт через parse_config.
        let mut raw = vec![0u8; CONFIG_BLOB_LEN];
        raw[0] = 1;
        let s2 = device_summary_any(&raw).unwrap();
        assert!(s2.contains("Основной конфиг устройства"), "{s2}");
        assert!(!s2.contains("поколение V1"), "{s2}");
    }

    /// Синтетический V1-блоб на 520 байт (52 пакета чтения) по земельным
    /// меткам живого Vader 2: имя GBK, LED (32, mode 0, period 30,
    /// цвета 00 74 FF), дефолтные стики.
    fn v1_blob() -> Vec<u8> {
        let cfg = DeviceConfigV1 {
            version: [0, 1],
            name_raw: [
                0xce, 0xd2, 0xb5, 0xc4, 0xc4, 0xac, 0xc8, 0xcf, 0xc5, 0xe4, 0xd6, 0xc3,
            ],
            led: BasicLed {
                header: 32,
                mode: 0,
                period: 30,
                light: 0,
                color0: [0, 116, 255],
                color1: [0, 116, 255],
            },
            keys: [0xFF; 32],
            joy: [0, 64, 64, 127, 127, 0, 64, 64, 127, 127],
            reserved_66_76: [0, 127, 127, 255, 255, 0, 127, 127, 255, 255],
            motion: MotionConfigV1::default(),
            motor_level: 0,
            lunpan: [0, 0],
            macro_tail: vec![0; CONFIG_BLOB_LEN - 86],
        };
        serialize_config_v1(&cfg)
    }

    #[test]
    fn set_led_v1_steady_patches_basic_led_in_main_config() {
        // V1-модель: чтение/запись идут основным конфигом (235/234),
        // патчится только Basic LED, остальное — байт-в-байт из бэкапа.
        let dir = tmp_dir("v1led");
        let now = Instant::now();
        let backup_blob = v1_blob();
        assert_eq!(backup_blob.len(), CONFIG_BLOB_LEN);
        let mut expected_cfg = parse_config_v1(&backup_blob).unwrap();
        expected_cfg.led.color0 = [255, 0, 0];
        expected_cfg.led.color1 = [255, 0, 0];
        expected_cfg.led.light = 255; // brightness 100% → байт 255
        let expected_blob = serialize_config_v1(&expected_cfg);
        let mut r = DeviceOpRunner::new(
            DeviceConfigOp::SetLedV1Steady {
                rgb: [255, 0, 0],
                brightness: Some(100),
            },
            now,
        )
        .with_backup_dir(dir.clone());
        let mut io = MockIo::default();
        let mut t = now;
        advance(&mut io, &mut r, &mut t);
        assert_eq!(io.written[0][1], 235, "транспорт чтения — основной конфиг");
        for p in read_packets(&backup_blob, false) {
            r.feed(&p);
        }
        r.tick(&mut io, t);
        drive_write_for(&mut io, &mut r, &mut t, false);
        assert_eq!(r.phase, Phase::ReadBack);
        assert_eq!(io.written[1][1], 234, "транспорт записи — основной конфиг");
        advance(&mut io, &mut r, &mut t);
        for p in read_packets(&expected_blob, false) {
            r.feed(&p);
        }
        let res = r.tick(&mut io, t).unwrap().unwrap();
        assert!(res.contains("поколение V1"), "{res}");
        assert!(!dir.join(JOURNAL_FILE_NAME).exists(), "журнал очищен");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn led_speed_to_period_matches_ui_scale() {
        assert_eq!(led_speed_to_period(0), 50);
        assert_eq!(led_speed_to_period(100), 0);
        assert_eq!(led_speed_to_period(50), 7);
        assert_eq!(basic_led_light(0), 0);
        assert_eq!(basic_led_light(50), 127);
        assert_eq!(basic_led_light(100), 255);
    }

    /// Прокрутить запись блоба с ACK на каждый пакет.
    fn drive_write(io: &mut MockIo, r: &mut DeviceOpRunner, t: &mut Instant) {
        drive_write_for(io, r, t, true)
    }

    fn drive_write_for(io: &mut MockIo, r: &mut DeviceOpRunner, t: &mut Instant, led: bool) {
        advance(io, r, t); // заголовок
        let mut idx: u8 = 255; // ACK заголовка
        loop {
            r.feed(&ack_packet_for(idx, led));
            *t += Duration::from_millis(1);
            if r.tick(io, *t).is_some() {
                panic!("запись не должна завершиться ошибкой");
            }
            // Если сессия завершилась, tick перевёл в Drain read-back.
            if r.stage != Stage::Write {
                break;
            }
            idx = r.session.as_ref().unwrap().index() as u8;
        }
    }

    #[test]
    fn set_led_steady_full_cycle_with_backup_and_readback() {
        let dir = tmp_dir("steady");
        let now = Instant::now();
        let mut r = DeviceOpRunner::new(
            DeviceConfigOp::SetLedSteady {
                rgb: [255, 0, 0],
                brightness: Some(100),
            },
            now,
        )
        .with_backup_dir(dir.clone());
        let mut io = MockIo::default();
        let mut t = now;
        // Чтение бэкапа.
        advance(&mut io, &mut r, &mut t);
        let backup_blob = steady_blob([0, 0, 255]);
        for p in read_packets(&backup_blob, true) {
            r.feed(&p);
        }
        assert!(r.tick(&mut io, t).is_none());
        assert_eq!(r.phase, Phase::WriteNew);
        assert!(std::fs::read_dir(&dir).unwrap().count() >= 1);
        // Запись нового блоба.
        drive_write(&mut io, &mut r, &mut t);
        assert_eq!(r.phase, Phase::ReadBack);
        // Read-back совпадает.
        advance(&mut io, &mut r, &mut t);
        let expected = steady_blob([255, 0, 0]);
        for p in read_packets(&expected, true) {
            r.feed(&p);
        }
        let res = r.tick(&mut io, t).unwrap().unwrap();
        assert!(res.contains("FF0000"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn readback_mismatch_rolls_back_with_verification() {
        let dir = tmp_dir("rollback");
        let now = Instant::now();
        let mut r = DeviceOpRunner::new(
            DeviceConfigOp::SetLedSteady {
                rgb: [255, 0, 0],
                brightness: Some(100),
            },
            now,
        )
        .with_backup_dir(dir.clone());
        let mut io = MockIo::default();
        let mut t = now;
        advance(&mut io, &mut r, &mut t);
        let backup_blob = steady_blob([0, 0, 255]);
        for p in read_packets(&backup_blob, true) {
            r.feed(&p);
        }
        r.tick(&mut io, t);
        drive_write(&mut io, &mut r, &mut t);
        // Read-back НЕ совпал (устройство применило не всё).
        advance(&mut io, &mut r, &mut t);
        for p in read_packets(&steady_blob([0, 255, 0]), true) {
            r.feed(&p);
        }
        assert!(r.tick(&mut io, t).is_none());
        assert_eq!(r.phase, Phase::RollbackWrite);
        // Откат записью бэкапа.
        drive_write(&mut io, &mut r, &mut t);
        assert_eq!(r.phase, Phase::RollbackRead);
        advance(&mut io, &mut r, &mut t);
        for p in read_packets(&backup_blob, true) {
            r.feed(&p);
        }
        let err = r.tick(&mut io, t).unwrap().unwrap_err();
        assert!(err.contains("проверенный откат"), "{err}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn lost_ack_mid_write_skips_and_readback_decides() {
        let dir = tmp_dir("lostack");
        let now = Instant::now();
        let mut r = DeviceOpRunner::new(
            DeviceConfigOp::SetLedSteady {
                rgb: [255, 0, 0],
                brightness: Some(100),
            },
            now,
        )
        .with_backup_dir(dir.clone());
        let mut io = MockIo::default();
        let mut t = now;
        advance(&mut io, &mut r, &mut t);
        for p in read_packets(&steady_blob([0, 0, 255]), true) {
            r.feed(&p);
        }
        r.tick(&mut io, t);
        // Заголовок + первые пакеты с ACK.
        advance(&mut io, &mut r, &mut t);
        r.feed(&ack_packet(255));
        t += Duration::from_millis(1);
        r.tick(&mut io, t);
        // Один пакет ACK не получает: 3 таймаута → пропуск → продолжение.
        for _ in 0..3 {
            t += ACK_TIMEOUT + Duration::from_millis(1);
            assert!(r.tick(&mut io, t).is_none());
        }
        assert_eq!(r.stage, Stage::Drain);
        // Остальные пакеты подтверждаем.
        drive_write(&mut io, &mut r, &mut t);
        assert_eq!(r.phase, Phase::ReadBack);
        advance(&mut io, &mut r, &mut t);
        for p in read_packets(&steady_blob([255, 0, 0]), true) {
            r.feed(&p);
        }
        // Read-back совпал — потерянный ACK не считается провалом.
        assert!(r.tick(&mut io, t).unwrap().is_ok());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn readback_timeout_rolls_back_to_backup() {
        // Аудит 2026-12-10: несобранный read-back раньше завершался
        // ошибкой без отката — в устройстве оставался новый блоб.
        let dir = tmp_dir("rbtimeout");
        let now = Instant::now();
        let mut r = DeviceOpRunner::new(
            DeviceConfigOp::SetLedSteady {
                rgb: [255, 0, 0],
                brightness: Some(100),
            },
            now,
        )
        .with_backup_dir(dir.clone());
        let mut io = MockIo::default();
        let mut t = now;
        advance(&mut io, &mut r, &mut t);
        let backup_blob = steady_blob([0, 0, 255]);
        for p in read_packets(&backup_blob, true) {
            r.feed(&p);
        }
        r.tick(&mut io, t);
        drive_write(&mut io, &mut r, &mut t);
        assert_eq!(r.phase, Phase::ReadBack);
        // Read-back не приходит: MAX_READ_ATTEMPTS попыток с таймаутом.
        advance(&mut io, &mut r, &mut t);
        for attempt in 0..MAX_READ_ATTEMPTS {
            t += READ_TIMEOUT + Duration::from_millis(1);
            let res = r.tick(&mut io, t);
            if attempt + 1 < MAX_READ_ATTEMPTS {
                assert!(res.is_none());
                t += SETTLE;
                advance(&mut io, &mut r, &mut t);
            } else {
                assert!(res.is_none(), "терминальной ошибки нет — идёт откат");
            }
        }
        assert_eq!(r.phase, Phase::RollbackWrite);
        // Откат записью бэкапа + подтверждение.
        drive_write(&mut io, &mut r, &mut t);
        assert_eq!(r.phase, Phase::RollbackRead);
        advance(&mut io, &mut r, &mut t);
        for p in read_packets(&backup_blob, true) {
            r.feed(&p);
        }
        let err = r.tick(&mut io, t).unwrap().unwrap_err();
        assert!(err.contains("проверенный откат"), "{err}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn journal_recovers_interrupted_write() {
        // Аудит 2026-12-10: падение посреди записи раньше теряло бэкап.
        // Журнал пишется до первой записи; следующая сессия откатывает.
        let dir = tmp_dir("journal");
        let now = Instant::now();
        let backup_blob = steady_blob([0, 0, 255]);
        {
            let mut r = DeviceOpRunner::new(
                DeviceConfigOp::SetLedSteady {
                    rgb: [255, 0, 0],
                    brightness: Some(100),
                },
                now,
            )
            .with_backup_dir(dir.clone());
            let mut io = MockIo::default();
            let mut t = now;
            advance(&mut io, &mut r, &mut t);
            for p in read_packets(&backup_blob, true) {
                r.feed(&p);
            }
            assert!(r.tick(&mut io, t).is_none());
            assert_eq!(r.phase, Phase::WriteNew);
            let journal = std::fs::read_to_string(dir.join(JOURNAL_FILE_NAME)).unwrap();
            assert!(journal.contains("kind=led"), "{journal}");
            assert!(journal.contains("backup_path="), "{journal}");
            // "Падение" — раннер просто бросаем здесь.
        }
        let op = recovery_op_from_journal(&dir).expect("операция отката из журнала");
        let DeviceConfigOp::RollbackLed { backup } = op else {
            panic!("ожидался RollbackLed, получено {op:?}");
        };
        assert!(config_blobs_match(&backup, &backup_blob));
        // Recovery выполняет откат и чистит журнал по подтверждении.
        let mut r = DeviceOpRunner::new(DeviceConfigOp::RollbackLed { backup }, Instant::now())
            .with_backup_dir(dir.clone());
        let mut io = MockIo::default();
        let mut t = Instant::now();
        drive_write(&mut io, &mut r, &mut t);
        advance(&mut io, &mut r, &mut t);
        for p in read_packets(&backup_blob, true) {
            r.feed(&p);
        }
        let res = r.tick(&mut io, t).unwrap().unwrap();
        assert!(res.contains("LED-конфиг"));
        assert!(!dir.join(JOURNAL_FILE_NAME).exists(), "журнал очищен");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Аудит 2026-12-13 (P3-2): журнал несёт модель устройства; журнал
    /// чужой модели архивируется с warn вместо вечного «откат не подтверждён».
    #[test]
    fn journal_model_mismatch_archives_instead_of_rollback() {
        let dir = tmp_dir("journal-model");
        let backup_blob = steady_blob([0, 0, 255]);
        let backup_path = dir.join("led-1000.bin");
        std::fs::write(&backup_path, &backup_blob).unwrap();
        let mut r = DeviceOpRunner::new(
            DeviceConfigOp::SetLedSteady {
                rgb: [255, 0, 0],
                brightness: Some(100),
            },
            Instant::now(),
        )
        .with_backup_dir(dir.clone());
        r.set_device_model("Vader 4 Pro");
        r.backup = backup_blob.clone();
        r.write_journal(&backup_path).unwrap();
        let text = std::fs::read_to_string(dir.join(JOURNAL_FILE_NAME)).unwrap();
        assert!(text.contains("device=flydigi-v1"), "{text}");
        assert!(text.contains("model=Vader 4 Pro"), "{text}");
        // Та же модель — откат доступен.
        assert!(recovery_op_from_journal(&dir).is_some());
        // Другая модель — архив; журнал больше не триггерит откат.
        archive_mismatched_journal(&dir, "Vader 4 Pro", "Vader 2");
        assert!(!dir.join(JOURNAL_FILE_NAME).exists());
        assert!(recovery_op_from_journal(&dir).is_none());
        let archives: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("pending-device-write.archived-")
            })
            .collect();
        assert_eq!(archives.len(), 1);
        let archived = std::fs::read_to_string(archives[0].path()).unwrap();
        assert!(archived.contains("model=Vader 4 Pro"), "{archived}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn set_device_config_full_cycle() {
        // Сырая запись основного конфига через демона (этап 2): тот же
        // safety-цикл, что у LED, но blob и сводка — device-сторона.
        let dir = tmp_dir("devcycle");
        let now = Instant::now();
        let mut raw = vec![0u8; CONFIG_BLOB_LEN];
        raw[0] = 1; // версия 1.x принимается parse_config (0.0 — нет)
        let base_cfg = parse_config(&raw).unwrap();
        let backup_blob = serialize_config(&base_cfg);
        let mut new_cfg = base_cfg.clone();
        new_cfg.left_curve.curve_type = 2;
        let new_blob = serialize_config(&new_cfg);
        let mut r = DeviceOpRunner::new(
            DeviceConfigOp::SetDeviceConfig {
                blob: new_blob.clone(),
            },
            now,
        )
        .with_backup_dir(dir.clone());
        let mut io = MockIo::default();
        let mut t = now;
        advance(&mut io, &mut r, &mut t);
        for p in read_packets(&backup_blob, false) {
            r.feed(&p);
        }
        assert!(r.tick(&mut io, t).is_none());
        assert_eq!(r.phase, Phase::WriteNew);
        drive_write_for(&mut io, &mut r, &mut t, false);
        assert_eq!(r.phase, Phase::ReadBack);
        advance(&mut io, &mut r, &mut t);
        for p in read_packets(&new_blob, false) {
            r.feed(&p);
        }
        assert!(r
            .tick(&mut io, t)
            .unwrap()
            .unwrap()
            .contains("Основной конфиг"));
        assert!(!dir.join(JOURNAL_FILE_NAME).exists());
        std::fs::remove_dir_all(&dir).ok();
    }
}
