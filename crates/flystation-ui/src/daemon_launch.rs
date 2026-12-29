//! Launching the daemon from the UI: a button in the sidebar and auto-launch
//! on the first application start. The daemon is the sole owner of HID and profiles;
//! a second instance exits on its own via SingleInstance, so
//! relaunching is safe. The binary is looked up next to the current
//! executable (target/release, symlinks in ~/.local/bin resolve
//! to it) and in PATH.
//!
//! Unix: detached via a new process group. Windows (port W1): detached via
//! DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW.

use flystation_ipc::Request;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// Daemon binary file name on the current OS.
#[cfg(unix)]
const DAEMON_BIN: &str = "flystationd";
#[cfg(windows)]
const DAEMON_BIN: &str = "flystationd.exe";

/// Daemon binary candidates: first the sibling of the current exe,
/// then PATH directories. Pure function — testable without env.
fn candidates_from(exe: Option<&Path>, path_var: Option<&OsStr>) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(dir) = exe.and_then(Path::parent) {
        candidates.push(dir.join(DAEMON_BIN));
    }
    if let Some(path_var) = path_var {
        for dir in std::env::split_paths(path_var) {
            candidates.push(dir.join(DAEMON_BIN));
        }
    }
    candidates
}

fn daemon_candidates() -> Vec<PathBuf> {
    let exe = std::env::current_exe().ok();
    let path_var = std::env::var_os("PATH");
    candidates_from(exe.as_deref(), path_var.as_deref())
}

/// The first existing executable file among the candidates.
#[cfg(unix)]
fn pick_binary(candidates: &[PathBuf]) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    candidates
        .iter()
        .find(|path| {
            std::fs::metadata(path)
                .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
                .unwrap_or(false)
        })
        .cloned()
}

/// Windows has no exec bit: a regular file with the .exe name is enough.
#[cfg(windows)]
fn pick_binary(candidates: &[PathBuf]) -> Option<PathBuf> {
    candidates
        .iter()
        .find(|path| {
            std::fs::metadata(path)
                .map(|m| m.is_file())
                .unwrap_or(false)
        })
        .cloned()
}

/// Detached launch: stdio goes to null (the daemon writes its log to a file itself).
/// Unix: its own process group — Ctrl+C in the UI terminal does not kill the daemon.
/// Windows: DETACHED_PROCESS (no console) + CREATE_NEW_PROCESS_GROUP (Ctrl+C
/// isolation) + CREATE_NO_WINDOW; the daemon survives closing the UI.
#[cfg(unix)]
fn spawn_detached(bin: &Path) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    Command::new(bin)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map(|_| ())
        .map_err(|e| {
            crate::tr_format!(
                "не удалось запустить {}: {e}",
                "could not start {}: {e}",
                bin.display()
            )
        })
}

#[cfg(windows)]
fn spawn_detached(bin: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    Command::new(bin)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
        .map_err(|e| {
            crate::tr_format!(
                "не удалось запустить {}: {e}",
                "could not start {}: {e}",
                bin.display()
            )
        })
}

async fn status_ok() -> bool {
    tokio::task::spawn_blocking(|| {
        flystation_ipc::request(&Request::Status, Duration::from_millis(300))
    })
    .await
    .map(|r| r.map(|resp| resp.ok).unwrap_or(false))
    .unwrap_or(false)
}

/// Launch the daemon if it is not responding. Ok(true) — the process was started
/// by us and answered over IPC; Ok(false) — the daemon was already running; Err —
/// the binary was not found, the launch failed, or IPC did not come up within 6 s.
pub async fn ensure_daemon() -> Result<bool, String> {
    if status_ok().await {
        return Ok(false);
    }
    let bin = pick_binary(&daemon_candidates()).ok_or_else(|| {
        crate::i18n::tr(
            "бинарник flystationd не найден ни рядом с UI, ни в PATH",
            "flystationd binary was not found next to the UI or in PATH",
        )
        .to_string()
    })?;
    spawn_detached(&bin)?;
    for _ in 0..24 {
        tokio::time::sleep(Duration::from_millis(250)).await;
        if status_ok().await {
            return Ok(true);
        }
    }
    Err(crate::tr_format!(
        "{} запущен, но IPC не ответил за 6 с (см. лог сервиса)",
        "{} started, but IPC did not respond within 6 s (see the service log)",
        bin.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidates_prefer_exe_sibling_then_path() {
        let exe = Path::new("/opt/flystation").join("flystation-ui");
        // OS-native PATH separator (':' on Unix, ';' on Windows).
        let path =
            std::env::join_paths([Path::new("/usr/bin"), Path::new("/home/u/.local/bin")]).unwrap();
        let candidates = candidates_from(Some(&exe), Some(&path));
        assert_eq!(candidates[0], Path::new("/opt/flystation").join(DAEMON_BIN));
        assert!(candidates.contains(&Path::new("/usr/bin").join(DAEMON_BIN)));
        assert!(candidates.contains(&Path::new("/home/u/.local/bin").join(DAEMON_BIN)));
        assert!(candidates_from(None, None).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn pick_binary_requires_file_and_exec_bit() {
        use std::os::unix::fs::PermissionsExt;
        let dir =
            std::env::temp_dir().join(format!("flystation-launch-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exec = dir.join("flystationd");
        let plain = dir.join("plain");
        std::fs::write(&exec, b"#!/bin/sh\n").unwrap();
        std::fs::write(&plain, b"x").unwrap();
        std::fs::set_permissions(&exec, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::set_permissions(&plain, std::fs::Permissions::from_mode(0o644)).unwrap();
        let missing = dir.join("missing");
        assert_eq!(
            pick_binary(&[missing.clone(), plain.clone(), exec.clone()]),
            Some(exec.clone())
        );
        assert_eq!(pick_binary(&[missing, plain]), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn pick_binary_requires_an_existing_file() {
        let dir =
            std::env::temp_dir().join(format!("flystation-launch-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("flystationd.exe");
        std::fs::write(&exe, b"MZ").unwrap();
        let missing = dir.join("missing.exe");
        assert_eq!(
            pick_binary(&[missing.clone(), exe.clone()]),
            Some(exe.clone())
        );
        assert_eq!(pick_binary(&[missing]), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
