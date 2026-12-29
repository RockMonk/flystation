//! Managing the flystationd service from the UI ("Settings"): installing and
//! removing the systemd user unit (autostart on login),
//! starting and stopping. Without an installed unit the service is launched
//! as a detached process (daemon_launch), stopping is done by pid from IPC
//! Status. All commands run in spawn_blocking.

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
        .map_err(|e| {
            crate::tr_format!(
                "не удалось запустить systemctl: {e}",
                "could not run systemctl: {e}"
            )
        })?;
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
        .map_err(|e| crate::tr_format!("задача прервана: {e}", "task interrupted: {e}"))?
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
    Err(crate::i18n::tr(
        "сервис запущен, но IPC не ответил за 6 с",
        "the service started, but IPC did not respond within 6 s",
    )
    .into())
}

/// Stop a running service: service-managed — via systemctl,
/// detached (launched by the UI) — SIGTERM by pid; wait up to 3 s for IPC to go away.
async fn stop_running() -> Result<(), String> {
    if is_installed() {
        // stop may return an error if the unit is not loaded — not fatal.
        let _ = blocking(|| systemctl(&["stop", "flystationd"])).await;
    }
    if let Some(pid) = status_pid().await {
        blocking(move || {
            let out = std::process::Command::new("kill")
                .arg("-TERM")
                .arg(pid.to_string())
                .output()
                .map_err(|e| {
                    crate::tr_format!(
                        "не удалось остановить pid {pid}: {e}",
                        "could not stop pid {pid}: {e}"
                    )
                })?;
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
    Err(crate::i18n::tr(
        "сервис не остановился за 3 с",
        "the service did not stop within 3 s",
    )
    .into())
}

/// Find the daemon binary for ExecStart: sibling of the current exe, then PATH.
/// None — the binary was not found, the unit keeps the %h/.local/bin template.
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

/// systemd escaping of the daemon path for ExecStart (audit 2026-12-10,
/// stage 4): the path is always in double quotes; inside, `\`, `"`
/// and `%` → `%%` are escaped (otherwise % would start a new specifier). Spaces in the path
/// (working directory "Flydigi Linux (Vader 4 Pro)") without quotes split
/// ExecStart into arguments. Relative paths, control characters
/// (newline — injection of a second unit directive) and non-UTF8 are rejected.
pub fn systemd_quote_path(binary: &Path) -> Result<String, String> {
    let s = binary.to_str().ok_or_else(|| {
        crate::tr_format!(
            "путь демона не является UTF-8: {}",
            "daemon path is not UTF-8: {}",
            binary.display()
        )
    })?;
    if !binary.is_absolute() {
        return Err(crate::tr_format!(
            "путь демона для ExecStart должен быть абсолютным: {s}",
            "daemon path for ExecStart must be absolute: {s}"
        ));
    }
    if s.chars().any(|c| c.is_control()) {
        return Err(crate::tr_format!(
            "путь демона содержит недопустимые символы: {s:?}",
            "daemon path contains invalid characters: {s:?}"
        ));
    }
    let escaped = s
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('%', "%%");
    Ok(format!("\"{escaped}\""))
}

/// Substitute the daemon path into the bundled unit template.
pub fn render_unit_for(binary: &Path) -> Result<String, String> {
    Ok(UNIT_FILE.replace("%h/.local/bin/flystationd", &systemd_quote_path(binary)?))
}

/// Unit content to write: with the real daemon path if it was found,
/// otherwise the template. This way package installation (/usr/bin/flystationd) and manual
/// (~/.local/bin/flystationd) do not conflict.
pub fn unit_content() -> Result<String, String> {
    match resolve_daemon_binary() {
        Some(p) => render_unit_for(&p),
        None => Ok(UNIT_FILE.to_string()),
    }
}

/// Atomic file write: tmp in the same directory (create_new, without
/// following symlinks of the target path) → fsync → rename over the target →
/// fsync of the directory. rename replaces the symlink itself, not its target.
fn atomic_write(path: &Path, content: &str) -> Result<(), String> {
    use std::io::Write;
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent).map_err(|e| {
        crate::tr_format!(
            "не удалось создать {}: {e}",
            "could not create {}: {e}",
            parent.display()
        )
    })?;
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
            .map_err(|e| {
                crate::tr_format!(
                    "не удалось создать временный unit {}: {e}",
                    "could not create temporary unit {}: {e}",
                    tmp.display()
                )
            })?;
        f.write_all(content.as_bytes()).map_err(|e| {
            crate::tr_format!(
                "не удалось записать {}: {e}",
                "could not write {}: {e}",
                tmp.display()
            )
        })?;
        f.sync_all().map_err(|e| {
            crate::tr_format!(
                "не удалось сбросить {}: {e}",
                "could not flush {}: {e}",
                tmp.display()
            )
        })?;
        drop(f);
        std::fs::rename(&tmp, path).map_err(|e| {
            crate::tr_format!(
                "не удалось установить {}: {e}",
                "could not install {}: {e}",
                path.display()
            )
        })?;
        // fsync of the directory — so the rename survives a power loss.
        std::fs::File::open(parent)
            .and_then(|d| d.sync_all())
            .map_err(|e| {
                crate::tr_format!(
                    "не удалось сбросить каталог {}: {e}",
                    "could not flush directory {}: {e}",
                    parent.display()
                )
            })?;
        Ok(())
    })();
    if write_result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    write_result
}

