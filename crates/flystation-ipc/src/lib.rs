//! Shared FlyStation IPC contract: the daemon, CLI and UI use the same types,
//! socket/lock paths and message format.
//!
//! The Linux transport is a Unix socket in XDG_RUNTIME_DIR, the Windows
//! transport is a per-user named pipe (`pipe` module); messages are
//! newline-delimited JSON: one request per connection, one response.

use input_engine::gyro::GyroSettings;
use input_engine::profile::Profile;
use input_engine::rumble::RumblePattern;
use input_engine::stick_mouse::{MouseToStickSettings, StickToMouseSettings};
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;
#[cfg(any(unix, windows))]
use std::time::Instant;

#[cfg(any(unix, windows))]
use std::io::{BufRead, BufReader};
#[cfg(unix)]
use std::os::unix::io::AsRawFd;
#[cfg(unix)]
use std::os::unix::net::UnixStream;

#[cfg(windows)]
pub mod pipe;

pub const PROTOCOL_VERSION: u16 = 1;
/// Maximum size of a single IPC request in bytes (P1): a shared limit
/// for the daemon (read_line_capped) and clients (checked before sending),
/// so both sides do not diverge in the numbers.
pub const MAX_REQUEST_BYTES: usize = 256 * 1024;
/// Maximum size of a single IPC response in bytes (audit 2026-12-10):
/// the client reads the response with this cap instead of an unbounded `read_line` —
/// a stream without a newline from a broken/spoofed daemon does not grow memory.
pub const MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
pub const SOCKET_FILE_NAME: &str = "flystation.sock";
pub const LOCK_FILE_NAME: &str = "flystation.lock";

/// Directory of the current user's runtime files.
pub fn runtime_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR") {
        if !dir.is_empty() {
            return PathBuf::from(dir);
        }
    }
    if let Some(dir) = dirs::runtime_dir() {
        return dir;
    }
    // Audit 2026-12-10: without XDG_RUNTIME_DIR there used to be a predictable path
    // directly in the shared /tmp. Now it is a per-uid temp subdirectory (the daemon
    // creates it with mode 0700, see IpcServer::bind).
    #[cfg(unix)]
    {
        // SAFETY: `getuid` takes no arguments and has no preconditions.
        let uid = unsafe { libc::getuid() };
        fallback_runtime_dir(std::env::temp_dir(), uid)
    }
    #[cfg(not(unix))]
    {
        std::env::temp_dir()
    }
}

#[allow(dead_code)] // on non-unix used only by a test
fn fallback_runtime_dir(temp: PathBuf, uid: u32) -> PathBuf {
    temp.join(format!("flystation-{uid}"))
}

/// Atomic text-file write shared by daemon and UI: temp file in the same
/// directory → fsync → rename → fsync of the directory. A crash mid-write
/// leaves the previous contents, not a truncated file.
pub fn write_file_atomic(path: &Path, contents: &str) -> io::Result<()> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(dir)?;
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file.toml".to_string());
    let tmp = dir.join(format!(".{file_name}.tmp-{}", std::process::id()));
    let result = (|| -> io::Result<()> {
        let mut f = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&tmp)?;
        f.write_all(contents.as_bytes())?;
        f.sync_all()?;
        fs::rename(&tmp, path)?;
        if let Ok(d) = File::open(dir) {
            let _ = d.sync_all();
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

pub fn socket_path() -> PathBuf {
    runtime_dir().join(SOCKET_FILE_NAME)
}

pub fn lock_path() -> PathBuf {
    runtime_dir().join(LOCK_FILE_NAME)
}

/// Per-user state directory for logs. On Linux this is XDG_STATE_HOME
/// (dirs::state_dir); on Windows dirs::state_dir() is None, so use
/// %LOCALAPPDATA% (dirs::data_local_dir) instead of falling back to the CWD.
pub fn state_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        dirs::data_local_dir()
    }
    #[cfg(not(windows))]
    {
        dirs::state_dir()
    }
}

/// Daemon log directory shared by the daemon, CLI `logs` and the UI log view,
/// so all three always agree on where the logs live.
pub fn log_dir() -> Option<PathBuf> {
    state_dir().map(|dir| dir.join("flystation").join("logs"))
}

/// Allowed host polling rates of the gamepad by the daemon (Hz); 0 means auto
/// (the device stream's native rate). Flydigi itself does not change its
/// stream rate: the daemon imposes the limit by decimating the stream.
pub const POLLING_RATES_HZ: [u16; 4] = [125, 250, 500, 1000];

