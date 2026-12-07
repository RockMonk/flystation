//! Управление сервисом flystationd из UI («Настройки»): установка и
//! удаление systemd user unit (автозапуск при входе в систему),
//! запуск и остановка. Без установленного unit сервис запускается
//! detached-процессом (daemon_launch), остановка — по pid из IPC
//! Status. Все команды выполняются в spawn_blocking.

use std::path::{Path, PathBuf};
use std::time::Duration;

const UNIT_FILE: &str = include_str!("../../../contrib/systemd/flystationd.service");
const UNIT_NAME: &str = "flystationd.service";

pub fn unit_path_from(home: &Path) -> PathBuf {
    home.join(".config")
        .join("systemd")
        .join("user")
        .join(UNIT_NAME)
}

pub fn unit_path() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    unit_path_from(&home)
}

pub fn is_installed() -> bool {
    unit_path().is_file()
}

fn systemctl(args: &[&str]) -> Result<(), String> {
    let out = std::process::Command::new("systemctl")
        .arg("--user")
        .args(args)
        .output()
        .map_err(|e| format!("не удалось запустить systemctl: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "systemctl --user {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

async fn blocking<F>(f: F) -> Result<(), String>
where
    F: FnOnce() -> Result<(), String> + Send + 'static,
{
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| format!("задача прервана: {e}"))?
}

async fn status_pid() -> Option<u32> {
    tokio::task::spawn_blocking(|| {
        flystation_ipc::request(&flystation_ipc::Request::Status, Duration::from_millis(300))
            .ok()
            .and_then(|r| r.status)
            .map(|s| s.pid)
    })
    .await
    .ok()
    .flatten()
}

async fn wait_ipc_up() -> Result<(), String> {
    for _ in 0..24 {
        if status_pid().await.is_some() {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    Err("сервис запущен, но IPC не ответил за 6 с".into())
}

/// Остановить работающий сервис: service-managed — через systemctl,
/// detached (запущен UI) — SIGTERM по pid; ожидание ухода IPC до 3 с.
async fn stop_running() -> Result<(), String> {
    if is_installed() {
        // stop может вернуть ошибку, если unit не загружен — не фатально.
        let _ = blocking(|| systemctl(&["stop", "flystationd"])).await;
    }
    if let Some(pid) = status_pid().await {
        blocking(move || {
            let out = std::process::Command::new("kill")
                .arg("-TERM")
                .arg(pid.to_string())
                .output()
                .map_err(|e| format!("не удалось остановить pid {pid}: {e}"))?;
            if out.status.success() {
                Ok(())
            } else {
                Err(format!(
                    "kill {pid}: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                ))
            }
        })
        .await?;
    }
    for _ in 0..15 {
        if status_pid().await.is_none() {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    Err("сервис не остановился за 3 с".into())
}

/// Найти бинарник демона для ExecStart: сосед текущего exe, затем PATH.
/// None — бинарник не найден, unit остаётся с шаблоном %h/.local/bin.
fn resolve_daemon_binary() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("flystationd"));
        }
    }
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            candidates.push(dir.join("flystationd"));
        }
    }
    candidates.into_iter().find(|p| p.is_file())
}

/// Подставить путь к демону в шаблон комплектного unit.
pub fn render_unit_for(binary: &Path) -> String {
    UNIT_FILE.replace("%h/.local/bin/flystationd", &binary.display().to_string())
}

/// Содержимое unit для записи: с реальным путём демона, если он найден,
/// иначе шаблон. Так пакетная установка (/usr/bin/flystationd) и ручная
/// (~/.local/bin/flystationd) не конфликтуют.
pub fn unit_content() -> String {
    resolve_daemon_binary()
        .map(|p| render_unit_for(&p))
        .unwrap_or_else(|| UNIT_FILE.to_string())
}

/// Установить unit в ~/.config/systemd/user, включить автозапуск и
/// запустить. Работающий detached-процесс сначала останавливается,
/// иначе второй экземпляр не поднимется (SingleInstance).
pub async fn install() -> Result<String, String> {
    stop_running().await?;
    let content = unit_content();
    blocking(move || {
        let path = unit_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("не удалось создать {}: {e}", parent.display()))?;
        }
        std::fs::write(&path, content)
            .map_err(|e| format!("не удалось записать {}: {e}", path.display()))?;
        systemctl(&["daemon-reload"])?;
        systemctl(&["enable", "--now", "flystationd"])?;
        Ok(())
    })
    .await?;
    wait_ipc_up().await?;
    Ok("сервис установлен и запущен (автозапуск при входе в систему)".into())
}

/// Остановить сервис, убрать из автозапуска и удалить unit-файл.
pub async fn remove() -> Result<String, String> {
    stop_running().await?;
    blocking(|| {
        if is_installed() {
            let _ = systemctl(&["disable", "flystationd"]);
            std::fs::remove_file(unit_path())
                .map_err(|e| format!("не удалось удалить unit-файл: {e}"))?;
            systemctl(&["daemon-reload"])?;
        }
        Ok(())
    })
    .await?;
    Ok("сервис удалён и остановлен".into())
}

/// Запустить сервис: через systemd, если unit установлен, иначе
/// detached-процессом.
pub async fn start() -> Result<String, String> {
    if is_installed() {
        blocking(|| systemctl(&["start", "flystationd"])).await?;
        wait_ipc_up().await?;
    } else {
        crate::daemon_launch::ensure_daemon().await?;
    }
    Ok("сервис запущен".into())
}

pub async fn stop() -> Result<String, String> {
    stop_running().await?;
    Ok("сервис остановлен".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_path_is_systemd_user_dir() {
        assert_eq!(
            unit_path_from(Path::new("/home/u")),
            PathBuf::from("/home/u/.config/systemd/user/flystationd.service")
        );
    }

    #[test]
    fn bundled_unit_starts_binary_and_autostarts() {
        assert!(UNIT_FILE.contains("ExecStart=%h/.local/bin/flystationd"));
        assert!(UNIT_FILE.contains("WantedBy=default.target"));
        assert!(UNIT_FILE.contains("Restart=on-failure"));
    }

    #[test]
    fn render_unit_for_replaces_local_path() {
        let rendered = render_unit_for(Path::new("/usr/bin/flystationd"));
        assert!(rendered.contains("ExecStart=/usr/bin/flystationd"));
        assert!(!rendered.contains("%h/.local/bin/flystationd"));
        assert!(rendered.contains("WantedBy=default.target"));
    }
}
