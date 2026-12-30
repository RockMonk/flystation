//! Daemon IPC server: one request — one response (NDJSON). Transport: Unix
//! socket on Linux, per-user named pipe on Windows (flystation_ipc::pipe).
//! Daemon state (connection, metrics, device info, pending rumble)
//! is kept in SharedState and updated from the session loop.

#[cfg(test)]
use flystation_ipc::DeviceInfo;
#[cfg(test)]
use flystation_ipc::{read_line_capped, Request};
#[cfg(test)]
use std::io::BufReader;
mod profiles;
mod server;
mod state;
pub(crate) use server::IpcServer;

#[allow(unused_imports)]
pub(crate) use profiles::{
    auto_select_profile, auto_select_profile_in, delete_profile_toml, list_profiles,
    list_profiles_in, load_rumble_library, load_rumble_library_at, load_slot_profile,
    profile_file_path, profile_file_path_in, profiles_dir, read_profile_toml, read_profile_toml_in,
    resolve_profile_rumble, resolve_profile_rumble_with, resolve_slot_path, rumble_library_path,
    save_profile_toml, save_profile_toml_in, save_rumble_library, save_rumble_library_to, wall_ms,
    write_file_atomic,
};
#[allow(unused_imports)]
pub(crate) use state::{
    clear_device_op_error, device_op_expired, device_op_gate_error, device_op_sleep_gate_error,
    device_op_write_gate_error, events_since, expire_pending_device_op, push_analog_event,
    push_input_event, queue_device_op, record_device_op_error, v1_model_from_state,
    ConnectionGuard, DeviceConfigOp, DeviceOpKind, PendingProfile, RumbleRequest, SharedState,
};

#[cfg(test)]
use std::sync::atomic::AtomicBool;
#[cfg(test)]
use std::sync::atomic::Ordering;
#[cfg(test)]
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;
#[cfg(test)]
use std::time::Instant;

#[cfg(test)]
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
#[cfg(test)]
#[cfg(unix)]
#[allow(dead_code)]
type IpcListener = UnixListener;
#[cfg(test)]
#[cfg(unix)]
#[allow(dead_code)]
type IpcStream = UnixStream;

#[cfg(test)]
#[cfg(windows)]
use flystation_ipc::pipe::{PipeListener, PipeStream};
#[cfg(test)]
#[cfg(windows)]
#[allow(dead_code)]
type IpcListener = PipeListener;
#[cfg(test)]
#[cfg(windows)]
#[allow(dead_code)]
type IpcStream = PipeStream;

/// Maximum size of a single IPC request: a profile TOML with a recorded
/// macro (up to ~4000 steps) fits with room to spare; protection against
/// unbounded allocation (audit P3).
/// The request size limit is shared with clients, from flystation-ipc (P1).
const MAX_REQUEST_BYTES: usize = flystation_ipc::MAX_REQUEST_BYTES;

/// Maximum simultaneous IPC connections: extras are rejected immediately
/// so a local process cannot exhaust the daemon's threads (audit P1).
const MAX_CONNECTIONS: usize = 16;

/// Overall deadline for reading one IPC request (audit 2026-12-10):
/// a 2 s socket timeout per fill_buf did not protect against slow-loris —
/// a client sending one byte more often than every 2 s held the connection
/// and the slot forever. Now the whole message must fit this budget.
const REQUEST_READ_DEADLINE: Duration = Duration::from_secs(5);

/// TTL of a queued device config operation (audit 2026-12-10): an operation
/// queued while the pad was disconnected and "sent" in an ok response
/// used to execute at the next connection after any amount of time.
/// Now an expired operation is cancelled with an explicit error.
pub const DEVICE_OP_TTL: Duration = Duration::from_secs(10);

/// Cap on the profile file size on disk when reading/listing:
/// a huge or special file must not hold up an IPC thread.
pub(crate) const MAX_PROFILE_FILE_BYTES: u64 = 1024 * 1024;

