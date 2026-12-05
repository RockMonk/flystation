//! Запуск демона из UI: кнопка в сайдбаре и автозапуск при первом
//! старте приложения. Демон — единственный владелец HID и профилей;
//! второй экземпляр сам завершается через SingleInstance, поэтому
//! повторный запуск безопасен. Бинарник ищется рядом с текущим
//! исполняемым файлом (target/release, симлинки ~/.local/bin его
//! разрешают) и в PATH.

use flystation_ipc::Request;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// Кандидаты на бинарник демона: сначала сосед текущего exe,
/// затем каталоги PATH. Чистая функция — тестируется без env.
fn candidates_from(exe: Option<&Path>, path_var: Option<&OsStr>) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(dir) = exe.and_then(Path::parent) {
        candidates.push(dir.join("flystationd"));
    }
    if let Some(path_var) = path_var {
        for dir in std::env::split_paths(path_var) {
            candidates.push(dir.join("flystationd"));
        }
    }
    candidates
}

fn daemon_candidates() -> Vec<PathBuf> {
    let exe = std::env::current_exe().ok();
    let path_var = std::env::var_os("PATH");
    candidates_from(exe.as_deref(), path_var.as_deref())
}

/// Первый существующий исполняемый файл из кандидатов.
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

/// Detached-запуск: stdio в null (демон пишет лог в файл сам),
/// своя process group — Ctrl+C в терминале UI не убивает демон,
/// и демон переживает закрытие UI.
fn spawn_detached(bin: &Path) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    Command::new(bin)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("не удалось запустить {}: {e}", bin.display()))
}

async fn status_ok() -> bool {
    tokio::task::spawn_blocking(|| {
        flystation_ipc::request(&Request::Status, Duration::from_millis(300))
    })
    .await
    .map(|r| r.map(|resp| resp.ok).unwrap_or(false))
    .unwrap_or(false)
}

/// Запустить демон, если он не отвечает. Ok(true) — процесс запущен
/// нами и ответил на IPC; Ok(false) — демон уже работал; Err —
/// бинарник не найден, запуск не удался или IPC не поднялся за 6 с.
pub async fn ensure_daemon() -> Result<bool, String> {
    if status_ok().await {
        return Ok(false);
    }
    let bin = pick_binary(&daemon_candidates())
        .ok_or_else(|| "бинарник flystationd не найден ни рядом с UI, ни в PATH".to_string())?;
    spawn_detached(&bin)?;
    for _ in 0..24 {
        tokio::time::sleep(Duration::from_millis(250)).await;
        if status_ok().await {
            return Ok(true);
        }
    }
    Err(format!(
        "{} запущен, но IPC не ответил за 6 с (см. лог сервиса)",
        bin.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidates_prefer_exe_sibling_then_path() {
        let exe = Path::new("/opt/flystation/flystation-ui");
        let path = OsStr::new("/usr/bin:/home/u/.local/bin");
        let candidates = candidates_from(Some(exe), Some(path));
        assert_eq!(candidates[0], PathBuf::from("/opt/flystation/flystationd"));
        assert!(candidates.contains(&PathBuf::from("/usr/bin/flystationd")));
        assert!(candidates.contains(&PathBuf::from("/home/u/.local/bin/flystationd")));
        assert!(candidates_from(None, None).is_empty());
    }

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
}
