//! Intent journal and backup retention for device config operations.
//!
//! The journal records a write intent (with the pre-write backup path)
//! before the first packet goes to the device, so a crash mid-write can be
//! rolled back from the next session. Pure filesystem logic, no hardware.

use crate::ipc::DeviceConfigOp;
use std::path::PathBuf;

pub const JOURNAL_FILE_NAME: &str = "pending-device-write.txt";

/// Durable file write: temp file in the same directory → fsync → rename →
/// fsync of the directory. A crash mid-write leaves the previous contents
/// (or no file), never a truncated backup/journal. Used for pre-write
/// backups and intent journals, where a torn file would defeat rollback.
pub fn write_file_durable(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    let dir = path.parent().unwrap_or_else(|| std::path::Path::new("."));
    std::fs::create_dir_all(dir)?;
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "backup.bin".to_string());
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = dir.join(format!(".{file_name}.tmp-{}-{unique}", std::process::id()));
    let result = (|| -> std::io::Result<()> {
        let mut f = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)?;
        if let Ok(d) = std::fs::File::open(dir) {
            let _ = d.sync_all();
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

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
            // Stamp is the leading numeric run; a trailing "-<pid>" suffix
            // (uniqueness) is ignored.
            let stamp = rest
                .strip_suffix(".bin")?
                .split('-')
                .next()?
                .parse::<u64>()
                .ok()?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_file_durable_creates_parents_and_overwrites_atomically() {
        let dir = std::env::temp_dir().join(format!(
            "flystation-durable-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let path = dir.join("nested").join("backup.bin");
        write_file_durable(&path, b"first").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"first");
        write_file_durable(&path, b"second-longer").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"second-longer");
        // No temp files left behind.
        let leftovers: Vec<_> = std::fs::read_dir(dir.join("nested"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(leftovers, vec!["backup.bin".to_string()]);
        std::fs::remove_dir_all(&dir).ok();
    }
}
