//! Single-instance guard for the FlyStation UI.
//!
//! The first UI process holds a per-user runtime lock and listens for a
//! "show" request. A second launch from the application menu does not open
//! another window: it signals the running instance (which restores/focuses
//! its window) and exits immediately.
//!
//! Unix uses flock + a Unix socket in XDG_RUNTIME_DIR; Windows uses the
//! shared LockFileEx SingleInstance lock + a user-only named pipe. Both locks
//! are released by the OS when the process dies, so a crash never leaves a
//! stale lock blocking the next start.

use flystation_ipc::SingleInstance;
#[cfg(any(unix, windows))]
use std::path::Path;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[cfg(any(unix, windows))]
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};

static SHOW_REQUESTED: AtomicBool = AtomicBool::new(false);

/// Result of claiming the UI's single-instance role.
pub enum Claim {
    Primary(Primary),
    Secondary,
}

/// Keeps the runtime lock alive for the lifetime of the UI process.
pub struct Primary {
    _lock: SingleInstance,
    #[cfg(unix)]
    socket: PathBuf,
}

#[cfg(unix)]
impl Drop for Primary {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.socket);
    }
}

fn lock_path() -> PathBuf {
    flystation_ipc::runtime_dir().join("flystation-ui.lock")
}

#[cfg(unix)]
fn ui_socket_path() -> PathBuf {
    flystation_ipc::runtime_dir().join("flystation-ui.sock")
}

#[cfg(windows)]
fn ui_pipe_name() -> String {
    format!("{}-ui", flystation_ipc::pipe::pipe_name())
}

/// Claim the UI's single-instance role. `Ok(Secondary)` means another
/// instance already owns the lock and has been asked to show its window.
pub fn claim() -> Result<Claim, String> {
    #[cfg(unix)]
    {
        claim_unix(&lock_path(), &ui_socket_path())
    }
    #[cfg(windows)]
    {
        claim_windows(&lock_path(), &ui_pipe_name())
    }
    #[cfg(not(any(unix, windows)))]
    {
        match SingleInstance::acquire_at(&lock_path()) {
            Ok(lock) => Ok(Claim::Primary(Primary { _lock: lock })),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(Claim::Secondary),
            Err(e) => Err(format!("UI single-instance lock: {e}")),
        }
    }
}

#[cfg(unix)]
fn claim_unix(lock_path: &Path, socket_path: &Path) -> Result<Claim, String> {
    if let Some(parent) = lock_path.parent() {
        let _ = std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(parent);
    }
    match SingleInstance::acquire_at(lock_path) {
        Ok(lock) => {
            // The lock proves no live UI owns this path, so a leftover socket
            // from a crash can be removed safely.
            let _ = std::fs::remove_file(socket_path);
            let listener = UnixListener::bind(socket_path)
                .map_err(|e| format!("UI single-instance socket: {e}"))?;
            if let Err(e) =
                std::fs::set_permissions(socket_path, std::fs::Permissions::from_mode(0o600))
            {
                let _ = std::fs::remove_file(socket_path);
                return Err(format!("UI single-instance socket permissions: {e}"));
            }
            if let Err(e) = std::thread::Builder::new()
                .name("flystation-ui-single".into())
                .spawn(move || accept_unix(listener))
            {
                let _ = std::fs::remove_file(socket_path);
                return Err(format!("UI single-instance listener: {e}"));
            }
            Ok(Claim::Primary(Primary {
                _lock: lock,
                socket: socket_path.to_path_buf(),
            }))
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            let _ = signal_unix(socket_path);
            Ok(Claim::Secondary)
        }
        Err(e) => Err(format!("UI single-instance lock: {e}")),
    }
}

