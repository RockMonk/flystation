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
    list_profiles_in, load_rumble_library, load_rumble_library_at, load_rumble_library_at_result,
    load_slot_profile, profile_file_path, profile_file_path_in, profiles_dir, read_profile_toml,
    read_profile_toml_in, resolve_profile_rumble, resolve_profile_rumble_with, resolve_slot_path,
    rumble_library_path, save_profile_toml, save_profile_toml_in, save_rumble_library,
    save_rumble_library_to, wall_ms, write_file_atomic,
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
mod tests;