/// Whether the requested polling rate is valid (0 = auto is allowed).
pub fn polling_rate_valid(hz: u16) -> bool {
    hz == 0 || POLLING_RATES_HZ.contains(&hz)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    Ping,
    Status,
    /// Composite read: status + device_info + live_state + active profile
    /// in a single round-trip (UI snapshot). Fields that are unavailable
    /// are returned as None rather than failing the whole request.
    Snapshot,
    DeviceInfo,
    Rumble {
        left: u8,
        right: u8,
        left_trigger: u8,
        right_trigger: u8,
        duration_ms: u64,
    },
    /// List of profiles known to the daemon (names without the .toml extension).
    ListProfiles,
    /// Apply a profile: the full TOML text; the daemon validates it itself
    /// via input-engine and puts it in pending for hot-swapping in the session.
    /// `stem` is the source file name (without .toml) when known, so the daemon
    /// can report the active profile by its unambiguous file identity rather
    /// than by name (two files may share a name). None for an unsaved draft.
    ApplyProfile {
        toml: String,
        #[serde(default)]
        stem: Option<String>,
    },
    /// Name of the active profile.
    CurrentProfile,
    /// Gyro/mouse settings of the active profile.
    GetMotionSettings,
    /// Replace the gyro/mouse settings of the active profile: the daemon validates,
    /// saves the TOML and applies on the fly via a pending profile.
    SetMotionSettings {
        settings: MotionSettings,
    },
    /// The daemon's full active profile: name and TOML text. Needed by the UI as
    /// the source for the DraftConfig of the phase 6.2-6.4 editors.
    GetProfile,
    /// The latest live pad state from the daemon's session (buttons, sticks,
    /// triggers, gyro, active layer). For UI visualization only:
    /// polled at 10-20 Hz, no remap logic runs on this data.
    GetLiveState,
    /// Save a profile to a file in the profiles directory WITHOUT applying it:
    /// the daemon validates the TOML and writes it; the active profile does not change.
    /// Applying is a separate ApplyProfile request.
    SaveProfile {
        toml: String,
    },
    /// A profile by file name (stem from ListProfiles) from the profiles
    /// directory: the daemon reads the TOML, parses and validates it and returns
    /// the profile name and TOML text. Needed by the UI to apply, duplicate
    /// and export profiles from the list.
    GetNamedProfile {
        name: String,
    },
    /// Delete a profile by file name (stem from ListProfiles). The daemon
    /// refuses to delete the active profile.
    DeleteProfile {
        name: String,
    },
    /// The device's current LED config: the daemon queues the read operation
    /// in the session (config_id = 0, as in the phase 5 CLI) and returns
    /// the last read state in Response::led_summary.
    /// force=true — re-read from the device, clearing the cache.
    GetLedConfig {
        force: bool,
    },
    /// The device's main config blob (read-only): version,
    /// curves, motors and motion in a single summary in device_summary.
    /// force=true — re-read from the device, clearing the cache.
    GetDeviceConfig {
        force: bool,
    },
    /// DInput auto-sleep timeout of the controller (minutes; 0 = never).
    /// The daemon queues a hardware-function status read in the session and
    /// answers with the cached value in `Response::sleep_timeout_minutes`
    /// (or "таймер сна читается из устройства…" while the read is in flight).
    /// force=true — re-read from the device, clearing the cache.
    GetSleepTimeout {
        force: bool,
    },
    /// Set the controller's DInput auto-sleep timeout (minutes: 0=never,
    /// 0..=30 from the UI slider; official presets 60 and 180 are also
    /// accepted). Writing uses the daemon session safety model:
    /// backup of the old value → intent journal → write → read-back → rollback.
    SetSleepTimeout {
        minutes: u8,
    },
    /// LED steady single color: writing in the daemon's session using
    /// the phase 5 safety model (backup → write → read-back → rollback).
    SetLedSteady {
        rgb: [u8; 3],
        brightness: Option<u8>,
    },
    /// LED streamlined: speed 0..=100, writing uses the same safety model.
    SetLedStreamlined {
        speed: u8,
        brightness: Option<u8>,
    },
    /// The device's raw config blob (LED or main) through the daemon's
    /// session: the daemon queues the read, the raw blob is returned
    /// in `Response::device_blob`. force=true — re-read from the device
    /// bypassing the cache. Needed by the CLI for reading/writing through the daemon
    /// (direct CLI writing was removed in audit 2026-12-10, stage 2).
    GetDeviceBlob {
        led: bool,
        force: bool,
    },
    /// Write a raw config blob through the daemon's session using the full
    /// safety model (backup → write → read-back → rollback, intent
    /// journal). An ok response means the operation was queued; the client
    /// polls GetLedConfig/GetDeviceConfig for the outcome.
    SetDeviceBlob {
        led: bool,
        blob: Vec<u8>,
    },
    /// Button events from the session's ring buffer (macro recording):
    /// all events with seq > since_seq, in order of occurrence.
    /// since_seq = 0 — the whole buffer (the UI trims history by timestamp).
    GetInputEvents {
        since_seq: u64,
    },
    /// Mute the engine's output to virtual devices (while recording a macro,
    /// presses must not reach the system). The daemon lifts the mute itself
    /// after 10 s without renewal — protection against a UI crash.
    SetOutputMute {
        muted: bool,
    },
    /// Set the daemon's host polling rate for the gamepad (Hz):
    /// 0 means auto (native stream), otherwise one of POLLING_RATES_HZ.
    /// Applied by the Flydigi V1 (hidraw) and XInput (evdev) sessions:
    /// the daemon loop is paced to the given rate. For Switch Pro
    /// the value is stored, but the stream is not decimated.
    ///
    /// Host-side decimation ONLY: this never changes the device's own
    /// report rate — Flydigi has no vendor command or config field for it
    /// (the rate is fixed by firmware/connection: Vader 2 ~100 Hz DInput /
    /// ~200 Hz XInput, V4P ~1000 Hz dongle / ~500 Hz USB). A target above
    /// the native stream rate is a no-op; in `native` output mode the
    /// setting does not affect the game's input at all.
    SetPollingRate {
        hz: u16,
    },
    /// Global rumble pattern library: return the list.
    ListRumblePatterns,
    /// Save/update a pattern in the global library (upsert by name).
    SaveRumblePattern {
        pattern: RumblePattern,
    },
    /// Delete a pattern from the global library by name.
    DeleteRumblePattern {
        name: String,
    },
    /// Rumble pattern preview: the player runs until StopRumblePreview
    /// (looped) or until completion (once). Events go to the mixer.
    TestRumblePattern {
        steps: Vec<input_engine::rumble::RumbleStep>,
        looped: bool,
    },
    /// Stop the rumble pattern preview.
    StopRumblePreview,
    /// Multi-gamepad (Phase 2, user request 2026-12-20): list every connected
    /// pad the daemon can configure, with the active one marked. One pad is
    /// active at a time; the rest are idle. The UI shows a switcher from this.
    ListDevices,
    /// Choose which connected pad is the active/configured one. `id` is the
    /// pad's device path (as returned by ListDevices); `None` means automatic
    /// selection (the historical priority: V1 > Switch > XInput > Sony).
    /// Selecting a different pad tears down the current session and starts the
    /// chosen one; selecting the already-active pad is a no-op.
    SelectDevice {
        id: Option<String>,
    },
    /// Graceful daemon shutdown (audit 2026-12-18, P2-7): the daemon sets
    /// its shutdown flag, the session loop exits and Drop releases the
    /// resources (HidHide visibility restored, virtual pads removed, motors
    /// stopped). Without it a console-less Windows daemon could only be
    /// killed via Task Manager, leaving HidHide leftovers. Protected by the
    /// same same-user IPC gate as every other request.
    Shutdown,
}

/// Motion settings of the active profile: gyro, stick→mouse and mouse→stick.
/// The fields are the same types as in the input-engine profile model, so a roundtrip
/// through the profile TOML loses no values.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MotionSettings {
    pub gyro: GyroSettings,
    pub stick_to_mouse: StickToMouseSettings,
    pub mouse_to_stick: MouseToStickSettings,
}

impl From<&Profile> for MotionSettings {
    fn from(profile: &Profile) -> Self {
        Self {
            gyro: profile.gyro.clone(),
            stick_to_mouse: profile.stick_to_mouse,
            mouse_to_stick: profile.mouse_to_stick,
        }
    }
}

