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

/// systemd-экранирование пути демона для ExecStart (аудит 2026-12-10,
/// этап 4): путь всегда в двойных кавычках; внутри экранируются `\`, `"`
/// и `%` → `%%` (иначе % начнёт новый specifier). Пробелы в пути
/// (рабочий каталог «Flydigi Linux (Vader 4 Pro)») без кавычек резали
/// ExecStart на аргументы. Относительные пути, control-символы
/// (newline — инъекция второй директивы юнита) и не-UTF8 отклоняются.
pub fn systemd_quote_path(binary: &Path) -> Result<String, String> {
    let s = binary
        .to_str()
        .ok_or_else(|| format!("путь демона не является UTF-8: {}", binary.display()))?;
    if !binary.is_absolute() {
        return Err(format!(
            "путь демона для ExecStart должен быть абсолютным: {s}"
        ));
    }
    if s.chars().any(|c| c.is_control()) {
        return Err(format!("путь демона содержит недопустимые символы: {s:?}"));
    }
    let escaped = s
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('%', "%%");
    Ok(format!("\"{escaped}\""))
}

/// Подставить путь к демону в шаблон комплектного unit.
pub fn render_unit_for(binary: &Path) -> Result<String, String> {
    Ok(UNIT_FILE.replace("%h/.local/bin/flystationd", &systemd_quote_path(binary)?))
}

/// Содержимое unit для записи: с реальным путём демона, если он найден,
/// иначе шаблон. Так пакетная установка (/usr/bin/flystationd) и ручная
/// (~/.local/bin/flystationd) не конфликтуют.
pub fn unit_content() -> Result<String, String> {
    match resolve_daemon_binary() {
        Some(p) => render_unit_for(&p),
        None => Ok(UNIT_FILE.to_string()),
    }
}

/// Атомарная запись файла: tmp в том же каталоге (create_new, без
/// следования симлинкам целевого пути) → fsync → rename поверх цели →
/// fsync каталога. rename заменяет сам симлинк, а не его цель.
fn atomic_write(path: &Path, content: &str) -> Result<(), String> {
    use std::io::Write;
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)
        .map_err(|e| format!("не удалось создать {}: {e}", parent.display()))?;
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "flystationd.service".into());
    let tmp = parent.join(format!(".{file_name}.tmp-{}", std::process::id()));
    let write_result = (|| -> Result<(), String> {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
            .map_err(|e| format!("не удалось создать временный unit {}: {e}", tmp.display()))?;
        f.write_all(content.as_bytes())
            .map_err(|e| format!("не удалось записать {}: {e}", tmp.display()))?;
        f.sync_all()
            .map_err(|e| format!("не удалось сбросить {}: {e}", tmp.display()))?;
        drop(f);
        std::fs::rename(&tmp, path)
            .map_err(|e| format!("не удалось установить {}: {e}", path.display()))?;
        // fsync каталога — чтобы rename пережил падение питания.
        std::fs::File::open(parent)
            .and_then(|d| d.sync_all())
            .map_err(|e| format!("не удалось сбросить каталог {}: {e}", parent.display()))?;
        Ok(())
    })();
    if write_result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    write_result
}

/// Установить unit в ~/.config/systemd/user, включить автозапуск и
/// запустить. Порядок (аудит этап 4): сначала атомарно записать unit и
/// сделать daemon-reload — и только потом останавливать работающий
/// демон. Ошибка записи/экранирования больше не оставляет пользователя
/// без сервиса: старый демон продолжает работать до успешной установки.
pub async fn install() -> Result<String, String> {
    let content = unit_content()?;
    blocking(move || {
        let path = unit_path();
        atomic_write(&path, &content)?;
        systemctl(&["daemon-reload"])?;
        Ok(())
    })
    .await?;
    stop_running().await?;
    blocking(|| systemctl(&["enable", "--now", "flystationd"])).await?;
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
    fn bundled_unit_has_restart_limit_and_sandboxing() {
        // Аудит этап 5 (п.34): без лимита рестартов сбойный демон
        // перезапускается бесконечно; изоляция ограничивает ущерб.
        assert!(UNIT_FILE.contains("StartLimitIntervalSec=30"));
        assert!(UNIT_FILE.contains("StartLimitBurst=5"));
        assert!(UNIT_FILE.contains("ProtectSystem=strict"));
        assert!(UNIT_FILE.contains("PrivateTmp=yes"));
        // AF_NETLINK обязателен udev-монитору hotplug.
        assert!(UNIT_FILE.contains("RestrictAddressFamilies=AF_UNIX AF_NETLINK"));
        // NoNewPrivileges сломал бы sudo-помощник native-режима.
        assert!(!UNIT_FILE.contains("NoNewPrivileges=yes"));
    }

    #[test]
    fn render_unit_for_replaces_local_path() {
        let rendered = render_unit_for(Path::new("/usr/bin/flystationd")).unwrap();
        assert!(rendered.contains("ExecStart=\"/usr/bin/flystationd\""));
        assert!(!rendered.contains("%h/.local/bin/flystationd"));
        assert!(rendered.contains("WantedBy=default.target"));
    }

    #[test]
    fn systemd_quote_handles_spaces_percents_and_quotes() {
        // Аудит этап 4: пробелы резали ExecStart, % начинал specifier.
        let q = systemd_quote_path(Path::new("/home/u/Flydigi Linux (Vader 4 Pro)/flystationd"))
            .unwrap();
        assert_eq!(q, "\"/home/u/Flydigi Linux (Vader 4 Pro)/flystationd\"");
        assert_eq!(
            systemd_quote_path(Path::new("/opt/100%/fly\"stationd")).unwrap(),
            "\"/opt/100%%/fly\\\"stationd\""
        );
        assert_eq!(
            systemd_quote_path(Path::new("/opt/back\\slash/flystationd")).unwrap(),
            "\"/opt/back\\\\slash/flystationd\""
        );
    }

    #[test]
    fn systemd_quote_rejects_relative_and_newline() {
        assert!(systemd_quote_path(Path::new("relative/flystationd")).is_err());
        assert!(systemd_quote_path(Path::new("/abs/\nExecStart=/evil")).is_err());
        assert!(render_unit_for(Path::new("flystationd")).is_err());
    }

    #[test]
    fn atomic_write_replaces_symlink_not_its_target() {
        // Аудит этап 4: запись unit не должна следовать симлинкам.
        #[cfg(unix)]
        {
            let dir =
                std::env::temp_dir().join(format!("flystation-unit-test-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let victim = dir.join("victim.txt");
            std::fs::write(&victim, "не трогать").unwrap();
            let link = dir.join(UNIT_NAME);
            std::os::unix::fs::symlink(&victim, &link).unwrap();
            atomic_write(&link, "unit-content").unwrap();
            assert_eq!(std::fs::read_to_string(&victim).unwrap(), "не трогать");
            assert!(!link.symlink_metadata().unwrap().file_type().is_symlink());
            assert_eq!(std::fs::read_to_string(&link).unwrap(), "unit-content");
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }
}
