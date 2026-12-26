//! Step-by-step device config operations (audit 2026-12-04, P3).
//!
//! Previously, reading/writing the blob blocked the session loop for
//! seconds — in-game input froze. Now an operation is a state machine:
//! each session frame calls `tick` (send a packet / check deadlines) and
//! `feed` (parse incoming reports), while input reports keep flowing to
//! the virtual pad between config packets. The phase 5 safety model is
//! fully preserved: backup → write → read-back → verified rollback.
//!
//! Pure logic on top of the ConfigIo trait: testable with a mock, no hardware.

use crate::ipc::DeviceConfigOp;
use flydigi_proto::config::{
    config_name_v1, is_v1_config, parse_config, parse_config_v1, parse_led_config,
    read_config_request, serialize_config_v1, serialize_led_write_blob, write_ack, ConfigReader,
    ConfigWriteSession,
};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// How long to wait for config packets within a single request.
pub const READ_TIMEOUT: Duration = Duration::from_millis(1200);
/// How long to wait for an ACK for one write packet (a lost ACK is a normal situation).
pub const ACK_TIMEOUT: Duration = Duration::from_millis(800);
/// Consecutive packets that exhaust their ACK retries before the write
/// stops waiting for ACKs. Live log 2026-12-24: every LED data ACK timed
/// out, so each packet cost 3 sends × 800 ms and the write plus rollback
/// ran for minutes, with config reads queued behind it. After this many
/// unacked packets in a row the remaining packets are sent once each,
/// spaced by UNACKED_PACKET_SPACING, and read-back decides the result;
/// a mismatch still triggers the verified rollback.
const MAX_CONSECUTIVE_UNACKED: u8 = 3;
/// Spacing between packets once the ACK channel appears dead.
const UNACKED_PACKET_SPACING: Duration = Duration::from_millis(20);
/// Pause before re-requesting a read.
pub const SETTLE: Duration = Duration::from_millis(150);
/// Draining the hidraw queue before a request / after a lost ACK.
pub const DRAIN: Duration = Duration::from_millis(30);
/// Pause between the full main-config write and the full LED write on V4P.
/// The official DInput `BuildDataAndWrite` sends the main config first, waits
/// 500 ms, then sends the LED blob; a live power-cycle test confirmed that
/// this sequence persists the LED across power-off (2026-12-24).
pub const LED_PRELUDE_PAUSE: Duration = Duration::from_millis(500);
/// Consecutive read attempts WITHOUT progress (not a single new packet)
/// before giving up. A real Vader 2 on the 2.4G dongle loses ~15–20% of the
/// transfer-235 packets on EVERY attempt, concentrated in the tail (indices
/// ~36..49); the head (0..35) and the footer (50..52) arrive reliably. The
/// device actually sends 53 packets (0..52); we need 0..51 (520 bytes) and
/// ignore the extra footer packet. The accumulator tops up across attempts,
/// but the LAST missing tail packet can take many transfers to arrive: a live
/// capture needed 7 rounds, with 2–3 consecutive no-progress rounds right
/// before the final packet landed. The old limit of 3 gave up exactly there
/// ("read-back не совпал" → rollback → the LED write appeared to fail).
/// Failures is reset on any progress; 12 no-progress rounds make a premature
/// give-up vanishingly rare while a successful read still returns the instant
/// the blob completes (the budget only bounds the failure path).
const MAX_READ_ATTEMPTS: u8 = 12;
/// Overall ceiling on read attempts for one blob: a safeguard against
/// endlessly getting "one new packet per attempt".
const MAX_TOTAL_READ_ATTEMPTS: u8 = 40;

/// Write transport: implemented by HidRaw, mocked in tests.
pub trait ConfigIo {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize>;
}

impl ConfigIo for platform::linux::HidRaw {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        platform::linux::HidRaw::write(self, data)
    }
}

/// What we do in the current phase of the operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// ReadLed/ReadDevice: just read and summarize.
    ReadInfo,
    /// SetLed*: read the current blob (backup).
    ReadBackup,
    /// V4P LED write: read the full main config (840 B) that is re-sent
    /// unchanged before the LED blob (official DInput BuildDataAndWrite order).
    /// `rollback` selects the write phase to enter afterwards.
    ReadAuxConfig { rollback: bool },
    /// SetLed*: write the new blob.
    WriteNew,
    /// SetLed*: read back what was written.
    ReadBack,
    /// Rollback: write the backup.
    RollbackWrite,
    /// Rollback: read back the backup.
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
    /// Result routing: LED slot (true) or config (false).
    led: bool,
    /// Blob transport: LED blob (229/231) vs main config (235/234).
    /// For V1 LED write operations (V2/V2P) the transport is the main
    /// config (Basic LED patch), while the result routes to the LED slot.
    blob_led: bool,
    phase: Phase,
    stage: Stage,
    deadline: Instant,
    /// Consecutive read attempts without a new packet (reset on progress).
    failures: u8,
    /// Total attempts of the current read.
    total_attempts: u8,
    /// The reader's accumulator has been started for the current read:
    /// it is NOT reset between attempts (packets keep accumulating across transfers).
    primed: bool,
    /// Number of unique packets at the start of the current attempt.
    progress_mark: usize,
    reader: ConfigReader,
    session: Option<ConfigWriteSession>,
    acked: bool,
    /// Packets in a row that exhausted ACK retries in the current session.
    consecutive_unacked: u8,
    /// The ACK channel appears dead: send the remaining packets once,
    /// spaced, and let read-back verify the outcome.
    unacked_fast_mode: bool,
    backup: Vec<u8>,
    new_blob: Vec<u8>,
    write_blob: Vec<u8>,
    backup_dir: PathBuf,
    result: Option<Result<String, String>>,
    /// The intent journal has been written (backup on disk before the first
    /// write to the device): a crash mid-write is recovered by the next
    /// session rolling back from the journal (audit 2026-12-10, stage 2).
    journal_written: bool,
    backup_path_str: Option<String>,
    /// The V1 model the write targets: recorded in the journal so a
    /// recovery rollback does not land on a different model (audit P3-2).
    device_model: Option<String>,
    /// Last blob read (cache for GetDeviceBlob).
    last_blob: Vec<u8>,
    /// Full main config read for the V4P LED prelude (re-sent unchanged
    /// before the LED blob). Kept for rollback after a failed read-back.
    config_for_led: Vec<u8>,
    /// The main-config prelude write of the current V4P LED write has
    /// completed (the next write step is the LED blob itself).
    prelude_write_done: bool,
    /// Transport of the active read/write session: LED blob (229/231) or
    /// main config (235/234). Differs from `blob_led` during the V4P
    /// main-config prelude/read.
    active_led: bool,
}