impl MotionSettings {
    /// Range validation — the same as when loading a profile.
    pub fn validate(&self) -> Result<(), String> {
        if !self.gyro.is_valid() {
            return Err("невалидные настройки gyro".into());
        }
        if !self.stick_to_mouse.is_valid() {
            return Err("невалидные настройки stick_to_mouse".into());
        }
        if !self.mouse_to_stick.is_valid() {
            return Err("невалидные настройки mouse_to_stick".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonStatus {
    pub protocol_version: u16,
    pub daemon_version: String,
    pub pid: u32,
    pub uptime_ms: u64,
    pub device_connected: bool,
    pub device_path: Option<String>,
    /// Type of the connected device: "flydigi-v1" or "xinput".
    /// An empty string means no device connected or an old daemon.
    #[serde(default)]
    pub device_kind: String,
    pub frames_hz: u64,
    /// The configured host polling rate (Hz); 0 means auto.
    #[serde(default)]
    pub polling_rate_hz: u16,
    /// Applied output standard of the live profile ("xinput" /
    /// "switch-pro" / "native"); empty when no device session is running
    /// or the daemon predates this field. This is the daemon-side truth,
    /// unlike the UI draft selector (user request 2026-12-20).
    #[serde(default)]
    pub output_device: String,
    /// Whether a virtual output pad currently exists in the session.
    #[serde(default)]
    pub virtual_pad_present: bool,
    /// Last virtual-pad creation error (e.g. /dev/uhid unavailable, or
    /// ViGEmBus not installed): the session keeps the previous output and
    /// retries, but the failure is visible here instead of silent.
    #[serde(default)]
    pub output_error: Option<String>,
    pub latency_p50_us: u64,
    pub latency_p95_us: u64,
    pub latency_max_us: u64,
}

/// Live pad state for the UI input monitor. Buttons are named from
/// input_engine::engine::ALL_BUTTONS (A, B, M1, LT, etc.), without making
/// the IPC crate depend on flydigi-proto's bitflags.
/// The open radial menu (Phase 4b) for the UI overlay: menu name,
/// sector labels in order and the selected sector (None — the stick
/// is in the deadzone). A None in LiveState means the menu is closed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RadialLive {
    pub name: String,
    pub labels: Vec<String>,
    pub selected: Option<usize>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LiveState {
    pub buttons: Vec<String>,
    pub hat: String,
    pub lx: i16,
    pub ly: i16,
    pub rx: i16,
    pub ry: i16,
    pub lt: u8,
    pub rt: u8,
    pub gyro: [f32; 3],
    pub accel: [f32; 3],
    pub battery: Option<u8>,
    pub active_layer: String,
    pub timestamp_ms: u64,
    /// The open radial menu; absent in old daemons.
    #[serde(default)]
    pub radial_menu: Option<RadialLive>,
}

/// Snapshot of the analog axes for macro recording (sticks/triggers).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnalogSample {
    pub lx: i16,
    pub ly: i16,
    pub rx: i16,
    pub ry: i16,
    pub lt: u8,
    pub rt: u8,
}

/// An input event from the daemon's session for macro recording: a button transition
/// (button/pressed) or an analog snapshot (analog, button empty).
/// seq increases monotonically within the daemon process; timestamp_ms is
/// the daemon's wall clock (SystemTime), as in LiveState.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputEvent {
    pub seq: u64,
    pub timestamp_ms: u64,
    pub button: String,
    pub pressed: bool,
    /// Some — an analog snapshot; None — a button transition.
    #[serde(default)]
    pub analog: Option<AnalogSample>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub device_type: u16,
    pub firmware: u16,
    pub battery: u8,
    pub cpu: u8,
    pub connection: u8,
    pub sensor: u8,
    pub mac: [u8; 4],
}

/// Profile summary for the UI list: file stem, name from the TOML and gamepad
/// type (`Profile.device`), so the UI can forbid applying a profile
/// created for a different gamepad and show its layout
/// in view-only mode.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileSummary {
    pub stem: String,
    pub name: String,
    pub device: String,
}

/// One connected gamepad the daemon can configure (Phase 2, user request
/// 2026-12-20). `id` is the device path the session opens — the stable handle
/// for SelectDevice while the pad stays connected. `kind` is the connected-kind
/// string used by profiles/capabilities (flydigi-v1 / xinput / switch-pro /
/// dualshock4 / dualsense / dualsense-edge). `active` marks the one pad currently
/// being configured; the others are idle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceSummary {
    pub id: String,
    pub kind: String,
    /// Human label (model/product name) for the switcher.
    pub label: String,
    pub vid: u16,
    pub pid: u16,
    #[serde(default)]
    pub active: bool,
}

/// Machine-readable category of a failed request. The human-readable
/// `error` string stays for display; clients may branch on this code
/// (e.g. retry on `device_unavailable`, surface `validation` inline).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IpcErrorCode {
    Validation,
    NotFound,
    DeviceUnavailable,
    Gate,
    Timeout,
    Io,
    Internal,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Response {
    pub ok: bool,
    pub error: Option<String>,
    #[serde(default)]
    pub error_code: Option<IpcErrorCode>,
    pub status: Option<DaemonStatus>,
    pub device_info: Option<DeviceInfo>,
    #[serde(default)]
    pub profiles: Option<Vec<String>>,
    #[serde(default)]
    pub profile_summaries: Option<Vec<ProfileSummary>>,
    /// Connected pads for the multi-gamepad switcher (ListDevices). None for
    /// old daemons without multi-gamepad support.
    #[serde(default)]
    pub devices: Option<Vec<DeviceSummary>>,
    /// The pad id the daemon is pinned to (SelectDevice), None = automatic.
    #[serde(default)]
    pub selected_device: Option<String>,
    #[serde(default)]
    pub profile_name: Option<String>,
    /// File stem (without .toml) of the active/returned profile, when known.
    /// The unambiguous identity used by the UI to mark the active profile in
    /// the list (names can collide between files). None for old daemons.
    #[serde(default)]
    pub profile_stem: Option<String>,
    #[serde(default)]
    pub motion_settings: Option<MotionSettings>,
    #[serde(default)]
    pub profile_toml: Option<String>,
    #[serde(default)]
    pub live_state: Option<LiveState>,
    /// Human-readable summary of the LED config from the daemon's session.
    #[serde(default)]
    pub led_summary: Option<String>,
    /// Human-readable summary of the device's main config.
    #[serde(default)]
    pub device_summary: Option<String>,
    /// DInput auto-sleep timeout in minutes (0 = never), GetSleepTimeout.
    #[serde(default)]
    pub sleep_timeout_minutes: Option<u8>,
    /// Button events for macro recording (GetInputEvents).
    #[serde(default)]
    pub input_events: Option<Vec<InputEvent>>,
    /// The device's raw config blob (GetDeviceBlob, audit stage 2).
    #[serde(default)]
    pub device_blob: Option<Vec<u8>>,
    /// Global rumble pattern library (ListRumblePatterns).
    #[serde(default)]
    pub rumble_patterns: Option<Vec<RumblePattern>>,
}

impl Response {
    pub fn status(status: DaemonStatus) -> Self {
        Self {
            status: Some(status),
            ..Self::ok()
        }
    }

