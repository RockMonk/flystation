//! Idle auto-sleep timeout operation for Vader 4 Pro (DInput command 242).
//!
//! Safety model mirrors the blob runner:
//! * read (ReadSleep): command `242/3`, parse `raw[5]` from the status reply;
//! * write (SetSleep): read-back the old value (backup file + intent journal)
//!   → write `242/2` (no checksum byte, no device ACK) → wait → read status
//!   back → on mismatch write the old value and verify the rollback;
//! * recovery (RollbackSleep from journal): write the backup value and verify.
//!
//! The device answers status reads only once per ~1 s, so retries are spaced
//! by [`SLEEP_RETRY_DELAY`]; the raw reply/backup parsing lives in
//! `flydigi_proto::sleep`.

use crate::device_op::{default_backup_dir, write_file_durable, ConfigIo, JOURNAL_FILE_NAME};
use crate::ipc::DeviceConfigOp;
use flydigi_proto::sleep::{
    parse_sleep_timeout_reply, read_sleep_timeout_request, set_sleep_timeout_request,
};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// How long to wait for a status reply before retrying the read request.
pub const SLEEP_READ_TIMEOUT: Duration = Duration::from_millis(1200);
/// Pause between read attempts (the pad rate-limits command 242/3; live
/// Vader 4 Pro fw 6.9.3.3 answered reliably with ~1 s spacing).
pub const SLEEP_RETRY_DELAY: Duration = Duration::from_millis(1000);
/// Pause after writing the timeout before reading it back (the write has no
/// ACK; the pad also rate-limits status reads to ~1 s, so waiting 1.1 s lets
/// the first read-back request be answered immediately).
pub const SLEEP_WRITE_SETTLE: Duration = Duration::from_millis(1100);
/// Drain window before the first command.
pub const SLEEP_DRAIN: Duration = Duration::from_millis(60);
/// Maximum status-read attempts per phase.
pub const SLEEP_MAX_READ_ATTEMPTS: u8 = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SleepOutcome {
    /// ReadSleep finished: current timeout in minutes.
    Read(u8),
    /// SetSleep finished and was confirmed by read-back.
    Written { minutes: u8, backup_path: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    ReadInfo,
    ReadBackup,
    WriteNew,
    ReadBack,
    RollbackWrite,
    RollbackRead,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Drain,
    Read,
    RetryRead,
    WriteWait,
}

pub struct SleepOpRunner {
    #[allow(dead_code)]
    op: DeviceConfigOp,
    phase: Phase,
    stage: Stage,
    deadline: Instant,
    attempts: u8,
    reply: Option<u8>,
    backup: Option<u8>,
    target: u8,
    backup_dir: PathBuf,
    backup_path_str: Option<String>,
    journal_written: bool,
    device_model: Option<String>,
    result: Option<Result<SleepOutcome, String>>,
}

impl SleepOpRunner {
    pub fn new(op: DeviceConfigOp, now: Instant) -> Self {
        let (phase, backup, target, journal_written) = match &op {
            DeviceConfigOp::ReadSleep => (Phase::ReadInfo, None, 0, false),
            DeviceConfigOp::SetSleep { minutes } => (Phase::ReadBackup, None, *minutes, false),
            DeviceConfigOp::RollbackSleep { backup } => {
                (Phase::RollbackWrite, Some(*backup), 0, true)
            }
            _ => (Phase::ReadInfo, None, 0, false),
        };
        Self {
            op,
            phase,
            stage: Stage::Drain,
            deadline: now + SLEEP_DRAIN,
            attempts: 0,
            reply: None,
            backup,
            target,
            backup_dir: default_backup_dir(),
            backup_path_str: None,
            journal_written,
            device_model: None,
            result: None,
        }
    }

    pub fn set_device_model(&mut self, model: &str) {
        self.device_model = Some(model.to_string());
    }

    #[cfg(test)]
    pub fn with_backup_dir(mut self, dir: PathBuf) -> Self {
        self.backup_dir = dir;
        self
    }

    #[cfg(test)]
    pub fn backup_value(&self) -> Option<u8> {
        self.backup
    }

    /// Feed an incoming report; only a matching non-input 242/3 reply while
    /// a status read is awaited is recorded.
    pub fn feed(&mut self, report: &[u8]) {
        if self.stage == Stage::Read {
            if let Some(v) = parse_sleep_timeout_reply(report) {
                self.reply = Some(v);
            }
        }
    }

    pub fn tick(
        &mut self,
        io: &mut impl ConfigIo,
        now: Instant,
    ) -> Option<Result<SleepOutcome, String>> {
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
    ) -> Option<Result<SleepOutcome, String>> {
        if self.result.is_some() {
            return self.result.take();
        }
        match self.stage {
            Stage::Drain => {
                if now < self.deadline {
                    return None;
                }
                match self.phase {
                    Phase::WriteNew | Phase::RollbackWrite => self.begin_write(io, now),
                    _ => self.begin_read(io, now),
                }
            }
            Stage::RetryRead => {
                if now >= self.deadline {
                    self.begin_read(io, now);
                }
            }
            Stage::WriteWait => {
                if now >= self.deadline {
                    match self.phase {
                        Phase::WriteNew => {
                            self.phase = Phase::ReadBack;
                            self.attempts = 0;
                            self.stage = Stage::RetryRead;
                            self.deadline = now + SLEEP_DRAIN;
                        }
                        Phase::RollbackWrite => {
                            self.phase = Phase::RollbackRead;
                            self.attempts = 0;
                            self.stage = Stage::RetryRead;
                            self.deadline = now + SLEEP_DRAIN;
                        }
                        _ => self.fail("внутренняя ошибка: запись в неожиданной фазе".into()),
                    }
                }
            }
            Stage::Read => {
                if let Some(v) = self.reply.take() {
                    self.on_reply(io, now, v);
                } else if now >= self.deadline {
                    if self.attempts >= SLEEP_MAX_READ_ATTEMPTS {
                        self.on_read_exhausted(now);
                    } else {
                        self.stage = Stage::RetryRead;
                        self.deadline = now + SLEEP_RETRY_DELAY;
                    }
                }
            }
        }
        self.result.take()
    }

    fn begin_read(&mut self, io: &mut impl ConfigIo, now: Instant) {
        self.reply = None;
        self.attempts = self.attempts.saturating_add(1);
        if let Err(e) = io.write(&read_sleep_timeout_request()) {
            tracing::warn!(error = %e, "не удалось отправить запрос статуса таймера сна");
            if self.attempts >= SLEEP_MAX_READ_ATTEMPTS {
                self.on_read_exhausted(now);
            } else {
                self.stage = Stage::RetryRead;
                self.deadline = now + SLEEP_RETRY_DELAY;
            }
            return;
        }
        self.stage = Stage::Read;
        self.deadline = now + SLEEP_READ_TIMEOUT;
    }

    fn on_read_exhausted(&mut self, now: Instant) {
        match self.phase {
            Phase::ReadInfo => {
                self.fail("устройство не ответило на запрос таймера сна".into())
            }
            Phase::ReadBackup => self.fail(
                "не удалось прочитать текущий таймер сна для бэкапа; запись отменена".into(),
            ),
            Phase::ReadBack => {
                tracing::warn!("read-back таймера сна не получен, откат к бэкапу");
                self.start_rollback(now);
            }
            Phase::RollbackRead => self.fail(
                "read-back таймера сна не подтверждён: устройство не ответило после отката (журнал сохранён)".into(),
            ),
            _ => self.fail("внутренняя ошибка: фаза чтения таймера сна".into()),
        }
    }

    fn begin_write(&mut self, io: &mut impl ConfigIo, now: Instant) {
        let value = match self.phase {
            Phase::WriteNew => self.target,
            Phase::RollbackWrite => self.backup.unwrap_or(0),
            _ => {
                self.fail("внутренняя ошибка: запись в неожиданной фазе".into());
                return;
            }
        };
        if let Err(e) = io.write(&set_sleep_timeout_request(value)) {
            tracing::warn!(
                error = %e,
                value,
                "не удалось отправить команду таймера сна, проверяю read-back"
            );
        }
        self.stage = Stage::WriteWait;
        self.deadline = now + SLEEP_WRITE_SETTLE;
    }

    fn on_reply(&mut self, io: &mut impl ConfigIo, now: Instant, value: u8) {
        match self.phase {
            Phase::ReadInfo => {
                self.result = Some(Ok(SleepOutcome::Read(value)));
            }
            Phase::ReadBackup => {
                self.backup = Some(value);
                if let Err(e) = self.save_backup_and_journal() {
                    self.fail(format!("{e}; запись отменена"));
                    return;
                }
                self.phase = Phase::WriteNew;
                self.stage = Stage::Drain;
                self.deadline = now + SLEEP_DRAIN;
                // The next tick sends the write; io is unused here but kept
                // in the signature for symmetry with the other transitions.
                let _ = io;
            }
            Phase::ReadBack => {
                if value == self.target {
                    let backup_path = self.backup_path_str.clone().unwrap_or_default();
                    self.result = Some(Ok(SleepOutcome::Written {
                        minutes: value,
                        backup_path,
                    }));
                } else {
                    tracing::warn!(
                        written = self.target,
                        readback = value,
                        "read-back таймера сна не совпал, откат к бэкапу"
                    );
                    self.start_rollback(now);
                }
            }
            Phase::RollbackRead => {
                if Some(value) == self.backup {
                    self.result = Some(Err(
                        "read-back не совпал с записанным таймером сна; выполнен проверенный откат к бэкапу".into(),
                    ));
                } else {
                    self.result = Some(Err(format!(
                        "read-back не совпал с записанным таймером сна; откат не подтверждён: read-back {value} вместо {:?} (журнал сохранён)",
                        self.backup
                    )));
                }
            }
            _ => self.fail("внутренняя ошибка: неожиданный ответ в фазе записи".into()),
        }
    }

    fn start_rollback(&mut self, now: Instant) {
        if self.backup.is_none() {
            self.fail("откат невозможен: бэкап таймера сна отсутствует".into());
            return;
        }
        self.phase = Phase::RollbackWrite;
        self.attempts = 0;
        self.reply = None;
        self.stage = Stage::Drain;
        self.deadline = now + SLEEP_DRAIN;
    }

    fn fail(&mut self, msg: String) {
        self.result = Some(Err(msg));
    }

    fn backup_path(&self) -> PathBuf {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        self.backup_dir
            .join(format!("sleep-{stamp}-{}.bin", std::process::id()))
    }

    fn journal_path(&self) -> PathBuf {
        self.backup_dir.join(JOURNAL_FILE_NAME)
    }

    fn save_backup_and_journal(&mut self) -> Result<(), String> {
        let value = self
            .backup
            .ok_or_else(|| "внутренняя ошибка: нет бэкапа таймера сна".to_string())?;
        let path = self.backup_path();
        write_file_durable(&path, &[value])
            .map_err(|e| format!("не удалось сохранить бэкап {}: {e}", path.display()))?;
        tracing::info!(
            path = %path.display(),
            minutes = value,
            "бэкап таймера сна перед записью"
        );
        let mut text = format!(
            "kind=sleep\nbackup_path={}\nbackup_len=1\ndevice=flydigi-v1\n",
            path.display()
        );
        if let Some(model) = &self.device_model {
            text.push_str(&format!("model={model}\n"));
        }
        write_file_durable(&self.journal_path(), text.as_bytes()).map_err(|e| {
            format!(
                "не удалось записать журнал операции {}: {e}",
                self.journal_path().display()
            )
        })?;
        self.journal_written = true;
        self.backup_path_str = Some(path.display().to_string());
        Ok(())
    }

    fn clear_journal(&mut self) {
        if self.journal_written {
            let _ = std::fs::remove_file(self.journal_path());
            self.journal_written = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MockIo {
        writes: Vec<Vec<u8>>,
        fail_writes: bool,
    }

    impl MockIo {
        fn new() -> Self {
            Self {
                writes: Vec::new(),
                fail_writes: false,
            }
        }
    }

    impl ConfigIo for MockIo {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            if self.fail_writes {
                return Err(std::io::Error::other("mock io"));
            }
            self.writes.push(data.to_vec());
            Ok(data.len())
        }
    }

    fn tmp_dir(tag: &str) -> PathBuf {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "flystation-sleep-test-{tag}-{}-{nonce}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn status_reply(minutes: u8) -> [u8; 32] {
        let mut r = [0u8; 32];
        r[0] = 0x04;
        r[1] = 0xff;
        r[2] = 0xf0;
        r[3] = 242;
        r[4] = 3;
        r[5] = minutes;
        r[18] = 0x42;
        r
    }

    fn is_read_cmd(w: &[u8]) -> bool {
        w.len() == 15 && w[0] == 5 && w[1] == 242 && w[2] == 3
    }

    fn written_value(w: &[u8]) -> Option<u8> {
        if w.len() == 15 && w[0] == 5 && w[1] == 242 && w[2] == 2 {
            Some(w[3])
        } else {
            None
        }
    }

    #[test]
    fn read_sleep_retries_spaced_then_returns_value() {
        let mut r = SleepOpRunner::new(DeviceConfigOp::ReadSleep, Instant::now());
        let mut io = MockIo::new();
        let t0 = Instant::now();
        assert!(r.tick(&mut io, t0).is_none());
        let t1 = t0 + SLEEP_DRAIN + Duration::from_millis(1);
        assert!(r.tick(&mut io, t1).is_none());
        assert!(is_read_cmd(&io.writes[0]));
        // No reply within timeout → retry after the rate-limit gap.
        let t2 = t1 + SLEEP_READ_TIMEOUT + Duration::from_millis(1);
        assert!(r.tick(&mut io, t2).is_none());
        let t3 = t2 + SLEEP_RETRY_DELAY + Duration::from_millis(1);
        assert!(r.tick(&mut io, t3).is_none());
        assert_eq!(io.writes.len(), 2);
        r.feed(&status_reply(15));
        assert_eq!(
            r.tick(&mut io, t3 + Duration::from_millis(1)),
            Some(Ok(SleepOutcome::Read(15)))
        );
    }

    #[test]
    fn set_sleep_writes_backup_journal_then_value_then_confirms() {
        let dir = tmp_dir("ok");
        let mut r = SleepOpRunner::new(DeviceConfigOp::SetSleep { minutes: 15 }, Instant::now())
            .with_backup_dir(dir.clone());
        r.set_device_model("Vader 4 Pro");
        let mut io = MockIo::new();
        let t0 = Instant::now();
        assert!(r.tick(&mut io, t0).is_none());
        let mut t = t0 + SLEEP_DRAIN + Duration::from_millis(1);
        assert!(r.tick(&mut io, t).is_none());
        r.feed(&status_reply(180));
        assert!(r.tick(&mut io, t).is_none());
        assert_eq!(r.backup_value(), Some(180));
        // Journal exists before the write and points at a 1-byte backup.
        let journal = std::fs::read_to_string(dir.join(JOURNAL_FILE_NAME)).unwrap();
        assert!(journal.contains("kind=sleep"));
        assert!(journal.contains("model=Vader 4 Pro"));
        let backup_path = journal
            .lines()
            .find_map(|l| l.strip_prefix("backup_path="))
            .unwrap();
        assert_eq!(std::fs::read(backup_path).unwrap(), vec![180]);
        // Drain → write 15.
        t += SLEEP_DRAIN + Duration::from_millis(1);
        assert!(r.tick(&mut io, t).is_none());
        assert_eq!(written_value(io.writes.last().unwrap()), Some(15));
        // Wait after write → read-back request.
        t += SLEEP_WRITE_SETTLE + Duration::from_millis(1);
        assert!(r.tick(&mut io, t).is_none());
        t += SLEEP_DRAIN + Duration::from_millis(1);
        assert!(r.tick(&mut io, t).is_none());
        assert!(is_read_cmd(io.writes.last().unwrap()));
        r.feed(&status_reply(15));
        let res = r.tick(&mut io, t).unwrap().unwrap();
        assert_eq!(
            res,
            SleepOutcome::Written {
                minutes: 15,
                backup_path: backup_path.to_string(),
            }
        );
        assert!(!dir.join(JOURNAL_FILE_NAME).exists());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn set_sleep_mismatch_rolls_back_and_verifies() {
        let dir = tmp_dir("rollback");
        let mut r = SleepOpRunner::new(DeviceConfigOp::SetSleep { minutes: 60 }, Instant::now())
            .with_backup_dir(dir.clone());
        let mut io = MockIo::new();
        let t0 = Instant::now();
        assert!(r.tick(&mut io, t0).is_none());
        let mut t = t0 + SLEEP_DRAIN + Duration::from_millis(1);
        assert!(r.tick(&mut io, t).is_none());
        r.feed(&status_reply(5));
        assert!(r.tick(&mut io, t).is_none());
        // Write 60.
        t += SLEEP_DRAIN + Duration::from_millis(1);
        assert!(r.tick(&mut io, t).is_none());
        assert_eq!(written_value(io.writes.last().unwrap()), Some(60));
        // Read-back returns 5 (write did not stick) → rollback write 5.
        t += SLEEP_WRITE_SETTLE + Duration::from_millis(1);
        assert!(r.tick(&mut io, t).is_none());
        t += SLEEP_DRAIN + Duration::from_millis(1);
        assert!(r.tick(&mut io, t).is_none());
        assert!(is_read_cmd(io.writes.last().unwrap()));
        r.feed(&status_reply(5));
        assert!(r.tick(&mut io, t).is_none());
        t += SLEEP_DRAIN + Duration::from_millis(1);
        assert!(r.tick(&mut io, t).is_none());
        assert_eq!(written_value(io.writes.last().unwrap()), Some(5));
        t += SLEEP_WRITE_SETTLE + Duration::from_millis(1);
        assert!(r.tick(&mut io, t).is_none());
        t += SLEEP_DRAIN + Duration::from_millis(1);
        assert!(r.tick(&mut io, t).is_none());
        r.feed(&status_reply(5));
        let err = r.tick(&mut io, t).unwrap().unwrap_err();
        assert!(err.contains("проверенный откат"), "{err}");
        // Verified rollback clears the journal.
        assert!(!dir.join(JOURNAL_FILE_NAME).exists());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn recovery_rollback_verifies_and_clears_journal() {
        let dir = tmp_dir("recovery");
        std::fs::write(dir.join(JOURNAL_FILE_NAME), "kind=sleep\n").unwrap();
        let mut r = SleepOpRunner::new(
            DeviceConfigOp::RollbackSleep { backup: 180 },
            Instant::now(),
        )
        .with_backup_dir(dir.clone());
        let mut io = MockIo::new();
        let t0 = Instant::now();
        assert!(r.tick(&mut io, t0).is_none());
        let mut t = t0 + SLEEP_DRAIN + Duration::from_millis(1);
        assert!(r.tick(&mut io, t).is_none());
        assert_eq!(written_value(io.writes.last().unwrap()), Some(180));
        t += SLEEP_WRITE_SETTLE + Duration::from_millis(1);
        assert!(r.tick(&mut io, t).is_none());
        t += SLEEP_DRAIN + Duration::from_millis(1);
        assert!(r.tick(&mut io, t).is_none());
        r.feed(&status_reply(180));
        let err = r.tick(&mut io, t).unwrap().unwrap_err();
        assert!(err.contains("проверенный откат"), "{err}");
        assert!(!dir.join(JOURNAL_FILE_NAME).exists());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn write_failure_before_journal_aborts_without_writing() {
        let dir = tmp_dir("noread");
        let mut r = SleepOpRunner::new(DeviceConfigOp::SetSleep { minutes: 15 }, Instant::now())
            .with_backup_dir(dir.clone());
        let mut io = MockIo::new();
        let t0 = Instant::now();
        assert!(r.tick(&mut io, t0).is_none());
        let mut t = t0 + SLEEP_DRAIN + Duration::from_millis(1);
        // Exhaust all read attempts in the backup phase.
        let err = loop {
            if let Some(res) = r.tick(&mut io, t) {
                break res.unwrap_err();
            }
            t += Duration::from_millis(100);
            assert!(t < t0 + Duration::from_secs(60), "runner did not finish");
        };
        assert!(err.contains("запись отменена"), "{err}");
        assert!(!io.writes.iter().any(|w| written_value(w).is_some()));
        assert!(!dir.join(JOURNAL_FILE_NAME).exists());
        std::fs::remove_dir_all(&dir).ok();
    }
}
