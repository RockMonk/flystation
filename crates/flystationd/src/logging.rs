//! Logging initialization: stderr + file rotation + per-module EnvFilter.
//!
//! Controlled via `RUST_LOG` (e.g. `flydigi_proto=trace,input_engine=debug`).

use std::path::PathBuf;
use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::{fmt, layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

/// How many daily log files to keep (audit 2026-12-13, P2-4):
/// rotation previously had no retention and logs grew without bound.
const LOG_FILES_KEEP: usize = 14;

/// Returns a guard that must be kept alive until the program exits.
pub fn init() -> anyhow::Result<WorkerGuard> {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));

    let dir = log_dir();
    std::fs::create_dir_all(&dir)?;
    prune_old_logs(&dir, LOG_FILES_KEEP);
    let file_appender = tracing_appender::rolling::daily(&dir, "flystation.log");
    let (file_writer, guard) = tracing_appender::non_blocking(file_appender);

    tracing_subscriber::registry()
        .with(filter)
        .with(fmt::layer().with_writer(std::io::stderr).with_target(true))
        .with(
            fmt::layer()
                .with_writer(file_writer)
                .with_ansi(false)
                .with_target(true)
                .with_line_number(true),
        )
        .init();

    Ok(guard)
}

fn log_dir() -> PathBuf {
    dirs::state_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("flystation")
        .join("logs")
}

/// Delete old daily logs, keeping the `keep` newest. The name suffix is
/// an ISO date (flystation.log.2026-12-13); lexicographic order
/// matches chronological order. Foreign files are left untouched.
fn prune_old_logs(dir: &std::path::Path, keep: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.starts_with("flystation.log."))
                .unwrap_or(false)
        })
        .collect();
    files.sort();
    let excess = files.len().saturating_sub(keep);
    for path in files.into_iter().take(excess) {
        let _ = std::fs::remove_file(&path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prune_keeps_newest_logs_and_foreign_files() {
        let dir = std::env::temp_dir().join(format!(
            "flystation-log-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        for day in 1..=20 {
            std::fs::write(dir.join(format!("flystation.log.2026-11-{day:02}")), b"x").unwrap();
        }
        std::fs::write(dir.join("other.txt"), b"x").unwrap();
        prune_old_logs(&dir, 14);
        let left: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(left.len(), 15); // 14 logs + one foreign file
        assert!(left.contains(&"other.txt".to_string()));
        assert!(left.contains(&"flystation.log.2026-11-20".to_string()));
        assert!(!left.contains(&"flystation.log.2026-11-06".to_string()));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