    pub fn device_info(info: DeviceInfo) -> Self {
        Self {
            device_info: Some(info),
            ..Self::ok()
        }
    }

    pub fn profile_summaries(summaries: Vec<ProfileSummary>) -> Self {
        Self {
            profile_summaries: Some(summaries),
            ..Self::ok()
        }
    }

    pub fn profiles(profiles: Vec<String>) -> Self {
        Self {
            profiles: Some(profiles),
            ..Self::ok()
        }
    }

    pub fn rumble_patterns(patterns: Vec<RumblePattern>) -> Self {
        Self {
            rumble_patterns: Some(patterns),
            ..Self::ok()
        }
    }

    pub fn profile_name(name: String) -> Self {
        Self {
            profile_name: Some(name),
            ..Self::ok()
        }
    }

    pub fn motion_settings(settings: MotionSettings) -> Self {
        Self {
            motion_settings: Some(settings),
            ..Self::ok()
        }
    }

    pub fn profile(name: String, toml: String) -> Self {
        Self {
            profile_name: Some(name),
            profile_toml: Some(toml),
            ..Self::ok()
        }
    }

    /// Like `profile`, but also reports the source file stem (active identity).
    pub fn profile_with_stem(name: String, toml: String, stem: Option<String>) -> Self {
        Self {
            profile_stem: stem,
            ..Self::profile(name, toml)
        }
    }

    /// Like `profile_name`, but also reports the active file stem.
    pub fn profile_name_with_stem(name: String, stem: Option<String>) -> Self {
        Self {
            profile_stem: stem,
            ..Self::profile_name(name)
        }
    }

    pub fn live_state(state: LiveState) -> Self {
        Self {
            live_state: Some(state),
            ..Self::ok()
        }
    }

    pub fn led_summary(summary: String) -> Self {
        Self {
            led_summary: Some(summary),
            ..Self::ok()
        }
    }

    pub fn device_summary(summary: String) -> Self {
        Self {
            device_summary: Some(summary),
            ..Self::ok()
        }
    }

    pub fn sleep_timeout(minutes: u8) -> Self {
        Self {
            sleep_timeout_minutes: Some(minutes),
            ..Self::ok()
        }
    }

    pub fn input_events(events: Vec<InputEvent>) -> Self {
        Self {
            input_events: Some(events),
            ..Self::ok()
        }
    }

    pub fn device_blob(blob: Vec<u8>) -> Self {
        Self {
            device_blob: Some(blob),
            ..Self::ok()
        }
    }

    /// The all-empty ok response: the base every constructor spreads from
    /// (audit 2026-12-18, P3-14 — was 15 copies of the 16 fields).
    pub fn ok() -> Self {
        Self {
            ok: true,
            error: None,
            error_code: None,
            status: None,
            device_info: None,
            profiles: None,
            profile_summaries: None,
            devices: None,
            selected_device: None,
            profile_name: None,
            profile_stem: None,
            motion_settings: None,
            profile_toml: None,
            live_state: None,
            led_summary: None,
            device_summary: None,
            sleep_timeout_minutes: None,
            input_events: None,
            device_blob: None,
            rumble_patterns: None,
        }
    }

    /// ListDevices response: the connected pads and the pinned selection.
    pub fn devices(devices: Vec<DeviceSummary>, selected_device: Option<String>) -> Self {
        Self {
            devices: Some(devices),
            selected_device,
            ..Self::ok()
        }
    }

    pub fn error(message: impl Into<String>) -> Self {
        Self::error_with(IpcErrorCode::Internal, message)
    }

    pub fn error_with(code: IpcErrorCode, message: impl Into<String>) -> Self {
        Self {
            ok: false,
            error: Some(message.into()),
            error_code: Some(code),
            ..Self::ok()
        }
    }

    pub fn validation_error(message: impl Into<String>) -> Self {
        Self::error_with(IpcErrorCode::Validation, message)
    }

    pub fn not_found_error(message: impl Into<String>) -> Self {
        Self::error_with(IpcErrorCode::NotFound, message)
    }

    pub fn device_error(message: impl Into<String>) -> Self {
        Self::error_with(IpcErrorCode::DeviceUnavailable, message)
    }

    /// Snapshot response: status plus whichever of device_info,
    /// live_state and the active profile are currently known.
    pub fn snapshot(
        status: DaemonStatus,
        device_info: Option<DeviceInfo>,
        live_state: Option<LiveState>,
        profile_name: Option<String>,
        profile_stem: Option<String>,
    ) -> Self {
        Self {
            status: Some(status),
            device_info,
            live_state,
            profile_name,
            profile_stem,
            ..Self::ok()
        }
    }
}

pub fn encode_request(request: &Request) -> Result<String, serde_json::Error> {
    let mut line = serde_json::to_string(request)?;
    line.push('\n');
    Ok(line)
}

pub fn decode_request(line: &str) -> Result<Request, serde_json::Error> {
    serde_json::from_str(line.trim())
}

pub fn encode_response(response: &Response) -> Result<String, serde_json::Error> {
    let mut line = serde_json::to_string(response)?;
    line.push('\n');
    Ok(line)
}

pub fn decode_response(line: &str) -> Result<Response, serde_json::Error> {
    serde_json::from_str(line.trim())
}

/// The daemon's single-instance lock. The object must be kept alive for the whole
/// process lifetime: on Unix the lock is released by closing the fd, not by deleting the file.
#[allow(dead_code)]
pub struct SingleInstance {
    file: File,
    path: PathBuf,
}

impl SingleInstance {
    pub fn acquire() -> io::Result<Self> {
        Self::acquire_at(&lock_path())
    }