/// Serializes profile writes across IPC threads (tmp+rename inside — atomic).
pub(crate) static PROFILE_SAVE_LOCK: Mutex<()> = Mutex::new(());

/// Ring buffer of button events for macro recording: ~4096 transitions
/// (minutes of active play). The UI polls the buffer every 100 ms while
/// recording, so overflow is only possible without recording.
pub const INPUT_EVENT_CAP: usize = 4096;

/// Output mute lifts itself after 10 s without renewal: a UI crash during
/// macro recording does not leave the virtual devices muted.
pub const OUTPUT_MUTE_TTL_MS: u64 = 10_000;

pub fn now_wall_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Mute is active until the deadline expires (daemon wall clock).
pub fn mute_active(until_ms: Option<u64>, now_ms: u64) -> bool {
    until_ms.map(|t| now_ms < t).unwrap_or(false)
}

/// Record a button transition into the session's ring buffer. Called only
/// on changes (not every frame) — allocations stay off the hot path.
#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn tmp_base(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "flystation-ipc-test-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(d.join("profiles")).unwrap();
        d
    }

    #[test]
    fn auto_select_picks_first_compatible_by_stem() {
        let base = tmp_base("auto-select-pick");
        let dir = base.join("profiles");
        // a = xinput, b/c = vader4pro (flydigi-v1 family). Sorted by stem.
        for (stem, device) in [("a", "xinput"), ("b", "vader4pro"), ("c", "vader4pro")] {
            let mut p = input_engine::profile::Profile::default_for_connected_kind(device);
            p.name = stem.to_string();
            std::fs::write(dir.join(format!("{stem}.toml")), p.to_toml().unwrap()).unwrap();
        }
        // flydigi-v1 → first compatible is "b" (a is foreign).
        let sel = auto_select_profile_in(&dir, "flydigi-v1").unwrap();
        assert_eq!(sel.stem.as_deref(), Some("b"));
        assert_eq!(sel.name, "b");
        // xinput → "a".
        let sel = auto_select_profile_in(&dir, "xinput").unwrap();
        assert_eq!(sel.stem.as_deref(), Some("a"));
        std::fs::remove_dir_all(base).ok();
    }

    #[test]
    fn auto_select_creates_basic_profile_when_none_compatible() {
        let base = tmp_base("auto-select-create");
        let dir = base.join("profiles");
        // Only a foreign (xinput) profile exists for a flydigi-v1 device.
        let mut foreign = input_engine::profile::Profile::default_for_connected_kind("xinput");
        foreign.name = "foreign".to_string();
        std::fs::write(dir.join("foreign.toml"), foreign.to_toml().unwrap()).unwrap();

        let sel = auto_select_profile_in(&dir, "flydigi-v1").unwrap();
        assert_eq!(sel.name, "vader4pro-basic");
        assert_eq!(sel.stem.as_deref(), Some("vader4pro-basic"));
        // Persisted to disk with the device-specific name.
        assert!(dir.join("vader4pro-basic.toml").exists());
        // Basic profile: correct device, no remapped buttons.
        let p = input_engine::profile::Profile::from_toml(&sel.toml).unwrap();
        assert_eq!(p.device, "vader4pro");
        assert!(p.layers.iter().all(|l| l.map.is_empty()));
        // A second call now selects the persisted basic profile (no duplicate).
        let sel2 = auto_select_profile_in(&dir, "flydigi-v1").unwrap();
        assert_eq!(sel2.stem.as_deref(), Some("vader4pro-basic"));
        std::fs::remove_dir_all(base).ok();
    }

    #[test]
    fn auto_select_empty_kind_is_none() {
        let base = tmp_base("auto-select-empty");
        let dir = base.join("profiles");
        assert!(auto_select_profile_in(&dir, "").is_none());
        std::fs::remove_dir_all(base).ok();
    }

    #[test]
    fn rumble_library_seeds_bundled_defaults_once() {
        let base = tmp_base("rumble-seed");
        let path = base.join("rumble-patterns.toml");
        // Missing file → the 12 bundled defaults appear.
        let lib = load_rumble_library_at(&path);
        assert_eq!(lib.patterns.len(), 12);
        assert!(lib.get("pistol").is_some());
        assert!(lib.get("sword").is_some());
        assert_eq!(lib.seeded.len(), 12);
        // Reading does not write the file.
        assert!(!path.exists());
        // Persisted library: a deleted default stays deleted (seeded marker).
        let mut lib = lib;
        assert!(lib.remove("pistol"));
        save_rumble_library_to(&path, &lib).unwrap();
        let back = load_rumble_library_at(&path);
        assert_eq!(back.patterns.len(), 11);
        assert!(back.get("pistol").is_none());
        // A user pattern with a bundled name is kept, not overwritten.
        let mut lib = back;
        let own = input_engine::rumble::RumblePattern {
            name: "rifle".into(),
            steps: vec![input_engine::rumble::RumbleStep::Rumble {
                left: 10,
                right: 10,
                left_trigger: 0,
                right_trigger: 0,
                duration_ms: 20,
            }],
            looped: false,
            description: Some("мой вариант".into()),
        };
        lib.upsert(own);
        save_rumble_library_to(&path, &lib).unwrap();
        let back = load_rumble_library_at(&path);
        assert_eq!(
            back.get("rifle").unwrap().description.as_deref(),
            Some("мой вариант")
        );
        assert_eq!(back.patterns.len(), 11);
        std::fs::remove_dir_all(base).ok();
    }

    #[test]
    fn slot_mapping_explicit_over_position() {
        let base = tmp_base("slots");
        let dir = base.join("profiles");
        for name in ["a", "b", "c"] {
            std::fs::write(dir.join(format!("{name}.toml")), "x").unwrap();
        }
        // Without slots.toml — position in the sorted list.
        assert_eq!(resolve_slot_path(&dir, 1), Some(dir.join("a.toml")));
        assert_eq!(resolve_slot_path(&dir, 3), Some(dir.join("c.toml")));
        // Explicit mapping beats position; adding a profile does not shift slots.
        std::fs::write(base.join("slots.toml"), "slot1 = \"c\"\nslot2 = \"a\"\n").unwrap();
        std::fs::write(dir.join("0-new.toml"), "x").unwrap();
        assert_eq!(resolve_slot_path(&dir, 1), Some(dir.join("c.toml")));
        assert_eq!(resolve_slot_path(&dir, 2), Some(dir.join("a.toml")));
        // A slot without an entry — fallback to position.
        assert_eq!(resolve_slot_path(&dir, 4), Some(dir.join("c.toml")));
        std::fs::remove_dir_all(&base).ok();
    }

    #[test]
    fn slot_mapping_rejects_path_traversal() {
        let base = tmp_base("traversal");
        let dir = base.join("profiles");
        std::fs::write(dir.join("a.toml"), "x").unwrap();
        std::fs::write(base.join("slots.toml"), "slot1 = \"../evil\"\n").unwrap();
        assert_eq!(resolve_slot_path(&dir, 1), Some(dir.join("a.toml")));
        std::fs::remove_dir_all(&base).ok();
    }

    #[test]
    fn read_line_capped_limits_size() {
        // In-memory stream: the cap/deadline logic is transport-independent
        // (Unix socket and Windows named pipe share this generic reader).
        let mut data = b"{\"type\":\"ping\"}\n".to_vec();
        data.extend_from_slice(&vec![b'x'; 2048]);
        data.extend_from_slice(b"late\n");
        let mut reader = BufReader::new(std::io::Cursor::new(data));
        let deadline = || Instant::now() + Duration::from_secs(5);
        assert_eq!(
            read_line_capped(&mut reader, 1024, deadline())
                .unwrap()
                .unwrap(),
            "{\"type\":\"ping\"}"
        );
        // A line without a newline longer than the limit — an error, not buffer growth.
        assert!(read_line_capped(&mut reader, 1024, deadline()).is_err());
        // Overall deadline in the past — TimedOut even with data ready.
        let err = read_line_capped(&mut reader, 1024, Instant::now()).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::TimedOut);
    }

    #[test]
    fn device_op_ttl_expires_stale_queue() {
        let now = Instant::now();
        assert!(!device_op_expired(None, now));
        assert!(!device_op_expired(Some(now), now));
        assert!(!device_op_expired(
            Some(now - DEVICE_OP_TTL + Duration::from_secs(1)),
            now
        ));
        assert!(device_op_expired(
            Some(now - DEVICE_OP_TTL - Duration::from_secs(1)),
            now
        ));
    }

    #[test]
    fn write_file_atomic_replaces_and_leaves_no_tmp() {
        let dir = tmp_base("atomic");
        let path = dir.join("profiles").join("p.toml");
        write_file_atomic(&path, "first").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "first");
        write_file_atomic(&path, "second-content").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "second-content");
        let leftovers: Vec<_> = std::fs::read_dir(dir.join("profiles"))
            .unwrap()
            .filter_map(|e| e.ok())
            .collect();
        assert_eq!(leftovers.len(), 1, "tmp-файлов остаться не должно");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn input_event_buffer_filters_by_seq_and_caps() {
        let mut s = SharedState::default();
        push_input_event(&mut s, 1000, "A", true);
        push_input_event(&mut s, 1120, "A", false);
        push_input_event(&mut s, 1500, "B", true);
        let all = events_since(&s, 0);
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].seq, 1);
        let tail = events_since(&s, 2);
        assert_eq!(tail.len(), 1);
        assert_eq!(tail[0].button, "B");
        assert!(events_since(&s, 3).is_empty());
        // Ring buffer: old events are evicted, seq keeps growing.
        for i in 0..INPUT_EVENT_CAP + 10 {
            push_input_event(&mut s, 2000 + i as u64, "X", true);
        }
        assert_eq!(s.input_events.len(), INPUT_EVENT_CAP);
        assert_eq!(s.input_events.front().unwrap().seq, 14);
        assert_eq!(s.input_event_seq, 3 + INPUT_EVENT_CAP as u64 + 10);
    }

    /// Benchmark for the GetInputEvents hot path: `events_since` over a
    /// full ring buffer (worst case, since_seq = 0) and over a tail
    /// window. Prints timings; the bound is deliberately generous so
    /// the test only fails on gross regressions, not CI jitter.
    #[test]
    fn bench_events_since_full_and_tail() {
        let mut s = SharedState::default();
        for i in 0..INPUT_EVENT_CAP {
            push_input_event(&mut s, 1000 + i as u64, "A", i % 2 == 0);
        }
        assert_eq!(s.input_events.len(), INPUT_EVENT_CAP);

        let iters = 200;
        let start = std::time::Instant::now();
        let mut total = 0usize;
        for _ in 0..iters {
            total += events_since(&s, 0).len();
        }
        let full = start.elapsed();
        assert_eq!(total, iters * INPUT_EVENT_CAP);

        let tail_seq = s.input_event_seq - 10;
        let start = std::time::Instant::now();
        let mut total = 0usize;
        for _ in 0..iters {
            total += events_since(&s, tail_seq).len();
        }
        let tail = start.elapsed();
        assert_eq!(total, iters * 10);

        eprintln!(
            "bench_events_since: full(cap={INPUT_EVENT_CAP}) {iters} iters in {full:?} \
             ({:?}/iter), tail(10) {iters} iters in {tail:?} ({:?}/iter)",
            full / (iters as u32),
            tail / (iters as u32),
        );
        assert!(
            full < std::time::Duration::from_secs(5),
            "full scan too slow: {full:?}"
        );
        assert!(
            tail < std::time::Duration::from_secs(5),
            "tail scan too slow: {tail:?}"
        );
    }

    #[test]
    fn mute_expires_without_refresh() {
        assert!(!mute_active(None, 1000));
        assert!(mute_active(Some(11_000), 10_999));
        assert!(!mute_active(Some(11_000), 11_000));
    }

    fn state_with_device_type(device_type: Option<u16>) -> SharedState {
        let mut s = SharedState {
            device_connected: true,
            device_kind: "flydigi-v1".to_string(),
            ..SharedState::default()
        };
        s.device_info = device_type.map(|t| DeviceInfo {
            device_type: t,
            firmware: 0,
            battery: 0,
            cpu: 0,
            connection: 0,
            sensor: 0,
            mac: [0; 4],
        });
        s
    }

    /// IpcServer on a temporary endpoint — never the real socket/pipe (a
    /// live daemon may own it; bind() removes the socket file). Returns the
    /// server and the directory to clean up (empty path on Windows).
    fn test_ipc_server(
        tag: &str,
        state: SharedState,
        shutdown: Arc<AtomicBool>,
    ) -> (IpcServer, PathBuf) {
        let state = Arc::new(Mutex::new(state));
        #[cfg(unix)]
        let (listener, dir) = {
            let dir = tmp_base(tag);
            let l = UnixListener::bind(dir.join("test.sock")).unwrap();
            l.set_nonblocking(true).unwrap();
            (l, dir)
        };
        #[cfg(windows)]
        let (listener, dir) = {
            let name = format!(
                r"\\.\pipe\flystation-test-{tag}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            );
            (PipeListener::bind_named(&name).unwrap(), PathBuf::new())
        };
        (IpcServer::with_listener(state, shutdown, listener), dir)
    }

    /// Regression (audit 2026-12-18, P2-2): the packed-gyro V1 branch of
    /// SetLedSteady/SetLedStreamlined used to queue the operation without
    /// the general device-op gate — on Windows a Vader 2 (device_type 22)
    /// got `ok` although all config/LED operations must be blocked there.
    #[test]
    fn led_v1_branch_honors_the_device_op_gate() {
        let (server, dir) = test_ipc_server(
            "gate",
            state_with_device_type(Some(22)),
            Arc::new(AtomicBool::new(false)),
        );
        for req in [
            Request::SetLedSteady {
                rgb: [255, 0, 0],
                brightness: Some(80),
            },
            Request::SetLedStreamlined {
                speed: 50,
                brightness: None,
            },
        ] {
            let resp = server.dispatch(req);
            if cfg!(target_os = "windows") {
                assert!(
                    !resp.ok,
                    "Windows: LED-операция должна быть запрещена гейтом"
                );
                assert!(resp.error.unwrap_or_default().contains("Windows"));
                assert!(server.state.lock().unwrap().pending_device_op.is_none());
            } else {
                assert!(resp.ok, "Linux: Vader 2 LED разрешён: {:?}", resp.error);
                assert!(server.state.lock().unwrap().pending_device_op.is_some());
                // Free the slot for the next request in the loop.
                server.state.lock().unwrap().pending_device_op = None;
            }
        }
        std::fs::remove_dir_all(&dir).ok();
        // A disconnected device is blocked on every OS: the V1 branch must
        // not bypass the connected-device gate either.
        let mut off = state_with_device_type(Some(22));
        off.device_connected = false;
        let (server, dir) = test_ipc_server("gate-off", off, Arc::new(AtomicBool::new(false)));
        let resp = server.dispatch(Request::SetLedSteady {
            rgb: [1, 2, 3],
            brightness: None,
        });
        assert!(!resp.ok, "отключённое устройство: V1-ветка не обходит гейт");
        assert!(server.state.lock().unwrap().pending_device_op.is_none());
        std::fs::remove_dir_all(&dir).ok();
    }

    /// Regression (audit 2026-12-18, P2-7): Request::Shutdown sets the
    /// daemon-wide flag the session loops watch — the graceful stop path
    /// for a console-less Windows daemon (UI button / CLI stop).
    #[test]
    fn shutdown_request_sets_the_flag() {
        let shutdown = Arc::new(AtomicBool::new(false));
        let (server, dir) = test_ipc_server("shutdown", SharedState::default(), shutdown.clone());
        let resp = server.dispatch(Request::Shutdown);
        assert!(resp.ok, "Shutdown должен отвечать ok: {:?}", resp.error);
        assert!(shutdown.load(Ordering::SeqCst));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn select_device_pins_and_bumps_selection_seq() {
        let (server, dir) = test_ipc_server(
            "select-dev",
            SharedState::default(),
            Arc::new(AtomicBool::new(false)),
        );
        let resp = server.dispatch(Request::SelectDevice {
            id: Some("/dev/hidraw5".into()),
        });
        assert!(resp.ok);
        let s = server.state.lock().unwrap();
        assert_eq!(s.selected_device.as_deref(), Some("/dev/hidraw5"));
        assert_eq!(s.device_selection_seq, 1, "смена выбора сигналит сессии");
        drop(s);
        // Same selection again: no-op, seq unchanged.
        let _ = server.dispatch(Request::SelectDevice {
            id: Some("/dev/hidraw5".into()),
        });
        assert_eq!(server.state.lock().unwrap().device_selection_seq, 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn select_device_pinning_active_pad_does_not_restart() {
        let state = SharedState {
            device_path: Some("/dev/hidraw3".into()),
            ..SharedState::default()
        };
        let (server, dir) =
            test_ipc_server("select-active", state, Arc::new(AtomicBool::new(false)));
        // Selecting the already-active pad pins it without bumping the seq.
        let _ = server.dispatch(Request::SelectDevice {
            id: Some("/dev/hidraw3".into()),
        });
        let s = server.state.lock().unwrap();
        assert_eq!(s.selected_device.as_deref(), Some("/dev/hidraw3"));
        assert_eq!(
            s.device_selection_seq, 0,
            "пин активного пада не рестартит сессию"
        );
        drop(s);
        // Selecting a different pad bumps the seq (session must exit).
        let _ = server.dispatch(Request::SelectDevice {
            id: Some("/dev/hidraw9".into()),
        });
        assert_eq!(server.state.lock().unwrap().device_selection_seq, 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn select_device_auto_clears_selection() {
        let state = SharedState {
            selected_device: Some("/dev/hidraw3".into()),
            ..SharedState::default()
        };
        let (server, dir) = test_ipc_server("select-auto", state, Arc::new(AtomicBool::new(false)));
        let _ = server.dispatch(Request::SelectDevice { id: None });
        let s = server.state.lock().unwrap();
        assert!(s.selected_device.is_none());
        assert_eq!(s.device_selection_seq, 1);
        drop(s);
        // Auto when already auto: no-op.
        let _ = server.dispatch(Request::SelectDevice { id: None });
        assert_eq!(server.state.lock().unwrap().device_selection_seq, 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    #[cfg(not(target_os = "windows"))]
    fn sleep_gate_allows_only_vader4_pro() {
        // Vader 4 Pro (device_type 85/91/105) — allowed; Vader 2 / Apex 4 /
        // Vader 3 Pro / unknown — refused, since only f4's status layout
        // (raw[5]) is hardware-verified.
        for t in [Some(85u16), Some(91), Some(105)] {
            assert!(
                device_op_sleep_gate_error(&state_with_device_type(t)).is_none(),
                "device_type={t:?} должен разрешать таймер сна"
            );
        }
        for t in [
            Some(22u16),
            Some(20),
            Some(21),
            Some(23),
            Some(84),
            Some(80),
            Some(81),
            Some(28),
            None,
        ] {
            let err = device_op_sleep_gate_error(&state_with_device_type(t));
            assert!(
                err.is_some(),
                "device_type={t:?} должен блокировать таймер сна"
            );
        }
        let mut off = state_with_device_type(Some(85));
        off.device_connected = false;
        assert!(device_op_sleep_gate_error(&off).is_some());
        let mut xi = state_with_device_type(Some(85));
        xi.device_kind = "xinput".to_string();
        assert!(device_op_sleep_gate_error(&xi).is_some());
    }

    #[test]
    #[cfg(not(target_os = "windows"))]
    fn sleep_requests_validate_gate_and_queue_one_op() {
        let (server, dir) = test_ipc_server(
            "sleep-queue",
            state_with_device_type(Some(85)),
            Arc::new(AtomicBool::new(false)),
        );
        // Invalid minutes are rejected before touching the queue.
        for bad in [31u8, 59, 61, 120, 179, 181, 255] {
            let resp = server.dispatch(Request::SetSleepTimeout { minutes: bad });
            assert!(!resp.ok, "minutes={bad} must be rejected");
            assert!(server.state.lock().unwrap().pending_device_op.is_none());
        }
        // Any minute in the 0..=30 slider range is accepted.
        for good in [0u8, 7, 30] {
            let resp = server.dispatch(Request::SetSleepTimeout { minutes: good });
            assert!(resp.ok, "minutes={good}: {:?}", resp.error);
            match server.state.lock().unwrap().pending_device_op.take() {
                Some(DeviceConfigOp::SetSleep { minutes }) => assert_eq!(minutes, good),
                other => panic!("ожидался SetSleep({good}), получено {other:?}"),
            }
        }
        // A valid set is queued as SetSleep and clears the cached value.
        {
            let mut s = server.state.lock().unwrap();
            s.sleep_timeout_minutes = Some(180);
        }
        let resp = server.dispatch(Request::SetSleepTimeout { minutes: 15 });
        assert!(resp.ok, "{:?}", resp.error);
        {
            let mut s = server.state.lock().unwrap();
            match s.pending_device_op.take() {
                Some(DeviceConfigOp::SetSleep { minutes }) => assert_eq!(minutes, 15),
                other => panic!("ожидался SetSleep, получено {other:?}"),
            }
            assert_eq!(s.sleep_timeout_minutes, None);
        }
        // Get with cached value answers directly without queueing.
        {
            let mut s = server.state.lock().unwrap();
            s.sleep_timeout_minutes = Some(60);
        }
        let resp = server.dispatch(Request::GetSleepTimeout { force: false });
        assert!(resp.ok);
        assert_eq!(resp.sleep_timeout_minutes, Some(60));
        assert!(server.state.lock().unwrap().pending_device_op.is_none());
        // Cache miss queues exactly one ReadSleep and answers "читается…".
        let resp = server.dispatch(Request::GetSleepTimeout { force: true });
        assert!(!resp.ok);
        assert!(resp
            .error
            .unwrap_or_default()
            .contains("читается из устройства"));
        assert!(matches!(
            server.state.lock().unwrap().pending_device_op,
            Some(DeviceConfigOp::ReadSleep)
        ));
        let resp = server.dispatch(Request::GetSleepTimeout { force: false });
        assert!(!resp.ok);
        assert!(resp
            .error
            .unwrap_or_default()
            .contains("читается из устройства"));
        // Gate: another model gets an error and nothing is queued.
        let (server2, dir2) = test_ipc_server(
            "sleep-gate",
            state_with_device_type(Some(22)),
            Arc::new(AtomicBool::new(false)),
        );
        for req in [
            Request::GetSleepTimeout { force: true },
            Request::SetSleepTimeout { minutes: 15 },
        ] {
            let resp = server2.dispatch(req);
            assert!(!resp.ok);
            assert!(server2.state.lock().unwrap().pending_device_op.is_none());
        }
        std::fs::remove_dir_all(&dir).ok();
        std::fs::remove_dir_all(&dir2).ok();
    }

    #[test]
    #[cfg(not(target_os = "windows"))]
    fn config_write_gate_blocks_new_models_and_unknown_model() {
        // Vader 4 Pro and unknown V1 devices: writes allowed
        // (previous behavior).
        assert!(device_op_write_gate_error(&state_with_device_type(Some(85))).is_none());
        assert!(device_op_write_gate_error(&state_with_device_type(Some(105))).is_none());
        assert!(device_op_write_gate_error(&state_with_device_type(Some(28))).is_none());
        // Apex 4 and Vader 3 Pro: config layout not verified — reads only.
        for t in [84u16, 80, 81] {
            let s = state_with_device_type(Some(t));
            assert!(
                device_op_write_gate_error(&s).is_some(),
                "device_type={t} должен блокировать запись"
            );
            assert!(
                device_op_gate_error(&s).is_none(),
                "device_type={t}: чтение должно оставаться доступным"
            );
        }
        // Vader 2 / 2 Pro: writes allowed — the full blob with read-back
        // was verified on hardware via the LED patch (2026-12-13).
        for t in [22u16, 20, 21, 23] {
            let s = state_with_device_type(Some(t));
            assert!(
                device_op_write_gate_error(&s).is_none(),
                "device_type={t}: запись должна быть разрешена"
            );
        }
        // Until a device info response arrives, writes are forbidden (we don't guess the model).
        let s = state_with_device_type(None);
        assert!(device_op_write_gate_error(&s).is_some());
        assert!(device_op_gate_error(&s).is_none());
        // Non-V1 and disconnected devices are already blocked by the common gate.
        let mut x = state_with_device_type(Some(85));
        x.device_kind = "xinput".to_string();
        assert!(device_op_write_gate_error(&x).is_some());
        assert!(device_op_gate_error(&x).is_some());
        let mut off = state_with_device_type(Some(85));
        off.device_connected = false;
        assert!(device_op_write_gate_error(&off).is_some());
    }

    /// Windows safety rule: every config/LED operation is blocked until the
    /// write path is verified on real hardware there — even for models whose
    /// Linux layout is confirmed.
    #[test]
    #[cfg(target_os = "windows")]
    fn windows_blocks_all_config_operations() {
        for t in [Some(85u16), Some(22), Some(84), None] {
            let s = state_with_device_type(t);
            assert!(device_op_gate_error(&s).is_some());
            assert!(device_op_write_gate_error(&s).is_some());
            assert!(device_op_sleep_gate_error(&s).is_some());
        }
    }

    #[test]
    fn resolve_profile_rumble_injects_library_patterns() {
        use input_engine::rumble::{
            RumbleBinding, RumbleMode, RumblePattern, RumblePatternLibrary, RumbleStep,
        };
        let recoil = RumblePattern {
            name: "recoil".into(),
            steps: vec![RumbleStep::Rumble {
                left: 200,
                right: 200,
                left_trigger: 0,
                right_trigger: 0,
                duration_ms: 60,
            }],
            looped: true,
            description: None,
        };
        // The profile references a pattern but does not embed it.
        let mut p = input_engine::profile::Profile::default();
        p.layers[0].rumble.insert(
            "RB".into(),
            RumbleBinding {
                pattern: "recoil".into(),
                mode: RumbleMode::WhileHeld,
            },
        );
        assert!(p.validate().is_err(), "без библиотеки ссылка не разрешена");
        let mut lib = RumblePatternLibrary::default();
        lib.upsert(recoil.clone());
        resolve_profile_rumble_with(&mut p, &lib);
        assert_eq!(p.rumble_patterns.len(), 1);
        assert!(p.validate().is_ok());
        // Repeated resolution does not duplicate.
        resolve_profile_rumble_with(&mut p, &lib);
        assert_eq!(p.rumble_patterns.len(), 1);
        // An embedded pattern overrides the library one.
        let mut p2 = input_engine::profile::Profile::default();
        p2.rumble_patterns.push(RumblePattern {
            name: "recoil".into(),
            steps: vec![RumbleStep::Pause { ms: 10 }],
            looped: false,
            description: None,
        });
        p2.layers[0].rumble.insert(
            "RB".into(),
            RumbleBinding {
                pattern: "recoil".into(),
                mode: RumbleMode::Toggle,
            },
        );
        resolve_profile_rumble_with(&mut p2, &lib);
        assert_eq!(p2.rumble_patterns.len(), 1, "встроенный не дублируется");
        assert!(
            !p2.rumble_patterns[0].looped,
            "встроенный перекрыл библиотеку"
        );
    }
}