/// Install the unit into ~/.config/systemd/user, enable autostart and
/// start it. Order (audit stage 4): first atomically write the unit and
/// do daemon-reload — and only then stop the running
/// daemon. A write/escaping error no longer leaves the user
/// without a service: the old daemon keeps running until installation succeeds.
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
    Ok(crate::i18n::tr(
        "сервис установлен и запущен (автозапуск при входе в систему)",
        "service installed and started (autostart at login)",
    )
    .into())
}

/// Stop the service, remove it from autostart and delete the unit file.
pub async fn remove() -> Result<String, String> {
    stop_running().await?;
    blocking(|| {
        if is_installed() {
            let _ = systemctl(&["disable", "flystationd"]);
            std::fs::remove_file(unit_path()).map_err(|e| {
                crate::tr_format!(
                    "не удалось удалить unit-файл: {e}",
                    "could not delete the unit file: {e}"
                )
            })?;
            systemctl(&["daemon-reload"])?;
        }
        Ok(())
    })
    .await?;
    Ok(crate::i18n::tr("сервис удалён и остановлен", "service removed and stopped").into())
}

/// Start the service: via systemd if the unit is installed, otherwise
/// as a detached process.
pub async fn start() -> Result<String, String> {
    if is_installed() {
        blocking(|| systemctl(&["start", "flystationd"])).await?;
        wait_ipc_up().await?;
    } else {
        crate::daemon_launch::ensure_daemon().await?;
    }
    Ok(crate::i18n::tr("сервис запущен", "service started").into())
}

pub async fn stop() -> Result<String, String> {
    stop_running().await?;
    Ok(crate::i18n::tr("сервис остановлен", "service stopped").into())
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
        // Audit stage 5 (item 34): without a restart limit a failing daemon
        // restarts endlessly; sandboxing limits the damage.
        assert!(UNIT_FILE.contains("StartLimitIntervalSec=30"));
        assert!(UNIT_FILE.contains("StartLimitBurst=5"));
        assert!(UNIT_FILE.contains("ProtectSystem=strict"));
        assert!(UNIT_FILE.contains("PrivateTmp=yes"));
        // AF_NETLINK is required by the udev hotplug monitor.
        assert!(UNIT_FILE.contains("RestrictAddressFamilies=AF_UNIX AF_NETLINK"));
        // NoNewPrivileges would break the sudo helper of native mode.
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
        // Audit stage 4: spaces split ExecStart, % started a specifier.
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
        // Audit stage 4: writing the unit must not follow symlinks.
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