    pub fn acquire_at(path: &Path) -> io::Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }

        #[cfg(unix)]
        {
            let mut file = OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(false)
                .open(path)?;
            // SAFETY: `file` is a live `File`; its fd is valid for the call.
            let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
            if rc != 0 {
                let err = io::Error::last_os_error();
                if err.raw_os_error() == Some(libc::EWOULDBLOCK) {
                    return Err(io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        format!("flystationd уже запущен (lock: {})", path.display()),
                    ));
                }
                return Err(err);
            }
            file.set_len(0)?;
            writeln!(file, "{}", std::process::id())?;
            Ok(Self {
                file,
                path: path.to_path_buf(),
            })
        }

        #[cfg(windows)]
        {
            // LockFileEx instead of create_new: the OS releases the lock when
            // the process dies, so a crashed daemon does not leave a stale
            // lock file blocking the next start (Unix flock semantics).
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::Foundation::ERROR_LOCK_VIOLATION;
            use windows_sys::Win32::Storage::FileSystem::{
                LockFileEx, LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY,
            };
            use windows_sys::Win32::System::IO::OVERLAPPED;
            let mut file = OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(false)
                .open(path)?;
            // SAFETY: `OVERLAPPED` is plain-old-data; zeroed is the documented
            // initial state for a fresh overlapped operation.
            let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
            // SAFETY: the file handle is open for write; ov is zeroed (offset 0)
            // and lives for the call; one byte at offset 0 is locked.
            let ok = unsafe {
                LockFileEx(
                    file.as_raw_handle(),
                    LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
                    0,
                    1,
                    0,
                    &mut ov,
                )
            };
            if ok == 0 {
                let err = io::Error::last_os_error();
                if err.raw_os_error() == Some(ERROR_LOCK_VIOLATION as i32) {
                    return Err(io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        format!("flystationd уже запущен (lock: {})", path.display()),
                    ));
                }
                return Err(err);
            }
            file.set_len(0)?;
            writeln!(file, "{}", std::process::id())?;
            Ok(Self {
                file,
                path: path.to_path_buf(),
            })
        }

        #[cfg(not(any(unix, windows)))]
        {
            let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
            writeln!(file, "{}", std::process::id())?;
            Ok(Self {
                file,
                path: path.to_path_buf(),
            })
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn lock_file(&self) -> &File {
        &self.file
    }
}

#[cfg(not(any(unix, windows)))]
impl Drop for SingleInstance {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// Synchronous IPC request to the daemon. Used by the CLI and UI.
#[cfg(any(unix, windows))]
pub fn request(request: &Request, timeout: Duration) -> io::Result<Response> {
    request_at(&socket_path(), request, timeout)
}

/// Read a single NDJSON line with a size cap and an overall deadline
/// (audit 2026-12-10): a stream without a newline does not grow the buffer
/// indefinitely, and `deadline` is the budget for the whole message, not each
/// chunk. Shared by the IPC client (this crate) and the daemon server
/// (flystationd ipc.rs) — audit 2026-12-18, P3-8 deduplicated the two copies.
///
/// Returns `Ok(None)` on a clean EOF before any byte (the peer closed without
/// sending), `Ok(Some(line))` for a complete line — or a partial line if EOF
/// arrives mid-message. The client turns `None` into UnexpectedEof; the server
/// treats it as a closed connection.
#[cfg(any(unix, windows))]
pub fn read_line_capped<R: BufRead>(
    reader: &mut R,
    cap: usize,
    deadline: Instant,
) -> io::Result<Option<String>> {
    let mut out: Vec<u8> = Vec::new();
    loop {
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "IPC: общий дедлайн чтения сообщения истёк",
            ));
        }
        let buf = reader.fill_buf()?;
        if buf.is_empty() {
            if out.is_empty() {
                return Ok(None);
            }
            return String::from_utf8(out).map(Some).map_err(|_| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "IPC-сообщение не является валидным UTF-8",
                )
            });
        }
        if let Some(pos) = buf.iter().position(|b| *b == b'\n') {
            if out.len() + pos > cap {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "IPC-сообщение слишком длинное",
                ));
            }
            out.extend_from_slice(&buf[..pos]);
            reader.consume(pos + 1);
            break;
        }
        if out.len() + buf.len() > cap {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "IPC-сообщение слишком длинное",
            ));
        }
        out.extend_from_slice(buf);
        let n = buf.len();
        reader.consume(n);
    }
    String::from_utf8(out).map(Some).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "IPC-сообщение не является валидным UTF-8",
        )
    })
}

#[cfg(unix)]
pub fn request_at(path: &Path, request: &Request, timeout: Duration) -> io::Result<Response> {
    // Encode and check the size first — do not connect for a request that is
    // known to be too large (audit 2026-12-10, P3).
    let payload = encode_request(request).map_err(io::Error::other)?;
    if payload.len() > MAX_REQUEST_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "IPC-запрос превышает лимит {MAX_REQUEST_BYTES} байт ({} байт): профиль слишком большой",
                payload.len()
            ),
        ));
    }
    let mut stream = UnixStream::connect(path)?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    stream.write_all(payload.as_bytes())?;
    let mut reader = BufReader::new(stream);
    let budget = if timeout.is_zero() {
        Duration::from_secs(2)
    } else {
        timeout
    };
    let line = read_line_capped(&mut reader, MAX_RESPONSE_BYTES, Instant::now() + budget)?
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "демон закрыл IPC-соединение без ответа",
            )
        })?;
    decode_response(&line).map_err(io::Error::other)
}

/// Windows transport: the per-user named pipe. `path` is accepted for API
/// compatibility; a `\\.\pipe\...` path is used as an explicit pipe name
/// (tests), anything else maps to the default per-user endpoint.
#[cfg(windows)]
pub fn request_at(path: &Path, request: &Request, timeout: Duration) -> io::Result<Response> {
    // Encode and check the size first — do not connect for a request that is
    // known to be too large (audit 2026-12-10, P3).
    let payload = encode_request(request).map_err(io::Error::other)?;
    if payload.len() > MAX_REQUEST_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "IPC-запрос превышает лимит {MAX_REQUEST_BYTES} байт ({} байт): профиль слишком большой",
                payload.len()
            ),
        ));
    }
    let raw = path.to_string_lossy();
    let name = if raw.starts_with(r"\\.\pipe\") {
        raw.into_owned()
    } else {
        pipe::pipe_name()
    };
    let mut stream = pipe::connect(&name, timeout)?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    stream.write_all(payload.as_bytes())?;
    let mut reader = BufReader::new(stream);
    let budget = if timeout.is_zero() {
        Duration::from_secs(2)
    } else {
        timeout
    };
    let line = read_line_capped(&mut reader, MAX_RESPONSE_BYTES, Instant::now() + budget)?
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "демон закрыл IPC-соединение без ответа",
            )
        })?;
    decode_response(&line).map_err(io::Error::other)
}

#[cfg(not(any(unix, windows)))]
pub fn request(_request: &Request, _timeout: Duration) -> io::Result<Response> {
    Err(ipc_unsupported())
}

#[cfg(not(any(unix, windows)))]
pub fn request_at(_path: &Path, _request: &Request, _timeout: Duration) -> io::Result<Response> {
    Err(ipc_unsupported())
}

/// An honest error for unsupported transports (audit 2026-12-10, stage 6):
/// Linux uses Unix sockets, Windows named pipes; other OSes are not ported.
#[cfg(not(any(unix, windows)))]
fn ipc_unsupported() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "IPC на этой ОС не реализован: автономно FlyStation поддерживается на Linux и Windows",
    )
}

pub fn daemon_available() -> bool {
    #[cfg(any(unix, windows))]
    {
        matches!(request(&Request::Ping, Duration::from_millis(200)), Ok(response) if response.ok)
    }
    #[cfg(not(any(unix, windows)))]
    {
        false
    }
}