#[cfg(unix)]
fn accept_unix(listener: UnixListener) {
    for incoming in listener.incoming() {
        match incoming {
            Ok(mut stream) => {
                let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
                handle_stream(&mut stream);
            }
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

#[cfg(unix)]
fn signal_unix(socket_path: &Path) -> bool {
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    loop {
        match UnixStream::connect(socket_path) {
            Ok(mut stream) => {
                let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
                if stream.write_all(b"show\n").is_err() {
                    return false;
                }
                let mut buf = [0u8; 16];
                let _ = stream.read(&mut buf);
                return true;
            }
            Err(_) if std::time::Instant::now() >= deadline => return false,
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

#[cfg(windows)]
fn claim_windows(lock_path: &Path, pipe_name: &str) -> Result<Claim, String> {
    match SingleInstance::acquire_at(lock_path) {
        Ok(lock) => {
            let listener = flystation_ipc::pipe::PipeListener::bind_named(pipe_name)
                .map_err(|e| format!("UI single-instance pipe: {e}"))?;
            std::thread::Builder::new()
                .name("flystation-ui-single".into())
                .spawn(move || accept_windows(listener))
                .map_err(|e| format!("UI single-instance listener: {e}"))?;
            Ok(Claim::Primary(Primary { _lock: lock }))
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            let _ = signal_windows(pipe_name);
            Ok(Claim::Secondary)
        }
        Err(e) => Err(format!("UI single-instance lock: {e}")),
    }
}

#[cfg(windows)]
fn accept_windows(listener: flystation_ipc::pipe::PipeListener) {
    loop {
        match listener.accept() {
            Ok((mut stream, ())) => {
                let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
                handle_stream(&mut stream);
                stream.drain_until_eof();
            }
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

#[cfg(windows)]
fn signal_windows(pipe_name: &str) -> bool {
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    loop {
        match flystation_ipc::pipe::connect(pipe_name, Duration::from_millis(200)) {
            Ok(mut stream) => {
                let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
                if stream.write_all(b"show\n").is_err() {
                    return false;
                }
                let mut buf = [0u8; 16];
                let _ = stream.read(&mut buf);
                return true;
            }
            Err(_) if std::time::Instant::now() >= deadline => return false,
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

#[cfg(any(unix, windows))]
fn handle_stream<S: Read + Write>(stream: &mut S) {
    let mut buf = [0u8; 32];
    let n = stream.read(&mut buf).unwrap_or(0);
    if n > 0 && buf[..n].starts_with(b"show") {
        request_show();
    }
    let _ = stream.write_all(b"ok\n");
}

fn request_show() {
    SHOW_REQUESTED.store(true, Ordering::SeqCst);
}

fn take_show_request() -> bool {
    SHOW_REQUESTED.swap(false, Ordering::SeqCst)
}

/// Iced subscription: turns a show request from a second launch into an
/// application message that restores/focuses (or recreates) the main window.
pub fn subscription() -> iced::Subscription<()> {
    iced::Subscription::run(show_stream)
}

fn show_stream() -> impl iced::futures::Stream<Item = ()> {
    iced::stream::channel(4, |mut sender| async move {
        use iced::futures::SinkExt;
        loop {
            if take_show_request() && sender.send(()).await.is_err() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::time::Instant;

    fn temp_paths(tag: &str) -> (PathBuf, PathBuf) {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "flystation-ui-single-{tag}-{}-{nonce}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        (dir.join("ui.lock"), dir.join("ui.sock"))
    }

    fn cleanup(lock: &Path) {
        let _ = std::fs::remove_file(lock);
        if let Some(parent) = lock.parent() {
            let _ = std::fs::remove_dir_all(parent);
        }
    }

    #[test]
    fn second_claim_is_secondary_and_requests_show() {
        let (lock, socket) = temp_paths("signal");
        while take_show_request() {}
        let first = claim_unix(&lock, &socket).unwrap();
        assert!(matches!(first, Claim::Primary(_)));

        let second = claim_unix(&lock, &socket).unwrap();
        assert!(matches!(second, Claim::Secondary));

        let deadline = Instant::now() + Duration::from_secs(2);
        while !take_show_request() {
            assert!(
                Instant::now() < deadline,
                "второй экземпляр должен запросить показ окна"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        drop(first);
        cleanup(&lock);
    }

    #[test]
    fn lock_is_released_after_primary_drops() {
        let (lock, socket) = temp_paths("release");
        let first = claim_unix(&lock, &socket).unwrap();
        assert!(matches!(first, Claim::Primary(_)));
        drop(first);

        let third = claim_unix(&lock, &socket).unwrap();
        assert!(matches!(third, Claim::Primary(_)));
        drop(third);
        cleanup(&lock);
    }
}
