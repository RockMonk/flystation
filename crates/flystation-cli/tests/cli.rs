//! CLI integration tests (audit 2026-12-13, P3-8): exit codes, the direct-HID
//! guard with a live daemon, config writing via mock IPC and
//! the warning about the ignored --backup. XDG_RUNTIME_DIR of each
//! run is an empty temporary directory: the user's real daemon socket
//! is not touched.

#![cfg(unix)]

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn tmp_dir(tag: &str) -> PathBuf {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let d = std::env::temp_dir().join(format!(
        "flystation-cli-test-{tag}-{}-{nonce}",
        std::process::id()
    ));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn cli(runtime: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_flystation-cli"))
        .args(args)
        .env("XDG_RUNTIME_DIR", runtime)
        .output()
        .expect("запуск flystation-cli")
}

/// Mock daemon: answers each connection with the next response from the list.
fn mock_daemon(
    runtime: &Path,
    responses: Vec<flystation_ipc::Response>,
) -> std::thread::JoinHandle<()> {
    let sock = runtime.join(flystation_ipc::SOCKET_FILE_NAME);
    let listener = UnixListener::bind(&sock).unwrap();
    std::thread::spawn(move || {
        for resp in responses {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let mut line = String::new();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            if reader.read_line(&mut line).is_err() {
                break;
            }
            let payload = flystation_ipc::encode_response(&resp).unwrap();
            let _ = stream.write_all(payload.as_bytes());
            let _ = stream.flush();
        }
    })
}

fn status_fixture() -> flystation_ipc::DaemonStatus {
    flystation_ipc::DaemonStatus {
        protocol_version: flystation_ipc::PROTOCOL_VERSION,
        daemon_version: "0.1.0".into(),
        pid: 4242,
        uptime_ms: 1000,
        device_connected: false,
        device_path: None,
        device_kind: String::new(),
        frames_hz: 0,
        polling_rate_hz: 0,
        output_device: String::new(),
        virtual_pad_present: false,
        output_error: None,
        latency_p50_us: 0,
        latency_p95_us: 0,
        latency_max_us: 0,
    }
}

/// A file that passes parse_config: 520 bytes, version 1.x in the first byte.
fn config_blob_file(dir: &Path) -> PathBuf {
    let file = dir.join("config.bin");
    let mut blob = vec![0u8; 520];
    blob[0] = 1;
    std::fs::write(&file, blob).unwrap();
    file
}

/// A V1-generation file (Vader 2/2 Pro): 520 bytes, version 0.1.
fn v1_config_blob_file(dir: &Path) -> PathBuf {
    let file = dir.join("config-v1.bin");
    let mut blob = vec![0u8; 520];
    blob[1] = 1;
    std::fs::write(&file, blob).unwrap();
    file
}

#[test]
fn help_exits_zero() {
    let dir = tmp_dir("help");
    let out = cli(&dir, &["--help"]);
    assert!(out.status.success());
    assert!(!out.stdout.is_empty());
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn status_without_daemon_exits_nonzero() {
    let dir = tmp_dir("no-daemon");
    let out = cli(&dir, &["status"]);
    assert!(!out.status.success(), "без демона status обязан падать");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("демон недоступен"), "{stderr}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn status_with_mock_daemon_exits_zero() {
    let dir = tmp_dir("mock-status");
    let server = mock_daemon(
        &dir,
        vec![flystation_ipc::Response::status(status_fixture())],
    );
    let out = cli(&dir, &["status"]);
    server.join().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}");
    assert!(stdout.contains("демон pid=4242"), "{stdout}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn direct_hid_guarded_when_daemon_alive() {
    let dir = tmp_dir("guard");
    // daemon_available() sends Ping — the mock answers ok.
    let server = mock_daemon(&dir, vec![flystation_ipc::Response::ok()]);
    let out = cli(&dir, &["dump"]);
    server.join().unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("flystationd запущен"), "{stderr}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn led_steady_invalid_color_exits_nonzero() {
    let dir = tmp_dir("bad-color");
    let out = cli(&dir, &["led", "steady", "zzzzzz"]);
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("hex"), "{stderr}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn restore_without_daemon_fails_and_warns_backup() {
    let dir = tmp_dir("restore-no-daemon");
    let file = config_blob_file(&dir);
    let out = cli(
        &dir,
        &[
            "device-config",
            "restore",
            file.to_str().unwrap(),
            "--backup",
            "/tmp/ignored-backup.bin",
        ],
    );
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("запустите flystationd"), "{stderr}");
    assert!(stderr.contains("--backup игнорируется"), "{stderr}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn restore_nonzero_config_id_rejected() {
    let dir = tmp_dir("restore-config-id");
    let file = config_blob_file(&dir);
    let out = cli(
        &dir,
        &[
            "device-config",
            "restore",
            file.to_str().unwrap(),
            "--config-id",
            "1",
        ],
    );
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("config_id != 0"), "{stderr}");
    std::fs::remove_dir_all(&dir).ok();
}

/// Regression: restore rejected V1-generation blobs (version 0.1, Vader 2)
/// with the new parser — "unsupported config version: 0.1".
#[test]
fn restore_via_mock_daemon_accepts_v1_blob() {
    let dir = tmp_dir("restore-v1");
    let file = v1_config_blob_file(&dir);
    let server = mock_daemon(
        &dir,
        vec![
            flystation_ipc::Response::ok(),
            flystation_ipc::Response::ok(),
            flystation_ipc::Response::device_summary("V1-конфиг записан, read-back совпал".into()),
        ],
    );
    let out = cli(&dir, &["device-config", "restore", file.to_str().unwrap()]);
    server.join().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(stdout.contains("восстановлен"), "{stdout}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn restore_via_mock_daemon_succeeds() {
    let dir = tmp_dir("restore-mock");
    let file = config_blob_file(&dir);
    // daemon_write_blob: Ping (daemon_running) → SetDeviceBlob → ok,
    // then GetDeviceConfig → summary.
    let server = mock_daemon(
        &dir,
        vec![
            flystation_ipc::Response::ok(),
            flystation_ipc::Response::ok(),
            flystation_ipc::Response::device_summary("конфиг записан, read-back совпал".into()),
        ],
    );
    let out = cli(&dir, &["device-config", "restore", file.to_str().unwrap()]);
    server.join().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(stdout.contains("восстановлен"), "{stdout}");
    assert!(stdout.contains("read-back совпал"), "{stdout}");
    std::fs::remove_dir_all(&dir).ok();
}