/// Whether the daemon's IPC endpoint exists (the daemon announced itself
/// but may be sick): Unix — the socket file; Windows — the per-user named
/// pipe. The CLI second-HID-owner guard uses this: with a live endpoint,
/// direct HID access is forbidden even when the daemon does not answer
/// Ping (audit 2026-12-18, P2-1 — the old socket_path().exists() check was
/// always false on Windows, disabling the guard there).
pub fn daemon_endpoint_present() -> bool {
    #[cfg(unix)]
    {
        socket_path().exists()
    }
    #[cfg(windows)]
    {
        pipe::pipe_exists(&pipe::pipe_name())
    }
    #[cfg(not(any(unix, windows)))]
    {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daemon_endpoint_present_tracks_the_endpoint() {
        // Wiring regression (audit 2026-12-18, P2-1): the guard must consult
        // the platform endpoint, not a hardcoded Unix socket path. The
        // functional Windows check is pipe::tests::pipe_exists_detects_listener.
        #[cfg(unix)]
        assert_eq!(daemon_endpoint_present(), socket_path().exists());
        #[cfg(windows)]
        assert_eq!(
            daemon_endpoint_present(),
            pipe::pipe_exists(&pipe::pipe_name())
        );
    }

    #[test]
    fn request_response_json_roundtrip() {
        let request = Request::Rumble {
            left: 10,
            right: 20,
            left_trigger: 30,
            right_trigger: 40,
            duration_ms: 500,
        };
        let line = encode_request(&request).unwrap();
        assert!(line.ends_with('\n'));
        assert_eq!(decode_request(&line).unwrap(), request);

        let response = Response::error("test error");
        let line = encode_response(&response).unwrap();
        assert_eq!(decode_response(&line).unwrap(), response);

        // Shutdown (audit 2026-12-18, P2-7) roundtrips like every request.
        let line = encode_request(&Request::Shutdown).unwrap();
        assert_eq!(decode_request(&line).unwrap(), Request::Shutdown);
    }

    #[test]
    fn log_dir_is_under_the_user_state_directory() {
        if let Some(dir) = log_dir() {
            assert!(dir.ends_with(Path::new("flystation").join("logs")));
            #[cfg(windows)]
            if let Some(local) = dirs::data_local_dir() {
                assert_eq!(dir, local.join("flystation").join("logs"));
            }
        }
    }

    #[test]
    fn motion_settings_from_profile_and_validation() {
        let text = include_str!("../../../profiles/advanced.toml");
        let profile = Profile::from_toml(text).unwrap();
        let settings = MotionSettings::from(&profile);
        assert_eq!(settings.gyro.sensitivity_x, 6.0);
        assert!(settings.gyro.invert_x);
        assert!(settings.gyro.invert_y);
        assert!(settings.stick_to_mouse.right.enabled);
        assert!(settings.mouse_to_stick.enabled);
        assert_eq!(settings.mouse_to_stick.decay_ms, 300);
        settings.validate().unwrap();

        let mut bad = settings.clone();
        bad.gyro.sensitivity_x = 1000.0;
        assert!(bad.validate().is_err());
        let mut bad = settings.clone();
        bad.stick_to_mouse.right.deadzone = 1.5;
        assert!(bad.validate().is_err());
        let mut bad = settings.clone();
        bad.mouse_to_stick.sensitivity = 0.0;
        assert!(bad.validate().is_err());
    }

    #[test]
    fn motion_settings_request_response_roundtrip() {
        let text = include_str!("../../../profiles/advanced.toml");
        let profile = Profile::from_toml(text).unwrap();
        let settings = MotionSettings::from(&profile);
        let request = Request::SetMotionSettings {
            settings: settings.clone(),
        };
        let line = encode_request(&request).unwrap();
        assert_eq!(decode_request(&line).unwrap(), request);
        let response = Response::motion_settings(settings);
        let line = encode_response(&response).unwrap();
        assert_eq!(decode_response(&line).unwrap(), response);
    }

    #[test]
    fn response_constructors_spread_from_ok() {
        // Audit 2026-12-18, P3-14: every constructor sets only its own
        // field(s) on top of the all-empty ok base (was 15 full copies).
        let base = Response::ok();
        assert!(base.ok && base.error.is_none());
        for r in [
            Response::profile_name("p".into()),
            Response::profiles(vec!["a".into()]),
            Response::led_summary("s".into()),
            Response::device_summary("s".into()),
            Response::profile("p".into(), "t".into()),
            Response::device_blob(vec![1]),
            Response::input_events(vec![]),
            Response::rumble_patterns(vec![]),
            Response::profile_summaries(vec![]),
        ] {
            assert!(r.ok, "конструктор отвечает ok");
            assert!(r.error.is_none());
            assert!(
                r.status.is_none()
                    && r.device_info.is_none()
                    && r.motion_settings.is_none()
                    && r.live_state.is_none()
            );
        }
        // error overrides ok and sets the message; the rest stays empty.
        let e = Response::error("boom");
        assert!(!e.ok && e.error.as_deref() == Some("boom"));
        assert!(e.status.is_none() && e.device_blob.is_none());
        // profile sets both name and toml.
        let p = Response::profile("n".into(), "t".into());
        assert_eq!(p.profile_name.as_deref(), Some("n"));
        assert_eq!(p.profile_toml.as_deref(), Some("t"));
    }

    #[cfg(unix)]
    #[test]
    fn response_read_is_capped_and_deadline_bounded() {
        use std::io::{BufRead, Cursor};
        // Size cap: a line longer than the limit is an error, not buffer growth.
        let data = vec![b'x'; 2048];
        let mut reader: Box<dyn BufRead> = Box::new(Cursor::new(data));
        let err = read_line_capped(&mut reader, 1024, Instant::now() + Duration::from_secs(5))
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        // An overall deadline in the past — TimedOut immediately, before reading.
        let mut reader: Box<dyn BufRead> = Box::new(Cursor::new(b"{}\n".to_vec()));
        let err = read_line_capped(&mut reader, 1024, Instant::now()).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        // A normal line is read in full up to the newline.
        let mut reader: Box<dyn BufRead> = Box::new(Cursor::new(b"{\"ok\":true}\n".to_vec()));
        let line = read_line_capped(&mut reader, 1024, Instant::now() + Duration::from_secs(5))
            .unwrap()
            .unwrap();
        assert_eq!(line, "{\"ok\":true}");
        // A clean EOF before any byte is None (the client maps it to UnexpectedEof).
        let mut reader: Box<dyn BufRead> = Box::new(Cursor::new(Vec::new()));
        assert!(
            read_line_capped(&mut reader, 1024, Instant::now() + Duration::from_secs(5))
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn device_blob_requests_roundtrip() {
        for request in [
            Request::GetDeviceBlob {
                led: true,
                force: true,
            },
            Request::GetDeviceBlob {
                led: false,
                force: false,
            },
            Request::SetDeviceBlob {
                led: false,
                blob: vec![1, 2, 3],
            },
        ] {
            let line = encode_request(&request).unwrap();
            assert_eq!(decode_request(&line).unwrap(), request);
        }
        let response = Response::device_blob(vec![9, 8, 7]);
        let line = encode_response(&response).unwrap();
        assert_eq!(decode_response(&line).unwrap(), response);
        assert_eq!(
            fallback_runtime_dir(PathBuf::from("/tmp"), 1000),
            PathBuf::from("/tmp/flystation-1000")
        );
    }

    #[test]
    fn profile_and_live_state_roundtrip() {
        for request in [
            Request::GetProfile,
            Request::GetLiveState,
            Request::SaveProfile {
                toml: "name = \"advanced\"\n".into(),
            },
        ] {
            let line = encode_request(&request).unwrap();
            assert_eq!(decode_request(&line).unwrap(), request);
        }
        let response = Response::profile("advanced".into(), "name = \"advanced\"\n".into());
        let line = encode_response(&response).unwrap();
        assert_eq!(decode_response(&line).unwrap(), response);
        let live = LiveState {
            buttons: vec!["A".into(), "M1".into()],
            hat: "Center".into(),
            lx: -129,
            ly: 0,
            rx: 100,
            ry: -100,
            lt: 12,
            rt: 34,
            gyro: [1.0, -2.0, 3.5],
            accel: [0.0, 0.0, 1.0],
            battery: Some(4),
            active_layer: "base".into(),
            timestamp_ms: 42,
            radial_menu: None,
        };
        let response = Response::live_state(live);
        let line = encode_response(&response).unwrap();
        assert_eq!(decode_response(&line).unwrap(), response);
    }

    #[test]
    fn input_events_and_mute_roundtrip() {
        for request in [
            Request::GetInputEvents { since_seq: 7 },
            Request::SetOutputMute { muted: true },
            Request::SetOutputMute { muted: false },
        ] {
            let line = encode_request(&request).unwrap();
            assert_eq!(decode_request(&line).unwrap(), request);
        }
        let events = vec![
            InputEvent {
                seq: 8,
                timestamp_ms: 1000,
                button: "A".into(),
                pressed: true,
                analog: None,
            },
            InputEvent {
                seq: 9,
                timestamp_ms: 1120,
                button: "A".into(),
                pressed: false,
                analog: None,
            },
            InputEvent {
                seq: 10,
                timestamp_ms: 1130,
                button: String::new(),
                pressed: false,
                analog: Some(AnalogSample {
                    lx: 1000,
                    ly: -2000,
                    rx: 0,
                    ry: 0,
                    lt: 0,
                    rt: 128,
                }),
            },
        ];
        let response = Response::input_events(events.clone());
        let line = encode_response(&response).unwrap();
        assert_eq!(decode_response(&line).unwrap(), response);
        // An old daemon without the input_events field: serde(default) gives None.
        let old = r#"{"ok":true,"error":null,"status":null,"device_info":null}"#;
        assert_eq!(decode_response(old).unwrap().input_events, None);
        // An old button event without the analog field: serde(default) gives None.
        let old_event = r#"{"seq":1,"timestamp_ms":5,"button":"B","pressed":true}"#;
        let parsed: InputEvent = serde_json::from_str(old_event).unwrap();
        assert_eq!(parsed.analog, None);
        assert_eq!(parsed.button, "B");
    }

    #[cfg(not(any(unix, windows)))]
    #[test]
    fn non_unix_transport_is_honest_unsupported() {
        // Audit 2026-12-10, stage 6: on unported OSes IPC must be an honest
        // Unsupported, not a silent false/success. Linux (Unix sockets) and
        // Windows (named pipes) have real transports.
        let err = request(&Request::Ping, Duration::from_millis(10)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::Unsupported);
        assert!(!daemon_available());
    }

    #[test]
    fn polling_rate_validation_and_roundtrip() {
        assert!(polling_rate_valid(0));
        for hz in POLLING_RATES_HZ {
            assert!(polling_rate_valid(hz));
        }
        assert!(!polling_rate_valid(1));
        assert!(!polling_rate_valid(60));
        assert!(!polling_rate_valid(2000));
        let req = Request::SetPollingRate { hz: 500 };
        let line = encode_request(&req).unwrap();
        assert_eq!(decode_request(&line).unwrap(), req);
        // An old daemon without the polling_rate_hz field: the status deserializes with 0.
        let old = r#"{"protocol_version":1,"daemon_version":"0.1.0","pid":1,"uptime_ms":2,"device_connected":true,"device_path":null,"device_kind":"flydigi-v1","frames_hz":1000,"latency_p50_us":1,"latency_p95_us":2,"latency_max_us":3}"#;
        let status: DaemonStatus = serde_json::from_str(old).unwrap();
        assert_eq!(status.polling_rate_hz, 0);
        // Same for the output fields (user request 2026-12-20): an old
        // daemon has no applied-output truth — empty/false/None.
        assert_eq!(status.output_device, "");
        assert!(!status.virtual_pad_present);
        assert_eq!(status.output_error, None);
    }

    #[test]
    fn runtime_paths_use_flystation_names() {
        assert_eq!(socket_path().file_name().unwrap(), SOCKET_FILE_NAME);
        assert_eq!(lock_path().file_name().unwrap(), LOCK_FILE_NAME);
    }

    #[test]
    fn single_instance_lock_is_exclusive() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "flystation-ipc-test-{}-{nonce}.lock",
            std::process::id()
        ));
        let _ = fs::remove_file(&path);

        let first = SingleInstance::acquire_at(&path).unwrap();
        let second = SingleInstance::acquire_at(&path);
        assert!(second.is_err(), "второй экземпляр не должен получить lock");
        drop(first);

        let third = SingleInstance::acquire_at(&path).unwrap();
        drop(third);
        let _ = fs::remove_file(path);
    }

    /// IPC client tests against a mock server on a Unix socket
    /// (audit 2026-12-13, P3-8): roundtrip, deadline, disconnect, garbage,
    /// size limits in both directions.
    #[cfg(unix)]
    mod client {
        use super::*;
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixListener;

        fn mock_socket(tag: &str) -> (PathBuf, UnixListener) {
            let nonce = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "flystation-ipc-mock-{tag}-{}-{nonce}.sock",
                std::process::id()
            ));
            let _ = fs::remove_file(&path);
            let listener = UnixListener::bind(&path).unwrap();
            (path, listener)
        }

        /// Accept one connection, read the request, respond with the function.
        fn serve_once(
            listener: UnixListener,
            respond: impl FnOnce(Request) -> Response + Send + 'static,
        ) -> std::thread::JoinHandle<()> {
            std::thread::spawn(move || {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut line = String::new();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                if reader.read_line(&mut line).is_err() {
                    return;
                }
                let req = decode_request(&line).expect("валидный запрос клиента");
                let payload = encode_response(&respond(req)).unwrap();
                let _ = stream.write_all(payload.as_bytes());
                let _ = stream.flush();
            })
        }

        fn status_fixture() -> DaemonStatus {
            DaemonStatus {
                protocol_version: PROTOCOL_VERSION,
                daemon_version: "0.1.0".into(),
                pid: 4242,
                uptime_ms: 1000,
                device_connected: true,
                device_path: Some("/dev/hidraw3".into()),
                device_kind: "flydigi-v1".into(),
                frames_hz: 1000,
                polling_rate_hz: 0,
                output_device: String::new(),
                virtual_pad_present: false,
                output_error: None,
                latency_p50_us: 100,
                latency_p95_us: 200,
                latency_max_us: 300,
            }
        }

        #[test]
        fn request_at_roundtrip_ping_and_status() {
            let (path, listener) = mock_socket("roundtrip");
            let server = serve_once(listener, |req| {
                assert!(matches!(req, Request::Ping));
                Response::ok()
            });
            let resp = request_at(&path, &Request::Ping, Duration::from_secs(2)).unwrap();
            assert!(resp.ok);
            server.join().unwrap();

            let (path2, listener2) = mock_socket("status");
            let server2 = serve_once(listener2, |req| {
                assert!(matches!(req, Request::Status));
                Response::status(status_fixture())
            });
            let resp = request_at(&path2, &Request::Status, Duration::from_secs(2)).unwrap();
            let s = resp.status.expect("статус в ответе");
            assert_eq!(s.pid, 4242);
            assert_eq!(s.device_kind, "flydigi-v1");
            server2.join().unwrap();
            let _ = fs::remove_file(&path);
            let _ = fs::remove_file(&path2);
        }

        #[test]
        fn request_at_times_out_on_silent_server() {
            let (path, listener) = mock_socket("timeout");
            let server = std::thread::spawn(move || {
                let Ok((_stream, _)) = listener.accept() else {
                    return;
                };
                // Keep the connection open longer than the client's deadline.
                std::thread::sleep(Duration::from_millis(400));
            });
            let err = request_at(&path, &Request::Ping, Duration::from_millis(100))
                .expect_err("молчащий сервер должен дать таймаут");
            // SO_RCVTIMEO on Linux gives EAGAIN (WouldBlock), the overall deadline gives TimedOut.
            assert!(
                matches!(
                    err.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ),
                "kind={:?}",
                err.kind()
            );
            server.join().unwrap();
            let _ = fs::remove_file(&path);
        }

        #[test]
        fn request_at_eof_and_garbage_are_errors() {
            let (path, listener) = mock_socket("eof");
            let server = std::thread::spawn(move || {
                let Ok((stream, _)) = listener.accept() else {
                    return;
                };
                // The request was read (otherwise closing would give RST instead of EOF),
                // no response sent — a clean close without a response.
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                let _ = reader.read_line(&mut line);
            });
            let err = request_at(&path, &Request::Ping, Duration::from_secs(2))
                .expect_err("обрыв без ответа — ошибка");
            assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
            server.join().unwrap();
            let _ = fs::remove_file(&path);

            let (path2, listener2) = mock_socket("garbage");
            let server2 = std::thread::spawn(move || {
                let Ok((mut stream, _)) = listener2.accept() else {
                    return;
                };
                let _ = stream.write_all(b"not-json\n");
            });
            assert!(request_at(&path2, &Request::Ping, Duration::from_secs(2)).is_err());
            server2.join().unwrap();
            let _ = fs::remove_file(&path2);
        }

        #[test]
        fn response_size_cap_enforced() {
            let (path, listener) = mock_socket("oversize");
            let server = std::thread::spawn(move || {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                // A stream without a newline exceeding the limit: the client must abort the read.
                let junk = vec![b'x'; MAX_RESPONSE_BYTES + 1];
                let _ = stream.write_all(&junk);
            });
            let err = request_at(&path, &Request::Ping, Duration::from_secs(5))
                .expect_err("ответ сверх лимита должен отклоняться");
            assert_eq!(err.kind(), io::ErrorKind::InvalidData);
            server.join().unwrap();
            let _ = fs::remove_file(&path);
        }

        #[test]
        fn oversized_request_rejected_before_connect() {
            let req = Request::ApplyProfile {
                toml: "x".repeat(MAX_REQUEST_BYTES + 1),
                stem: None,
            };
            // The path is known to be absent: the size check must fire before connect.
            let path = std::env::temp_dir().join("flystation-ipc-mock-absent.sock");
            let _ = fs::remove_file(&path);
            let err = request_at(&path, &req, Duration::from_secs(2))
                .expect_err("запрос сверх лимита должен отклоняться");
            assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        }

        #[test]
        fn absent_socket_is_connection_error() {
            let path = std::env::temp_dir().join("flystation-ipc-mock-absent2.sock");
            let _ = fs::remove_file(&path);
            assert!(request_at(&path, &Request::Ping, Duration::from_secs(2)).is_err());
        }
    }

    #[test]
    fn snapshot_request_and_error_code_roundtrip() {
        let line = encode_request(&Request::Snapshot).unwrap();
        assert_eq!(decode_request(&line).unwrap(), Request::Snapshot);

        let resp = Response::error_with(IpcErrorCode::Validation, "bad toml");
        assert_eq!(resp.error_code, Some(IpcErrorCode::Validation));
        let line = encode_response(&resp).unwrap();
        assert_eq!(decode_response(&line).unwrap(), resp);

        // Legacy JSON without error_code still decodes.
        let legacy: Response = serde_json::from_str(r#"{"ok":false,"error":"boom"}"#).unwrap();
        assert_eq!(legacy.error_code, None);
        assert_eq!(legacy.error.as_deref(), Some("boom"));
    }

    #[test]
    fn write_file_atomic_overwrites_and_leaves_no_tmp() {
        let dir = std::env::temp_dir().join(format!(
            "flystation-ipc-atomic-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let path = dir.join("settings.toml");
        write_file_atomic(&path, "a = 1\n").unwrap();
        write_file_atomic(&path, "a = 2\n").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "a = 2\n");
        let names: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["settings.toml".to_string()]);
        fs::remove_dir_all(&dir).ok();
    }
}