impl DeviceOpRunner {
    pub fn new(op: DeviceConfigOp, now: Instant) -> Self {
        let led = op.is_led();
        let blob_led = led
            && !matches!(
                op,
                DeviceConfigOp::SetLedV1Steady { .. } | DeviceConfigOp::SetLedV1Streamlined { .. }
            );
        // Emergency rollback (Rollback*): the backup is already in hand — write immediately.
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
            config_for_led: Vec::new(),
            prelude_write_done: false,
            active_led: blob_led,
            stage: Stage::Drain,
            deadline: now + DRAIN,
            failures: 0,
            total_attempts: 0,
            primed: false,
            progress_mark: 0,
            session: None,
            acked: false,
            consecutive_unacked: 0,
            unacked_fast_mode: false,
            backup_dir: default_backup_dir(),
            result: None,
        }
    }

    /// Only the Vader 4 Pro has a confirmed LED persistence sequence:
    /// full main config (840 B) → 500 ms → full LED blob (500 B).
    /// Unverified models keep the plain LED path / remain read-only.
    fn needs_led_prelude(&self) -> bool {
        self.blob_led && self.device_model.as_deref() == Some("Vader 4 Pro")
    }

    /// The device model the blob is written for (intent journal and V4P
    /// LED prelude selection).
    pub fn set_device_model(&mut self, model: &str) {
        self.device_model = Some(model.to_string());
    }

    /// Last blob read (for the daemon's GetDeviceBlob cache).
    pub fn read_blob(&self) -> Option<&[u8]> {
        if self.last_blob.is_empty() {
            None
        } else {
            Some(&self.last_blob)
        }
    }

    /// Backup directory (a temporary one in tests).
    #[cfg(test)]
    pub fn with_backup_dir(mut self, dir: PathBuf) -> Self {
        self.backup_dir = dir;
        self
    }

    pub fn is_led(&self) -> bool {
        self.led
    }

    /// Feed the next report from hidraw. During Drain/Settle packets are
    /// ignored (draining the queue); the session keeps forwarding input
    /// reports to the virtual pad regardless of the operation.
    pub fn feed(&mut self, report: &[u8]) {
        match self.stage {
            Stage::Read => {
                self.reader.feed(report, self.active_led);
            }
            Stage::Write => {
                if let Some(ack) = write_ack(report, self.active_led) {
                    if let Some(session) = self.session.as_mut() {
                        if session.on_ack(ack) {
                            self.acked = true;
                            self.consecutive_unacked = 0;
                            self.unacked_fast_mode = false;
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// Operation step: send a packet/request, check deadlines.
    /// Some(result) — the operation is finished (success summary or error).
    /// On a terminal result with a confirmed outcome the intent journal is cleared;
    /// on an unconfirmed rollback the journal remains for the next session.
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
                    // Recovery rollback of a V4P LED write starts without the
                    // main-config backup: read the current main config first,
                    // then re-send it unchanged before the LED backup.
                    if self.needs_led_prelude()
                        && !self.prelude_write_done
                        && self.config_for_led.is_empty()
                    {
                        let rollback = self.phase == Phase::RollbackWrite;
                        self.phase = Phase::ReadAuxConfig { rollback };
                        self.session = None;
                        self.reset_read_state();
                        self.begin_read(io, now);
                    } else {
                        self.begin_or_resume_write(io, now);
                    }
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
                    // Progress = at least one new packet during this attempt:
                    // then the failures streak is reset (a real Vader 2
                    // assembles the blob piece by piece across many transfers).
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
                            // Audit 2026-12-10: an incomplete read-back after
                            // a write used to end in an error without rollback —
                            // the device kept the new/partial blob.
                            // Now a read-back timeout is also grounds for rollback.
                            Phase::ReadBack => {
                                tracing::warn!(
                                    "read-back после записи не собрался (попытки исчерпаны), откат к бэкапу"
                                );
                                self.write_blob = self.backup.clone();
                                self.phase = Phase::RollbackWrite;
                                self.prelude_write_done = false;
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
                    enum TimeoutAction {
                        LastPacket,
                        SendNext,
                        Skip { packet: usize, total: usize },
                    }
                    let action = {
                        let Some(session) = self.session.as_mut() else {
                            self.fail("сессия записи конфига потеряна".to_string());
                            return self.result.take();
                        };
                        // The device normally does not acknowledge the last
                        // packet — read-back makes the decision.
                        if session.index() + 1 >= session.parcel_count() {
                            TimeoutAction::LastPacket
                        } else if self.unacked_fast_mode {
                            // The packet was already sent once; move on
                            // without an ACK wait or a retry.
                            session.skip_unacked();
                            TimeoutAction::SendNext
                        } else if session.on_timeout() {
                            TimeoutAction::SendNext
                        } else {
                            let packet = session.index() + 1;
                            let total = session.parcel_count();
                            session.skip_unacked();
                            TimeoutAction::Skip { packet, total }
                        }
                    };
                    match action {
                        TimeoutAction::LastPacket => {
                            tracing::info!(
                                "последний пакет не подтверждён (штатно), проверяю read-back"
                            );
                            self.on_write_done(now);
                            return self.result.take();
                        }
                        TimeoutAction::SendNext => self.send_current_packet(io, now),
                        TimeoutAction::Skip { packet, total } => {
                            // ACK lost after retries: skip the packet and
                            // continue writing; read-back will verify.
                            tracing::warn!(
                                packet,
                                total,
                                "ACK не пришёл после повторов — пропускаю пакет, проверю read-back"
                            );
                            self.consecutive_unacked = self.consecutive_unacked.saturating_add(1);
                            if self.consecutive_unacked >= MAX_CONSECUTIVE_UNACKED {
                                self.unacked_fast_mode = true;
                                tracing::warn!(
                                    consecutive = self.consecutive_unacked,
                                    "ACK не приходят подряд — отправляю оставшиеся пакеты без ожидания ACK, результат проверит read-back"
                                );
                            }
                            self.stage = Stage::Drain;
                            self.deadline = now + DRAIN;
                        }
                    }
                }
            }
        }
        self.result.take()
    }

    /// Reset read state: the next read starts with a clean reader.
    fn reset_read_state(&mut self) {
        self.failures = 0;
        self.total_attempts = 0;
        self.primed = false;
        self.progress_mark = 0;
    }

    fn begin_read(&mut self, io: &mut impl ConfigIo, now: Instant) {
        let led = self.blob_led && !matches!(self.phase, Phase::ReadAuxConfig { .. });
        self.active_led = led;
        if let Err(e) = io.write(&read_config_request(led, 0)) {
            self.fail(format!("не удалось отправить запрос чтения конфига: {e}"));
            return;
        }
        // Retries do NOT reset the accumulator: packets from different
        // transfers keep assembling one blob (a real Vader 2 loses packets
        // on every transfer). Reset only at the start of a new read.
        if !self.primed {
            self.reader = ConfigReader::new(led);
            self.primed = true;
        }
        self.total_attempts += 1;
        self.progress_mark = self.reader.received();
        self.stage = Stage::Read;
        self.deadline = now + READ_TIMEOUT;
    }

    fn begin_or_resume_write(&mut self, io: &mut impl ConfigIo, now: Instant) {
        if self.session.is_none() {
            let prelude = self.needs_led_prelude() && !self.prelude_write_done;
            let (led, data) = if prelude {
                if self.config_for_led.is_empty() {
                    self.fail("не прочитан основной конфиг для записи LED".to_string());
                    return;
                }
                (false, self.config_for_led.clone())
            } else {
                (self.blob_led, self.write_blob.clone())
            };
            self.active_led = led;
            match ConfigWriteSession::try_new(&data, 0, led) {
                Ok(session) => {
                    self.session = Some(session);
                    self.consecutive_unacked = 0;
                    self.unacked_fast_mode = false;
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
            // Same as with lost ACKs: read-back decides the actual state;
            // on a mismatch there will be a rollback.
            let prelude_failed = self.needs_led_prelude() && !self.prelude_write_done;
            match self.phase {
                Phase::WriteNew if prelude_failed => {
                    // The unchanged main-config prelude could not be sent:
                    // restore the LED backup through the same verified cycle.
                    self.write_blob = self.backup.clone();
                    self.phase = Phase::RollbackWrite;
                    self.prelude_write_done = false;
                    self.reset_read_state();
                    self.session = None;
                    self.stage = Stage::Drain;
                    self.deadline = now + DRAIN;
                }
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
        self.deadline = now
            + if self.unacked_fast_mode {
                UNACKED_PACKET_SPACING
            } else {
                ACK_TIMEOUT
            };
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
                        // V1 (Vader 2/2 Pro): patch only Basic LED in the
                        // main config we read; everything else stays byte-for-byte.
                        DeviceConfigOp::SetLedV1Steady { rgb, brightness } => {
                            let mut cfg = parse_config_v1(&self.backup)?;
                            cfg.led.color0 = *rgb;
                            cfg.led.color1 = *rgb;
                            if let Some(b) = brightness {
                                cfg.led.light = basic_led_light(*b);
                            }
                            // Force Static mode. VERIFIED on a live Vader 2
                            // (fw 6155, 2.4G dongle) 2026-12-22: the V1 Basic LED
                            // mode enum is NOT the V4P NewLedConfig enum. Here
                            // mode 0 = static/steady, mode 1 = streamlined, and
                            // mode 5 is a pulsing mode (period>0 pulses, period=0
                            // turns the LED off). The earlier guess mode=5 left
                            // the pad pulsing / dark. period is meaningless for a
                            // static light; zero it so no blink period survives.
                            cfg.led.mode = 0; // V1 Basic LED static
                            cfg.led.period = 0;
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
                        // Intent journal BEFORE the first write to the device:
                        // a crash/disconnect mid-write is recovered by rolling
                        // back from this backup in the next session.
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
                        self.config_for_led.clear();
                        self.prelude_write_done = false;
                        if self.needs_led_prelude() {
                            // V4P: read the full main config (840 B) and re-send
                            // it unchanged before the LED blob.
                            self.phase = Phase::ReadAuxConfig { rollback: false };
                        } else {
                            self.phase = Phase::WriteNew;
                        }
                        self.session = None;
                        self.reset_read_state();
                        self.stage = Stage::Drain;
                        self.deadline = now + DRAIN;
                    }
                    Err(e) => self.fail(format!("разбор конфига для записи не удался: {e}")),
                }
            }
            Phase::ReadAuxConfig { rollback } => {
                self.config_for_led = blob;
                tracing::info!(
                    bytes = self.config_for_led.len(),
                    rollback,
                    "основной конфиг для V4P LED-записи прочитан"
                );
                self.phase = if rollback {
                    Phase::RollbackWrite
                } else {
                    Phase::WriteNew
                };
                self.prelude_write_done = false;
                self.session = None;
                self.reset_read_state();
                self.stage = Stage::Drain;
                self.deadline = now + DRAIN;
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
                    self.prelude_write_done = false;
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
            Phase::WriteNew | Phase::RollbackWrite => {
                if self.needs_led_prelude() && !self.prelude_write_done {
                    // Main config (840 B) sent unchanged; wait 500 ms and then
                    // send the full 500-byte LED blob (official DInput order).
                    self.prelude_write_done = true;
                    self.session = None;
                    self.stage = Stage::Drain;
                    self.deadline = now + LED_PRELUDE_PAUSE;
                    tracing::info!(
                        pause_ms = LED_PRELUDE_PAUSE.as_millis(),
                        "основной конфиг записан, пауза перед записью LED"
                    );
                } else {
                    self.phase = if self.phase == Phase::WriteNew {
                        Phase::ReadBack
                    } else {
                        Phase::RollbackRead
                    };
                    self.session = None;
                    self.reset_read_state();
                    self.stage = Stage::Drain;
                    self.deadline = now + DRAIN;
                }
            }
            _ => {
                self.fail("внутренняя ошибка: неожиданная фаза записи".into());
            }
        }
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

/// Write-intent journal file in the backup directory.
pub const JOURNAL_FILE_NAME: &str = "pending-device-write.txt";

/// Emergency rollback operation from the intent journal in a later session.
/// None — no journal or it is corrupt (a corrupt journal is deleted with a
/// warning so it doesn't loop at the start of every session).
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
    if kind == "sleep" {
        if backup.len() != 1 {
            return invalid("бэкап таймера сна должен быть 1 байт");
        }
        return Some(DeviceConfigOp::RollbackSleep { backup: backup[0] });
    }
    match kind.as_str() {
        "led" => Some(DeviceConfigOp::RollbackLed { backup }),
        "config" => Some(DeviceConfigOp::RollbackDeviceConfig { backup }),
        _ => invalid("неизвестный kind"),
    }
}

/// Recover an interrupted write from the default backup directory.
pub fn recovery_op() -> Option<DeviceConfigOp> {
    recovery_op_from_journal(&default_backup_dir())
}

/// Device model from the intent journal (the `model=` line). None —
/// no journal or no such line: journals before 2026-12-13 did not record
/// the model, their rollback proceeds as before (audit 2026-12-13, P3-2).
pub fn recovery_journal_model() -> Option<String> {
    let text = std::fs::read_to_string(default_backup_dir().join(JOURNAL_FILE_NAME)).ok()?;
    text.lines()
        .find_map(|l| l.strip_prefix("model="))
        .map(|m| m.trim().to_string())
}

/// An interrupted-write journal from a different device model: the rollback
/// is skipped and the journal is archived with a warn. V1-generation LED/config
/// blobs are not portable between models — a foreign rollback produced an
/// endless "rollback not confirmed" and a journal surviving every session
/// (audit 2026-12-13, P3-2).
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

/// How many config backups to keep (audit 2026-12-13, P2-4).
pub const BACKUPS_KEEP: usize = 10;

/// Backup retention: keep the `keep` newest led-*.bin/config-*.bin.
/// The backup referenced by an interrupted-write journal is protected from
/// deletion (the emergency rollback must find it). Foreign files are untouched.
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
    // The name carries a millis timestamp; sort by it (numerically, not lexically).
    let mut files: Vec<(u64, PathBuf)> = paths
        .iter()
        .filter_map(|p| {
            let name = p.file_name()?.to_str()?;
            let rest = name
                .strip_prefix("led-")
                .or_else(|| name.strip_prefix("config-"))
                .or_else(|| name.strip_prefix("sleep-"))?;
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
    // Archives of foreign-model journals (P3-2) are capped too.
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

/// Retention in the default backup directory (called at daemon startup and
/// after a config operation finishes).
pub fn prune_default_backups() {
    prune_backups(&default_backup_dir(), BACKUPS_KEEP);
}

/// Compare the written blob with the read-back: the common prefix must
/// match, and the tails beyond it must be zero.
pub fn config_blobs_match(written: &[u8], readback: &[u8]) -> bool {
    let n = written.len().min(readback.len());
    written[..n] == readback[..n]
        && written[n..].iter().all(|b| *b == 0)
        && readback[n..].iter().all(|b| *b == 0)
}

/// Basic LED brightness from UI percent (0..100) to the device byte:
/// the V1 Light scale spans the full byte range (SDK default 150).
fn basic_led_light(brightness_pct: u8) -> u8 {
    ((brightness_pct as u16 * 255) / 100) as u8
}

/// Streamlined speed for V1 (Vader 2 / 2 Pro) → Basic LED period.
/// The UI sends the composite scale `speed = 100 - lt`, where
/// lt = 50^((100-slider)/100) ∈ [0,50] (`speed_to_loop_time` on the UI
/// lighting page — it round-trips exactly for the V2 LED blob, whose
/// loop_time = 100 - speed). Recover lt and map it onto a SLOWER V1 period
/// range (owner feedback 2026-12-21): the old double-log composition gave
/// slider 0 → period 7 (too fast) and slider 100 → 0 (no delay). Now
/// lt=50 (slider 0) → 28 (≈4× slower than before) and lt=0 (slider 100) → 5
/// (significantly slower than the old no-delay 0), logarithmic in between.
/// The whole range stays inside the historical 0..50 byte span — no
/// unverified firmware territory. V2 (Vader 4 Pro) is NOT affected: it uses
/// `LedConfig::set_streamlined` with the unchanged loop_time scale.
fn led_speed_to_period(speed: u8) -> u8 {
    let lt = (100u8.saturating_sub(speed)).min(50) as f32;
    let period = 5.0_f32 * (28.0_f32 / 5.0).powf(lt / 50.0);
    period.round().clamp(1.0, 50.0) as u8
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

/// Summary of the main config for any generation: V2 — `parse_config`,
/// V1 (Vader 2 / 2 Pro, version 0.1) — `parse_config_v1`. V1 has no
/// separate LED blob: the lighting is shown from the Basic LED section.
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
        LED_BLOB_LEN, PARCEL_LEN,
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

    /// Advance Drain/Settle until the request/packet is sent.
    fn advance(io: &mut MockIo, r: &mut DeviceOpRunner, now: &mut Instant) {
        *now += DRAIN + Duration::from_millis(1);
        assert!(r.tick(io, *now).is_none());
    }

    /// Audit 2026-12-13 (P2-4): backup retention keeps the `keep` newest,
    /// leaves foreign files alone and protects the active journal's backup.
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
        // Archives of foreign-model journals (P3-2) are capped at keep too.
        for i in 0..12u64 {
            std::fs::write(
                dir.join(format!("pending-device-write.archived-{}.txt", 3000 + i)),
                b"kind=led\n",
            )
            .unwrap();
        }
        // The journal references the oldest backup — it is protected.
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
        // 16 backups − 6 excess = 10, but the protected old one stays beyond
        // the limit: 11 backups + journal + notes.txt.
        assert!(left.contains(&"config-1000.bin".to_string()));
        assert!(left.contains(&"led-2003.bin".to_string()));
        assert!(left.contains(&"notes.txt".to_string()));
        assert!(left.contains(&JOURNAL_FILE_NAME.to_string()));
        assert!(!left.contains(&"config-1001.bin".to_string()));
        let bins = left.iter().filter(|n| n.ends_with(".bin")).count();
        assert_eq!(bins, 11);
        // 12 archives − 2 excess = the 10 newest.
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
            // No packets arrive — read timeout.
            t += READ_TIMEOUT + Duration::from_millis(1);
            let res = r.tick(&mut io, t);
            if attempt + 1 < MAX_READ_ATTEMPTS {
                assert!(res.is_none());
                t += SETTLE; // Settle is waited out in advance
            } else {
                assert!(res.unwrap().unwrap_err().contains("попытки исчерпаны"));
            }
        }
        assert_eq!(io.written.len(), MAX_READ_ATTEMPTS as usize);
    }

    #[test]
    fn read_merges_packets_across_retries() {
        // A live Vader 2 loses transfer-235 packets on every attempt:
        // attempt 1 brings half, attempt 2 delivers the rest —
        // the reader is NOT reset between attempts and the blob assembles.
        let now = Instant::now();
        let mut r = DeviceOpRunner::new(DeviceConfigOp::ReadDevice, now);
        let mut io = MockIo::default();
        let mut t = now;
        let mut raw = vec![0u8; CONFIG_BLOB_LEN];
        raw[0] = 1; // version 1.x is accepted by parse_config (0.0 is not)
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
        // There was progress, but then the device stopped sending anything new:
        // failure after MAX_READ_ATTEMPTS consecutive attempts without progress.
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
        // Attempt 1 with progress → not a failure, but a retry.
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
    fn read_completes_when_last_packet_lands_after_many_empty_rounds() {
        // Regression (owner report 2026-12-22): on a 2.4G Vader 2 the last
        // missing tail packet can take several no-progress transfers to arrive
        // (a live capture needed 7 rounds, with 2–3 empty rounds right before
        // the final packet landed). The old 3-round no-progress limit gave up
        // exactly there → "read-back не совпал" → rollback → the LED write
        // appeared to fail. The budget must outlast that stall.
        let now = Instant::now();
        let mut r = DeviceOpRunner::new(DeviceConfigOp::ReadDevice, now);
        let mut io = MockIo::default();
        let mut t = now;
        let mut raw = vec![0u8; CONFIG_BLOB_LEN];
        raw[0] = 1;
        let blob = serialize_config(&parse_config(&raw).unwrap());
        let packets = read_packets(&blob, false);
        let last = packets.len() - 1;
        advance(&mut io, &mut r, &mut t);
        // Everything except the last packet arrives on the first transfer.
        for p in packets.iter().take(last) {
            r.feed(p);
        }
        // Five no-progress rounds: the old limit (3) would have failed here.
        for _ in 0..5 {
            t += READ_TIMEOUT + Duration::from_millis(1);
            assert!(r.tick(&mut io, t).is_none(), "ещё не отказ");
            t += SETTLE;
            advance(&mut io, &mut r, &mut t);
        }
        // The last packet finally lands.
        r.feed(&packets[last]);
        let res = r.tick(&mut io, t).unwrap().unwrap();
        assert!(res.contains("Основной конфиг устройства"), "{res}");
    }

    #[test]
    fn device_summary_any_dispatches_v1_blob() {
        // Live Vader 2: version 0.1, LED in the main blob (no command 229).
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
        // A V2 blob still goes through parse_config.
        let mut raw = vec![0u8; CONFIG_BLOB_LEN];
        raw[0] = 1;
        let s2 = device_summary_any(&raw).unwrap();
        assert!(s2.contains("Основной конфиг устройства"), "{s2}");
        assert!(!s2.contains("поколение V1"), "{s2}");
    }

    /// Synthetic 520-byte V1 blob (52 read packets) based on ground-truth
    /// captures from a live Vader 2: GBK name, LED (32, mode 0, period 30,
    /// colors 00 74 FF), default sticks.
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
        // V1 model: read/write go through the main config (235/234),
        // only Basic LED is patched, the rest is byte-for-byte from the backup.
        let dir = tmp_dir("v1led");
        let now = Instant::now();
        let backup_blob = v1_blob();
        assert_eq!(backup_blob.len(), CONFIG_BLOB_LEN);
        let mut expected_cfg = parse_config_v1(&backup_blob).unwrap();
        expected_cfg.led.color0 = [255, 0, 0];
        expected_cfg.led.color1 = [255, 0, 0];
        expected_cfg.led.light = 255; // brightness 100% → byte 255
                                      // Static forces mode 0 and zeroes the period (verified on a live Vader 2
                                      // 2026-12-22): the V1 Basic LED enum is NOT the V4P one — mode 0 is
                                      // static, mode 5 pulses / goes dark. Backup period here is 30 → must be 0.
        expected_cfg.led.mode = 0;
        expected_cfg.led.period = 0;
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
    fn set_led_v1_steady_stops_a_pulsing_pad() {
        // Regression (owner report 2026-12-22): a V2 stored in a pulsing mode
        // kept pulsing after «steady». Verified on the live pad: V1 Basic LED
        // mode 5 pulses (period>0) / goes dark (period=0); static is mode 0.
        // Steady must force mode 0 + period 0 regardless of the stored mode.
        let dir = tmp_dir("v1led_pulsing");
        let now = Instant::now();
        let mut pulsing_cfg = parse_config_v1(&v1_blob()).unwrap();
        pulsing_cfg.led.mode = 5; // pulsing mode on V1 (NOT steady)
        pulsing_cfg.led.period = 6;
        let backup_blob = serialize_config_v1(&pulsing_cfg);
        let mut r = DeviceOpRunner::new(
            DeviceConfigOp::SetLedV1Steady {
                rgb: [0, 255, 0],
                brightness: Some(80),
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
        r.tick(&mut io, t);
        // The prepared blob: Basic LED mode byte (offset 15) is static 0 and the
        // period byte (offset 16) is zeroed.
        assert_eq!(r.new_blob[15], 0, "steady обязан переключить режим на 0");
        assert_eq!(r.new_blob[16], 0, "steady обязан обнулить период");
        assert_eq!(r.new_blob[14], 32, "header LED не трогаем");
        drive_write_for(&mut io, &mut r, &mut t, false);
        assert_eq!(r.phase, Phase::ReadBack);
        advance(&mut io, &mut r, &mut t);
        for p in read_packets(&r.new_blob.clone(), false) {
            r.feed(&p);
        }
        let res = r.tick(&mut io, t).unwrap().unwrap();
        assert!(res.contains("поколение V1"), "{res}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn led_speed_to_period_matches_ui_scale() {
        // UI composite speed = 100 - lt: slider 0 → speed 50 (lt 50),
        // slider 100 → speed 100 (lt 0), slider 50 → speed ≈ 93 (lt ≈ 7).
        // Owner feedback 2026-12-21: the whole V1 range is slower now —
        // slowest 28 (≈4× the old effective 7), fastest 5 (was 0).
        assert_eq!(led_speed_to_period(50), 28);
        assert_eq!(led_speed_to_period(100), 5);
        assert_eq!(led_speed_to_period(75), 12);
        // Out-of-UI inputs clamp safely into the historical byte span.
        assert_eq!(led_speed_to_period(0), 28);
        assert!(led_speed_to_period(100) >= 1);
        // Monotonic: higher speed → shorter period, never faster than 5.
        let mut prev = 255u8;
        for speed in 50..=100 {
            let p = led_speed_to_period(speed);
            assert!(p <= prev, "speed {speed}: period {p} > prev {prev}");
            assert!(
                (5..=28).contains(&p),
                "speed {speed}: period {p} out of range"
            );
            prev = p;
        }
        assert_eq!(basic_led_light(0), 0);
        assert_eq!(basic_led_light(50), 127);
        assert_eq!(basic_led_light(100), 255);
    }

    /// Synthetic V4P main config (version 1.3, 84 parcels = 840 bytes).
    fn v4p_config_blob() -> Vec<u8> {
        let mut raw = vec![0u8; 84 * PARCEL_LEN];
        raw[0] = 1;
        raw[1] = 3;
        raw[2] = 84;
        raw[226] = 0xA5; // distinctive tail byte: must be re-sent unchanged
        raw
    }

    fn drive_write_for(io: &mut MockIo, r: &mut DeviceOpRunner, t: &mut Instant, led: bool) {
        advance(io, r, t); // header
        let mut idx: u8 = 255; // header ACK
        loop {
            r.feed(&ack_packet_for(idx, led));
            *t += Duration::from_millis(1);
            if r.tick(io, *t).is_some() {
                panic!("запись не должна завершиться ошибкой");
            }
            // If the session finished, tick moved to the next Drain.
            if r.stage != Stage::Write {
                break;
            }
            idx = r.session.as_ref().unwrap().index() as u8;
        }
    }

    /// Read the aux main config for a V4P LED write (already in ReadAuxConfig).
    fn read_aux_config(io: &mut MockIo, r: &mut DeviceOpRunner, t: &mut Instant, cfg: &[u8]) {
        advance(io, r, t);
        assert_eq!(io.written.last().unwrap()[1], 235, "чтение aux-конфига");
        for p in read_packets(cfg, false) {
            r.feed(&p);
        }
        assert!(r.tick(io, *t).is_none());
    }

    /// Drive the V4P LED write sequence from the write Drain:
    /// full main config (234) → 500 ms pause → full LED (231).
    fn drive_v4p_led_write(io: &mut MockIo, r: &mut DeviceOpRunner, t: &mut Instant) {
        assert!(matches!(r.phase, Phase::WriteNew | Phase::RollbackWrite));
        assert_eq!(r.stage, Stage::Drain);
        drive_write_for(io, r, t, false);
        assert_eq!(r.stage, Stage::Drain, "пауза 500 мс перед LED");
        *t += LED_PRELUDE_PAUSE + Duration::from_millis(1);
        drive_write_for(io, r, t, true);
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
        r.set_device_model("Vader 4 Pro");
        let mut io = MockIo::default();
        let mut t = now;
        // Reading the LED backup.
        advance(&mut io, &mut r, &mut t);
        assert_eq!(io.written[0][1], 229);
        let backup_blob = steady_blob([0, 0, 255]);
        for p in read_packets(&backup_blob, true) {
            r.feed(&p);
        }
        assert!(r.tick(&mut io, t).is_none());
        assert_eq!(r.phase, Phase::ReadAuxConfig { rollback: false });
        assert!(std::fs::read_dir(&dir).unwrap().count() >= 1);
        // V4P prelude: read the full 840-byte main config, re-send unchanged.
        let cfg_blob = v4p_config_blob();
        read_aux_config(&mut io, &mut r, &mut t, &cfg_blob);
        assert_eq!(r.phase, Phase::WriteNew);
        assert_eq!(r.config_for_led, cfg_blob);
        drive_v4p_led_write(&mut io, &mut r, &mut t);
        assert_eq!(r.phase, Phase::ReadBack);
        // Verify the actual packet order and payloads: config 84/84 → LED 50/50.
        let cfg_header = io
            .written
            .iter()
            .position(|p| p.len() >= 2 && p[1] == 234)
            .expect("config write header");
        let led_header = io
            .written
            .iter()
            .position(|p| p.len() >= 2 && p[1] == 231)
            .expect("LED write header");
        assert!(led_header > cfg_header + 84);
        assert_eq!(io.written[cfg_header][2], 84);
        assert_eq!(io.written[led_header][3], 50);
        let sent_cfg: Vec<u8> = io.written[cfg_header + 1..cfg_header + 1 + 84]
            .iter()
            .flat_map(|p| p[2..12].iter().copied())
            .collect();
        assert_eq!(sent_cfg, cfg_blob, "основной конфиг уходит без изменений");
        let expected = steady_blob([255, 0, 0]);
        let sent_led: Vec<u8> = io.written[led_header + 1..led_header + 1 + 50]
            .iter()
            .flat_map(|p| p[2..12].iter().copied())
            .collect();
        assert_eq!(sent_led, expected, "LED уходит полностью 500 байт (50/50)");
        // Read-back matches.
        advance(&mut io, &mut r, &mut t);
        for p in read_packets(&expected, true) {
            r.feed(&p);
        }
        let res = r.tick(&mut io, t).unwrap().unwrap();
        assert!(res.contains("FF0000"));
        assert!(!dir.join(JOURNAL_FILE_NAME).exists(), "журнал очищен");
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
        r.set_device_model("Vader 4 Pro");
        let mut io = MockIo::default();
        let mut t = now;
        advance(&mut io, &mut r, &mut t);
        let backup_blob = steady_blob([0, 0, 255]);
        for p in read_packets(&backup_blob, true) {
            r.feed(&p);
        }
        r.tick(&mut io, t);
        let cfg_blob = v4p_config_blob();
        read_aux_config(&mut io, &mut r, &mut t, &cfg_blob);
        drive_v4p_led_write(&mut io, &mut r, &mut t);
        assert_eq!(r.phase, Phase::ReadBack);
        // Read-back did NOT match (the device did not apply everything).
        advance(&mut io, &mut r, &mut t);
        for p in read_packets(&steady_blob([0, 255, 0]), true) {
            r.feed(&p);
        }
        assert!(r.tick(&mut io, t).is_none());
        assert_eq!(r.phase, Phase::RollbackWrite);
        // Rollback repeats the same V4P sequence with the LED backup.
        drive_v4p_led_write(&mut io, &mut r, &mut t);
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
        r.set_device_model("Vader 4 Pro");
        let mut io = MockIo::default();
        let mut t = now;
        advance(&mut io, &mut r, &mut t);
        for p in read_packets(&steady_blob([0, 0, 255]), true) {
            r.feed(&p);
        }
        r.tick(&mut io, t);
        let cfg_blob = v4p_config_blob();
        read_aux_config(&mut io, &mut r, &mut t, &cfg_blob);
        // Drive the config prelude, then start the LED write.
        drive_write_for(&mut io, &mut r, &mut t, false);
        t += LED_PRELUDE_PAUSE + Duration::from_millis(1);
        advance(&mut io, &mut r, &mut t); // LED header
        r.feed(&ack_packet(255));
        t += Duration::from_millis(1);
        r.tick(&mut io, t);
        // One LED packet gets no ACK: 3 timeouts → skip → continue.
        for _ in 0..3 {
            t += ACK_TIMEOUT + Duration::from_millis(1);
            assert!(r.tick(&mut io, t).is_none());
        }
        assert_eq!(r.stage, Stage::Drain);
        // Acknowledge the remaining LED packets.
        drive_write_for(&mut io, &mut r, &mut t, true);
        assert_eq!(r.phase, Phase::ReadBack);
        advance(&mut io, &mut r, &mut t);
        for p in read_packets(&steady_blob([255, 0, 0]), true) {
            r.feed(&p);
        }
        // Read-back matched — a lost ACK is not treated as a failure.
        assert!(r.tick(&mut io, t).unwrap().is_ok());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn dead_ack_channel_sends_rest_fast_and_readback_decides() {
        // Regression (2026-12-24): every LED data ACK timed out; at
        // 3 sends × 800 ms per packet the write plus rollback took
        // minutes and config reads queued behind it appeared to hang.
        // After 3 consecutive unacked packets the rest are sent once,
        // spaced, and read-back verifies the result.
        let dir = tmp_dir("deadack");
        let now = Instant::now();
        let mut r = DeviceOpRunner::new(
            DeviceConfigOp::SetLedSteady {
                rgb: [255, 0, 0],
                brightness: Some(100),
            },
            now,
        )
        .with_backup_dir(dir.clone());
        r.set_device_model("Vader 4 Pro");
        let mut io = MockIo::default();
        let mut t = now;
        advance(&mut io, &mut r, &mut t);
        for p in read_packets(&steady_blob([0, 0, 255]), true) {
            r.feed(&p);
        }
        r.tick(&mut io, t);
        let cfg_blob = v4p_config_blob();
        read_aux_config(&mut io, &mut r, &mut t, &cfg_blob);
        drive_write_for(&mut io, &mut r, &mut t, false);
        t += LED_PRELUDE_PAUSE + Duration::from_millis(1);
        advance(&mut io, &mut r, &mut t); // LED header
        r.feed(&ack_packet(255));
        t += Duration::from_millis(1);
        r.tick(&mut io, t); // first LED data packet
        let led_write_start = t;
        // No data ACK ever arrives: drive every deadline until the
        // write finishes and read-back begins.
        let mut guard = 0;
        while r.phase == Phase::WriteNew {
            guard += 1;
            assert!(guard < 300, "запись без ACK не завершилась");
            t = r.deadline + Duration::from_millis(1);
            assert!(r.tick(&mut io, t).is_none());
        }
        assert_eq!(r.phase, Phase::ReadBack);
        assert!(
            t.duration_since(led_write_start) < Duration::from_secs(12),
            "запись без ACK заняла {:?}",
            t.duration_since(led_write_start)
        );
        // First 3 data packets are sent 3 times each, the remaining
        // 47 once each (LED data packets carry inner byte 51).
        let led_data_sends = io
            .written
            .iter()
            .filter(|p| p.len() == 14 && p[1] == 51)
            .count();
        assert_eq!(led_data_sends, 3 * 3 + 47);
        advance(&mut io, &mut r, &mut t);
        for p in read_packets(&steady_blob([255, 0, 0]), true) {
            r.feed(&p);
        }
        assert!(r.tick(&mut io, t).unwrap().is_ok());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn readback_timeout_rolls_back_to_backup() {
        // Audit 2026-12-10: an incomplete read-back used to end in an
        // error without rollback — the device kept the new blob.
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
        r.set_device_model("Vader 4 Pro");
        let mut io = MockIo::default();
        let mut t = now;
        advance(&mut io, &mut r, &mut t);
        let backup_blob = steady_blob([0, 0, 255]);
        for p in read_packets(&backup_blob, true) {
            r.feed(&p);
        }
        r.tick(&mut io, t);
        let cfg_blob = v4p_config_blob();
        read_aux_config(&mut io, &mut r, &mut t, &cfg_blob);
        drive_v4p_led_write(&mut io, &mut r, &mut t);
        assert_eq!(r.phase, Phase::ReadBack);
        // Read-back never arrives: MAX_READ_ATTEMPTS attempts with timeouts.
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
        // Rollback by writing the backup through the same V4P sequence.
        drive_v4p_led_write(&mut io, &mut r, &mut t);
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
        // Audit 2026-12-10: a crash mid-write used to lose the backup.
        // The journal is written before the first write; the next session rolls back.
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
            r.set_device_model("Vader 4 Pro");
            let mut io = MockIo::default();
            let mut t = now;
            advance(&mut io, &mut r, &mut t);
            for p in read_packets(&backup_blob, true) {
                r.feed(&p);
            }
            assert!(r.tick(&mut io, t).is_none());
            // V4P still has to read the aux main config, but the journal is
            // already on disk before any write to the device.
            assert_eq!(r.phase, Phase::ReadAuxConfig { rollback: false });
            let journal = std::fs::read_to_string(dir.join(JOURNAL_FILE_NAME)).unwrap();
            assert!(journal.contains("kind=led"), "{journal}");
            assert!(journal.contains("backup_path="), "{journal}");
            assert!(journal.contains("model=Vader 4 Pro"), "{journal}");
            // The "crash" — we simply drop the runner here.
        }
        let op = recovery_op_from_journal(&dir).expect("операция отката из журнала");
        let DeviceConfigOp::RollbackLed { backup } = op else {
            panic!("ожидался RollbackLed, получено {op:?}");
        };
        assert!(config_blobs_match(&backup, &backup_blob));
        // Recovery performs the rollback and clears the journal once confirmed.
        let mut r = DeviceOpRunner::new(DeviceConfigOp::RollbackLed { backup }, Instant::now())
            .with_backup_dir(dir.clone());
        r.set_device_model("Vader 4 Pro");
        let mut io = MockIo::default();
        let mut t = Instant::now();
        // V4P recovery first reads the current main config.
        advance(&mut io, &mut r, &mut t);
        assert_eq!(io.written[0][1], 235);
        let cfg_blob = v4p_config_blob();
        for p in read_packets(&cfg_blob, false) {
            r.feed(&p);
        }
        assert!(r.tick(&mut io, t).is_none());
        // Recovery is a verified write of the backup (same path as the
        // original rollback test): read-back matches → summary, journal cleared.
        assert_eq!(r.phase, Phase::WriteNew);
        drive_v4p_led_write(&mut io, &mut r, &mut t);
        assert_eq!(r.phase, Phase::ReadBack);
        advance(&mut io, &mut r, &mut t);
        for p in read_packets(&backup_blob, true) {
            r.feed(&p);
        }
        let res = r.tick(&mut io, t).unwrap().unwrap();
        assert!(res.contains("LED-конфиг"), "{res}");
        assert!(!dir.join(JOURNAL_FILE_NAME).exists(), "журнал очищен");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn v4p_config_read_and_write_840_bytes() {
        // V4P config v1.3: 84 packets = 840 bytes, not the legacy 52/520.
        let dir = tmp_dir("v4pcfg");
        let now = Instant::now();
        let mut raw = v4p_config_blob();
        let base_cfg = parse_config(&raw).unwrap();
        assert_eq!(base_cfg.package_length, 83);
        let backup_blob = serialize_config(&base_cfg);
        raw[226] = 0x5A;
        let mut new_cfg = parse_config(&raw).unwrap();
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
        let res = r.tick(&mut io, t).unwrap().unwrap();
        assert!(res.contains("Основной конфиг"), "{res}");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Audit 2026-12-13 (P3-2): the journal carries the device model; a
    /// foreign-model journal is archived with a warn instead of an endless "rollback not confirmed".
    #[test]
    fn sleep_journal_recovers_interrupted_write() {
        let dir = tmp_dir("sleep-journal");
        let backup = dir.join("sleep-1000.bin");
        std::fs::write(&backup, [180u8]).unwrap();
        std::fs::write(
            dir.join(JOURNAL_FILE_NAME),
            format!(
                "kind=sleep\nbackup_path={}\nbackup_len=1\ndevice=flydigi-v1\nmodel=Vader 4 Pro\n",
                backup.display()
            ),
        )
        .unwrap();
        let op = recovery_op_from_journal(&dir).expect("операция отката сна из журнала");
        match op {
            DeviceConfigOp::RollbackSleep { backup } => assert_eq!(backup, 180),
            other => panic!("ожидался RollbackSleep, получено {other:?}"),
        }
        // A sleep backup of a wrong length must be rejected as corrupt.
        std::fs::write(&backup, [1u8, 2]).unwrap();
        assert!(recovery_op_from_journal(&dir).is_none());
        assert!(!dir.join(JOURNAL_FILE_NAME).exists());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn prune_backups_counts_and_protects_sleep_files() {
        let dir = tmp_dir("sleep-prune");
        for i in 0..12u64 {
            std::fs::write(dir.join(format!("sleep-{}.bin", 1000 + i)), [15u8]).unwrap();
        }
        let protected = dir.join("sleep-1000.bin");
        std::fs::write(
            dir.join(JOURNAL_FILE_NAME),
            format!(
                "kind=sleep\nbackup_path={}\nbackup_len=1\n",
                protected.display()
            ),
        )
        .unwrap();
        prune_backups(&dir, 10);
        assert!(protected.exists(), "бэкап из журнала защищён");
        assert!(dir.join("sleep-1011.bin").exists());
        // 12 - 2 excess = 10 kept, plus the protected old one beyond the cap.
        let bins = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("sleep-"))
            .count();
        assert_eq!(bins, 11);
        assert!(!dir.join("sleep-1001.bin").exists());
        std::fs::remove_dir_all(&dir).ok();
    }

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
        // Same model — rollback is available.
        assert!(recovery_op_from_journal(&dir).is_some());
        // Different model — archive; the journal no longer triggers a rollback.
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
        // Raw main-config write through the daemon (stage 2): the same
        // safety cycle as for LED, but the blob and summary are the device side.
        let dir = tmp_dir("devcycle");
        let now = Instant::now();
        let mut raw = vec![0u8; CONFIG_BLOB_LEN];
        raw[0] = 1; // version 1.x is accepted by parse_config (0.0 is not)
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
