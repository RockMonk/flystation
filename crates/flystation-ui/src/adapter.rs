//! Unified backend adapter for the UI (`DeviceBackend`): the application works
//! only through it, not directly with IPC. The real implementation is
//! [`DaemonBackend`] on top of `ipc_client` (blocking Unix socket in
//! `spawn_blocking`, see there). [`MockBackend`] sits behind the same interface
//! and uses the same real types (`DaemonStatus`/`LiveState`/`Profile`…),
//! enabled by `FLYSTATION_UI_MOCK=1` or in adapter tests: data
//! is not invented, capabilities missing from the daemon are marked
//! with capability flags rather than fake fields.

use crate::ipc_client::{self, DaemonSnapshot};
use flystation_ipc::{LiveState, MotionSettings, ProfileSummary};
use input_engine::profile::Profile;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

/// Boxed future for an object-safe trait (async fn in a trait is not dyn-compatible).
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Profile loaded from disk: (profile name, TOML text, file stem).
pub type LoadedProfile = (String, String, Option<String>);
/// Profile saved to disk: (profile name, file stem).
pub type SavedProfile = (String, Option<String>);
/// Multi-gamepad list: (connected pads, pinned selection — None = auto).
pub type DeviceList = (Vec<flystation_ipc::DeviceSummary>, Option<String>);

/// Capabilities of the connected device: capability-driven UI
/// (no gyro/LED — the section is hidden or disabled with an explanation).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capabilities {
    /// Canonical device kind: flydigi-v1 / xinput / switch-pro.
    pub device_kind: String,
    pub has_gyro: bool,
    pub has_led_config: bool,
    /// Whether there is a separate LED blob (229/231). Vader 2/2 Pro has none:
    /// lighting is Basic LED in the main config.
    pub has_led_blob: bool,
    /// Whether the controller auto-sleep timeout is available (Vader 4 Pro DInput).
    pub has_sleep_timer: bool,
    /// Whether lighting can be written (LED blob on V4P/Unknown; on V2/V2P —
    /// a Basic LED patch in the main config via the daemon's safety model).
    pub led_writable: bool,
    pub has_back_buttons: bool,
    /// Separate trigger rumble (Apex 4 / Vader 3 Pro does not have it).
    pub has_trigger_rumble: bool,
    /// Whether writing config/LED blob is allowed (Apex 4/V3P — read-only).
    pub config_writable: bool,
    /// Buttons absent on this device (ALL_BUTTONS names).
    pub hidden_buttons: &'static [&'static str],
    /// Supported profile `output_device` values.
    pub output_kinds: &'static [&'static str],
    /// Daemon host polling rates that can be set (Hz);
    /// empty — the rate is fixed by the connection/driver and cannot change.
    pub polling_rates_hz: &'static [u16],
    /// Whether the polling rate can be changed (the daemon session paces the stream).
    pub polling_mutable: bool,
}

/// Capabilities by connected device kind (connected_kind from
/// `input_engine::profile::connected_kind_of`) and the V1 model from the
/// device info response (`DeviceInfo.device_type`). None — no response yet:
/// behave as with Vader 4 Pro so the previous behavior is unchanged.
pub fn capabilities_for(connected_kind: &str, device_type: Option<u16>) -> Capabilities {
    match connected_kind {
        "xinput" => Capabilities {
            device_kind: "xinput".to_string(),
            has_gyro: false,
            has_led_config: false,
            has_led_blob: false,
            has_sleep_timer: false,
            led_writable: false,
            has_back_buttons: false,
            has_trigger_rumble: false,
            config_writable: false,
            hidden_buttons: &["M1", "M2", "M3", "M4", "C", "Z", "CAPTURE", "FN"],
            output_kinds: &["xinput", "switch-pro", "native"],
            polling_rates_hz: &flystation_ipc::POLLING_RATES_HZ,
            polling_mutable: true,
        },
        "switch-pro" => Capabilities {
            device_kind: "switch-pro".to_string(),
            has_gyro: true,
            has_led_config: false,
            has_led_blob: false,
            has_sleep_timer: false,
            led_writable: false,
            has_back_buttons: false,
            has_trigger_rumble: false,
            config_writable: false,
            hidden_buttons: &["M1", "M2", "M3", "M4", "C", "Z", "FN"],
            output_kinds: &["xinput", "switch-pro", "native"],
            polling_rates_hz: &[],
            polling_mutable: false,
        },
        // Sony via evdev (hid-playstation): gyro/accel from the Motion
        // Sensors node is present, there is no Flydigi config or LED lighting,
        // no separate trigger motors. Paddles M1–M4 — only on Edge.
        "dualshock4" | "dualsense" | "dualsense-edge" => {
            let edge = connected_kind == "dualsense-edge";
            Capabilities {
                device_kind: connected_kind.to_string(),
                has_gyro: true,
                has_led_config: false,
                has_led_blob: false,
                has_sleep_timer: false,
                led_writable: false,
                has_back_buttons: edge,
                has_trigger_rumble: false,
                config_writable: false,
                hidden_buttons: if edge {
                    &["C", "Z", "CAPTURE", "FN"]
                } else {
                    &["M1", "M2", "M3", "M4", "C", "Z", "CAPTURE", "FN"]
                },
                output_kinds: &["xinput", "switch-pro", "native"],
                polling_rates_hz: &flystation_ipc::POLLING_RATES_HZ,
                polling_mutable: true,
            }
        }
        _ => {
            let model = device_type
                .map(|t| input_engine::V1Model::from_device_type(t as u8))
                .unwrap_or(input_engine::V1Model::Vader4Pro);
            Capabilities {
                device_kind: "flydigi-v1".to_string(),
                // Vader 2/2 Pro: gyro as two packed 12-bit axes
                // in bytes 4..6 (no accel and roll) — the gyro section works.
                has_gyro: model.has_sensors() || model.has_packed_gyro(),
                // LED config is written with the same blob as the main one: for
                // unverified models writing is disabled, so we also
                // do not show the LED section.
                has_led_config: model.config_writable(),
                has_led_blob: model.has_separate_led_blob(),
                has_sleep_timer: model == input_engine::V1Model::Vader4Pro,
                // Lighting is writable: via the LED blob on V4P/Unknown and via a
                // Basic LED patch in the main config on V2/V2P (the daemon routes it).
                led_writable: model.config_writable() || model.has_packed_gyro(),
                has_back_buttons: true,
                has_trigger_rumble: model.has_trigger_rumble(),
                config_writable: model.config_writable(),
                hidden_buttons: if model.has_cz() { &[] } else { &["C", "Z"] },
                output_kinds: &["xinput", "switch-pro", "native"],
                polling_rates_hz: &flystation_ipc::POLLING_RATES_HZ,
                polling_mutable: true,
            }
        }
    }
}

/// The UI's unified interface to the backend. All methods are async and must not
/// block the UI thread: the daemon implementation goes into `spawn_blocking`.
pub trait DeviceBackend: Send + Sync {
    fn capabilities(&self, connected_kind: &str, device_type: Option<u16>) -> Capabilities;
    fn load_snapshot(&self) -> BoxFuture<'static, DaemonSnapshot>;
    fn load_live_state(&self) -> BoxFuture<'static, Result<LiveState, String>>;
    fn load_profile(&self) -> BoxFuture<'static, Result<LoadedProfile, String>>;
    fn load_motion(&self) -> BoxFuture<'static, Result<MotionSettings, String>>;
    fn save_motion(
        &self,
        settings: MotionSettings,
    ) -> BoxFuture<'static, Result<MotionSettings, String>>;
    fn apply_profile(
        &self,
        toml: String,
        stem: Option<String>,
    ) -> BoxFuture<'static, Result<String, String>>;
    fn save_profile_file(&self, toml: String) -> BoxFuture<'static, Result<SavedProfile, String>>;
    fn list_profiles(&self) -> BoxFuture<'static, Result<Vec<ProfileSummary>, String>>;
    /// Multi-gamepad switcher: connected pads + pinned selection (None = auto).
    fn list_devices(&self) -> BoxFuture<'static, Result<DeviceList, String>>;
    /// Choose the active pad (None = automatic priority selection).
    fn select_device(&self, id: Option<String>) -> BoxFuture<'static, Result<(), String>>;
    fn load_named_profile(
        &self,
        name: String,
    ) -> BoxFuture<'static, Result<(String, String), String>>;
    fn delete_profile(&self, name: String) -> BoxFuture<'static, Result<(), String>>;
    fn list_rumble_patterns(
        &self,
    ) -> BoxFuture<'static, Result<Vec<input_engine::rumble::RumblePattern>, String>>;
    fn save_rumble_pattern(
        &self,
        pattern: input_engine::rumble::RumblePattern,
    ) -> BoxFuture<'static, Result<(), String>>;
    fn delete_rumble_pattern(&self, name: String) -> BoxFuture<'static, Result<(), String>>;
    fn test_rumble_pattern(
        &self,
        steps: Vec<input_engine::rumble::RumbleStep>,
        looped: bool,
    ) -> BoxFuture<'static, Result<(), String>>;
    fn stop_rumble_preview(&self) -> BoxFuture<'static, Result<(), String>>;
    fn load_led_config(&self, force: bool) -> BoxFuture<'static, Result<String, String>>;
    fn load_device_config(&self, force: bool) -> BoxFuture<'static, Result<String, String>>;
    fn load_sleep_timeout(&self, force: bool) -> BoxFuture<'static, Result<u8, String>>;
    fn set_sleep_timeout(&self, minutes: u8) -> BoxFuture<'static, Result<u8, String>>;
    fn set_led_steady(
        &self,
        rgb: [u8; 3],
        brightness: Option<u8>,
    ) -> BoxFuture<'static, Result<(), String>>;
    fn set_led_streamlined(
        &self,
        speed: u8,
        brightness: Option<u8>,
    ) -> BoxFuture<'static, Result<(), String>>;
    fn send_rumble(
        &self,
        left: u8,
        right: u8,
        lt: u8,
        rt: u8,
        duration_ms: u64,
    ) -> BoxFuture<'static, Result<(), String>>;
    fn set_output_mute(&self, muted: bool) -> BoxFuture<'static, Result<(), String>>;
    fn set_polling_rate(&self, hz: u16) -> BoxFuture<'static, Result<(), String>>;
    fn load_input_events(
        &self,
        since_seq: u64,
    ) -> BoxFuture<'static, Result<Vec<flystation_ipc::InputEvent>, String>>;
    fn export_profile_file(
        &self,
        path: String,
        toml: String,
    ) -> BoxFuture<'static, Result<String, String>>;
    fn import_profile_file(
        &self,
        path: String,
    ) -> BoxFuture<'static, Result<(String, String), String>>;
}

/// Real backend: the FlyStation daemon over IPC.
pub struct DaemonBackend;

impl DeviceBackend for DaemonBackend {
    fn capabilities(&self, connected_kind: &str, device_type: Option<u16>) -> Capabilities {
        capabilities_for(connected_kind, device_type)
    }
    fn load_snapshot(&self) -> BoxFuture<'static, DaemonSnapshot> {
        Box::pin(ipc_client::load_snapshot())
    }
    fn load_live_state(&self) -> BoxFuture<'static, Result<LiveState, String>> {
        Box::pin(ipc_client::load_live_state())
    }
    fn load_profile(&self) -> BoxFuture<'static, Result<LoadedProfile, String>> {
        Box::pin(ipc_client::load_profile())
    }
    fn load_motion(&self) -> BoxFuture<'static, Result<MotionSettings, String>> {
        Box::pin(ipc_client::load_motion())
    }
    fn save_motion(
        &self,
        settings: MotionSettings,
    ) -> BoxFuture<'static, Result<MotionSettings, String>> {
        Box::pin(ipc_client::save_motion(settings))
    }
    fn apply_profile(
        &self,
        toml: String,
        stem: Option<String>,
    ) -> BoxFuture<'static, Result<String, String>> {
        Box::pin(ipc_client::apply_profile(toml, stem))
    }
    fn save_profile_file(&self, toml: String) -> BoxFuture<'static, Result<SavedProfile, String>> {
        Box::pin(ipc_client::save_profile_file(toml))
    }
    fn list_profiles(&self) -> BoxFuture<'static, Result<Vec<ProfileSummary>, String>> {
        Box::pin(ipc_client::list_profiles())
    }
    fn list_devices(&self) -> BoxFuture<'static, Result<DeviceList, String>> {
        Box::pin(ipc_client::list_devices())
    }
    fn select_device(&self, id: Option<String>) -> BoxFuture<'static, Result<(), String>> {
        Box::pin(ipc_client::select_device(id))
    }
    fn load_named_profile(
        &self,
        name: String,
    ) -> BoxFuture<'static, Result<(String, String), String>> {
        Box::pin(ipc_client::load_named_profile(name))
    }
    fn delete_profile(&self, name: String) -> BoxFuture<'static, Result<(), String>> {
        Box::pin(ipc_client::delete_profile(name))
    }
    fn list_rumble_patterns(
        &self,
    ) -> BoxFuture<'static, Result<Vec<input_engine::rumble::RumblePattern>, String>> {
        Box::pin(ipc_client::list_rumble_patterns())
    }
    fn save_rumble_pattern(
        &self,
        pattern: input_engine::rumble::RumblePattern,
    ) -> BoxFuture<'static, Result<(), String>> {
        Box::pin(ipc_client::save_rumble_pattern(pattern))
    }
    fn delete_rumble_pattern(&self, name: String) -> BoxFuture<'static, Result<(), String>> {
        Box::pin(ipc_client::delete_rumble_pattern(name))
    }
    fn test_rumble_pattern(
        &self,
        steps: Vec<input_engine::rumble::RumbleStep>,
        looped: bool,
    ) -> BoxFuture<'static, Result<(), String>> {
        Box::pin(ipc_client::test_rumble_pattern(steps, looped))
    }
    fn stop_rumble_preview(&self) -> BoxFuture<'static, Result<(), String>> {
        Box::pin(ipc_client::stop_rumble_preview())
    }
    fn load_led_config(&self, force: bool) -> BoxFuture<'static, Result<String, String>> {
        Box::pin(ipc_client::load_led_config(force))
    }
    fn load_device_config(&self, force: bool) -> BoxFuture<'static, Result<String, String>> {
        Box::pin(ipc_client::load_device_config(force))
    }
    fn load_sleep_timeout(&self, force: bool) -> BoxFuture<'static, Result<u8, String>> {
        Box::pin(ipc_client::load_sleep_timeout(force))
    }
    fn set_sleep_timeout(&self, minutes: u8) -> BoxFuture<'static, Result<u8, String>> {
        Box::pin(ipc_client::set_sleep_timeout(minutes))
    }
    fn set_led_steady(
        &self,
        rgb: [u8; 3],
        brightness: Option<u8>,
    ) -> BoxFuture<'static, Result<(), String>> {
        Box::pin(ipc_client::set_led_steady(rgb, brightness))
    }
    fn set_led_streamlined(
        &self,
        speed: u8,
        brightness: Option<u8>,
    ) -> BoxFuture<'static, Result<(), String>> {
        Box::pin(ipc_client::set_led_streamlined(speed, brightness))
    }
    fn send_rumble(
        &self,
        left: u8,
        right: u8,
        lt: u8,
        rt: u8,
        duration_ms: u64,
    ) -> BoxFuture<'static, Result<(), String>> {
        Box::pin(ipc_client::send_rumble(left, right, lt, rt, duration_ms))
    }
    fn set_output_mute(&self, muted: bool) -> BoxFuture<'static, Result<(), String>> {
        Box::pin(ipc_client::set_output_mute(muted))
    }
    fn set_polling_rate(&self, hz: u16) -> BoxFuture<'static, Result<(), String>> {
        Box::pin(ipc_client::set_polling_rate(hz))
    }
    fn load_input_events(
        &self,
        since_seq: u64,
    ) -> BoxFuture<'static, Result<Vec<flystation_ipc::InputEvent>, String>> {
        Box::pin(ipc_client::load_input_events(since_seq))
    }
    fn export_profile_file(
        &self,
        path: String,
        toml: String,
    ) -> BoxFuture<'static, Result<String, String>> {
        Box::pin(ipc_client::export_profile_file(path, toml))
    }
    fn import_profile_file(
        &self,
        path: String,
    ) -> BoxFuture<'static, Result<(String, String), String>> {
        Box::pin(ipc_client::import_profile_file(path))
    }
}

/// Mock behind the same interface: the same real types, deterministic
/// values (Vader 4 Pro, battery 87%, default profile). Live
/// input is an empty frame; write methods acknowledge the operation and store
/// the profile in memory so UI scenarios work without a daemon.
pub struct MockBackend {
    profile_toml: std::sync::Mutex<String>,
    rumble_library: std::sync::Mutex<Vec<input_engine::rumble::RumblePattern>>,
    /// Multi-gamepad mock: the pinned selection (None = auto → first pad).
    selected_device: std::sync::Mutex<Option<String>>,
    sleep_minutes: std::sync::Mutex<u8>,
}

impl MockBackend {
    pub fn new() -> Self {
        let mut profile = Profile::default_for_connected_kind("vader4pro");
        profile.name = "mock".to_string();
        let toml = profile.to_toml().unwrap_or_default();
        Self {
            profile_toml: std::sync::Mutex::new(toml),
            // Offline demo: the bundled default library is browsable
            // without a daemon (user request 2026-12-19).
            rumble_library: std::sync::Mutex::new(
                input_engine::rumble::RumblePatternLibrary::bundled_defaults().patterns,
            ),
            selected_device: std::sync::Mutex::new(None),
            sleep_minutes: std::sync::Mutex::new(15),
        }
    }

    fn snapshot(&self) -> DaemonSnapshot {
        DaemonSnapshot {
            status: Some(flystation_ipc::DaemonStatus {
                protocol_version: flystation_ipc::PROTOCOL_VERSION,
                daemon_version: "0.1.0-mock".to_string(),
                pid: 0,
                uptime_ms: 0,
                device_connected: true,
                device_path: Some("/dev/hidraw-mock".to_string()),
                device_kind: "flydigi-v1".to_string(),
                frames_hz: 1000,
                polling_rate_hz: 0,
                output_device: "xinput".to_string(),
                virtual_pad_present: true,
                output_error: None,
                latency_p50_us: 800,
                latency_p95_us: 1500,
                latency_max_us: 3000,
            }),
            error: None,
            profile_name: Some("mock".to_string()),
            profile_stem: Some("mock".to_string()),
            profile_error: None,
            device_info: Some(flystation_ipc::DeviceInfo {
                device_type: 85,
                firmware: 0x0201,
                battery: 87,
                cpu: 0,
                connection: 0,
                sensor: 0,
                mac: [0, 0, 0, 0],
            }),
            device_info_error: None,
            live_state: Some(self.live_state()),
            live_error: None,
        }
    }

    fn live_state(&self) -> LiveState {
        LiveState {
            buttons: Vec::new(),
            hat: "center".to_string(),
            lx: 0,
            ly: 0,
            rx: 0,
            ry: 0,
            lt: 0,
            rt: 0,
            gyro: [0.0, 0.0, 0.0],
            accel: [0.0, 0.0, 9.8],
            battery: Some(87),
            active_layer: "Base".to_string(),
            timestamp_ms: 0,
            radial_menu: None,
        }
    }
}

impl Default for MockBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl DeviceBackend for MockBackend {
    fn capabilities(&self, connected_kind: &str, device_type: Option<u16>) -> Capabilities {
        capabilities_for(connected_kind, device_type)
    }
    fn load_snapshot(&self) -> BoxFuture<'static, DaemonSnapshot> {
        let snap = self.snapshot();
        Box::pin(async move { snap })
    }
    fn load_live_state(&self) -> BoxFuture<'static, Result<LiveState, String>> {
        let live = self.live_state();
        Box::pin(async move { Ok(live) })
    }
    fn load_profile(&self) -> BoxFuture<'static, Result<LoadedProfile, String>> {
        let toml = self
            .profile_toml
            .lock()
            .map(|t| t.clone())
            .unwrap_or_default();
        Box::pin(async move { Ok(("mock".to_string(), toml, Some("mock".to_string()))) })
    }
    fn load_motion(&self) -> BoxFuture<'static, Result<MotionSettings, String>> {
        Box::pin(async move {
            let profile = Profile::default_for_connected_kind("vader4pro");
            Ok(MotionSettings::from(&profile))
        })
    }
    fn save_motion(
        &self,
        settings: MotionSettings,
    ) -> BoxFuture<'static, Result<MotionSettings, String>> {
        Box::pin(async move { Ok(settings) })
    }
    fn apply_profile(
        &self,
        toml: String,
        _stem: Option<String>,
    ) -> BoxFuture<'static, Result<String, String>> {
        Box::pin(async move {
            match Profile::from_toml(&toml) {
                Ok(p) => Ok(p.name),
                Err(e) => Err(e.to_string()),
            }
        })
    }
    fn save_profile_file(&self, toml: String) -> BoxFuture<'static, Result<SavedProfile, String>> {
        if let Ok(mut slot) = self.profile_toml.lock() {
            *slot = toml.clone();
        }
        Box::pin(async move {
            match Profile::from_toml(&toml) {
                Ok(p) => Ok((p.name.clone(), Some(p.name))),
                Err(e) => Err(e.to_string()),
            }
        })
    }
    fn list_profiles(&self) -> BoxFuture<'static, Result<Vec<ProfileSummary>, String>> {
        Box::pin(async move {
            Ok(vec![ProfileSummary {
                stem: "mock".to_string(),
                name: "mock".to_string(),
                device: "vader4pro".to_string(),
            }])
        })
    }
    fn list_devices(&self) -> BoxFuture<'static, Result<DeviceList, String>> {
        let selected = self.selected_device.lock().unwrap().clone();
        Box::pin(async move {
            // Two mock pads so the switcher is exercisable offline; auto picks
            // the first (priority), a pinned selection marks that pad active.
            let active_id = selected.as_deref().unwrap_or("mock-v1");
            let pads = vec![
                flystation_ipc::DeviceSummary {
                    id: "mock-v1".into(),
                    kind: "flydigi-v1".into(),
                    label: "Vader 4 Pro (mock)".into(),
                    vid: 0x04b4,
                    pid: 0x2412,
                    active: active_id == "mock-v1",
                },
                flystation_ipc::DeviceSummary {
                    id: "mock-xinput".into(),
                    kind: "xinput".into(),
                    label: "XInput Controller (mock)".into(),
                    vid: 0x045e,
                    pid: 0x028e,
                    active: active_id == "mock-xinput",
                },
            ];
            Ok((pads, selected))
        })
    }
    fn select_device(&self, id: Option<String>) -> BoxFuture<'static, Result<(), String>> {
        if let Ok(mut slot) = self.selected_device.lock() {
            *slot = id;
        }
        Box::pin(async move { Ok(()) })
    }
    fn load_named_profile(
        &self,
        name: String,
    ) -> BoxFuture<'static, Result<(String, String), String>> {
        let toml = self
            .profile_toml
            .lock()
            .map(|t| t.clone())
            .unwrap_or_default();
        Box::pin(async move { Ok((name, toml)) })
    }
    fn delete_profile(&self, _name: String) -> BoxFuture<'static, Result<(), String>> {
        Box::pin(async move { Ok(()) })
    }
    fn list_rumble_patterns(
        &self,
    ) -> BoxFuture<'static, Result<Vec<input_engine::rumble::RumblePattern>, String>> {
        let lib = self.rumble_library.lock().unwrap().clone();
        Box::pin(async move { Ok(lib) })
    }
    fn save_rumble_pattern(
        &self,
        pattern: input_engine::rumble::RumblePattern,
    ) -> BoxFuture<'static, Result<(), String>> {
        let mut lib = self.rumble_library.lock().unwrap();
        if let Some(slot) = lib.iter_mut().find(|p| p.name == pattern.name) {
            *slot = pattern;
        } else {
            lib.push(pattern);
        }
        Box::pin(async move { Ok(()) })
    }
    fn delete_rumble_pattern(&self, name: String) -> BoxFuture<'static, Result<(), String>> {
        self.rumble_library
            .lock()
            .unwrap()
            .retain(|p| p.name != name);
        Box::pin(async move { Ok(()) })
    }
    fn test_rumble_pattern(
        &self,
        _steps: Vec<input_engine::rumble::RumbleStep>,
        _looped: bool,
    ) -> BoxFuture<'static, Result<(), String>> {
        Box::pin(async move { Ok(()) })
    }
    fn stop_rumble_preview(&self) -> BoxFuture<'static, Result<(), String>> {
        Box::pin(async move { Ok(()) })
    }
    fn load_led_config(&self, _force: bool) -> BoxFuture<'static, Result<String, String>> {
        Box::pin(async move { Ok("mock led".to_string()) })
    }
    fn load_device_config(&self, _force: bool) -> BoxFuture<'static, Result<String, String>> {
        Box::pin(async move { Ok("mock device config".to_string()) })
    }
    fn load_sleep_timeout(&self, _force: bool) -> BoxFuture<'static, Result<u8, String>> {
        let v = *self.sleep_minutes.lock().unwrap();
        Box::pin(async move { Ok(v) })
    }
    fn set_sleep_timeout(&self, minutes: u8) -> BoxFuture<'static, Result<u8, String>> {
        let result = if !(minutes <= 30 || [60u8, 180].contains(&minutes)) {
            Err(format!("недопустимое значение таймера сна: {minutes}"))
        } else {
            if let Ok(mut slot) = self.sleep_minutes.lock() {
                *slot = minutes;
            }
            Ok(minutes)
        };
        Box::pin(async move { result })
    }
    fn set_led_steady(
        &self,
        _rgb: [u8; 3],
        _brightness: Option<u8>,
    ) -> BoxFuture<'static, Result<(), String>> {
        Box::pin(async move { Ok(()) })
    }
    fn set_led_streamlined(
        &self,
        _speed: u8,
        _brightness: Option<u8>,
    ) -> BoxFuture<'static, Result<(), String>> {
        Box::pin(async move { Ok(()) })
    }
    fn send_rumble(
        &self,
        _l: u8,
        _r: u8,
        _lt: u8,
        _rt: u8,
        _d: u64,
    ) -> BoxFuture<'static, Result<(), String>> {
        Box::pin(async move { Ok(()) })
    }
    fn set_output_mute(&self, _muted: bool) -> BoxFuture<'static, Result<(), String>> {
        Box::pin(async move { Ok(()) })
    }
    fn set_polling_rate(&self, hz: u16) -> BoxFuture<'static, Result<(), String>> {
        Box::pin(async move {
            if flystation_ipc::polling_rate_valid(hz) {
                Ok(())
            } else {
                Err(format!("частота опроса {hz} Гц недопустима"))
            }
        })
    }
    fn load_input_events(
        &self,
        _since: u64,
    ) -> BoxFuture<'static, Result<Vec<flystation_ipc::InputEvent>, String>> {
        Box::pin(async move { Ok(Vec::new()) })
    }
    fn export_profile_file(
        &self,
        path: String,
        _toml: String,
    ) -> BoxFuture<'static, Result<String, String>> {
        Box::pin(async move { Ok(path) })
    }
    fn import_profile_file(
        &self,
        _path: String,
    ) -> BoxFuture<'static, Result<(String, String), String>> {
        let mut profile = Profile::default_for_connected_kind("vader4pro");
        profile.name = "mock".to_string();
        let toml = profile.to_toml().unwrap_or_default();
        Box::pin(async move { Ok(("mock".to_string(), toml)) })
    }
}

/// Backend selection by environment: `FLYSTATION_UI_MOCK=1` — mock (scenarios
/// without a daemon/device), otherwise the real IPC daemon.
pub fn default_backend() -> Arc<dyn DeviceBackend> {
    if std::env::var("FLYSTATION_UI_MOCK").as_deref() == Ok("1") {
        Arc::new(MockBackend::new())
    } else {
        Arc::new(DaemonBackend)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capabilities_are_device_specific() {
        let x = capabilities_for("xinput", None);
        assert!(!x.has_gyro && !x.has_led_config && !x.has_back_buttons);
        assert!(x.hidden_buttons.contains(&"M1"));
        assert!(x.polling_mutable);
        assert_eq!(x.polling_rates_hz, &[125, 250, 500, 1000]);
        let v = capabilities_for("flydigi-v1", None);
        assert!(v.has_gyro && v.has_led_config && v.has_back_buttons);
        assert!(v.has_trigger_rumble && v.config_writable);
        assert!(v.has_sleep_timer, "no info yet: default as Vader 4 Pro");
        assert!(v.hidden_buttons.is_empty());
        assert!(v.polling_mutable);
        assert_eq!(v.polling_rates_hz, &[125, 250, 500, 1000]);
        let s = capabilities_for("switch-pro", None);
        assert!(s.has_gyro && !s.has_led_config);
        assert!(s.hidden_buttons.contains(&"FN"));
    }

    #[test]
    fn v1_capabilities_follow_device_type() {
        // Vader 4 Pro (85/91/105): full set.
        let v4 = capabilities_for("flydigi-v1", Some(85));
        assert!(v4.has_led_config && v4.config_writable);
        assert!(v4.has_led_blob && v4.led_writable);
        assert!(v4.has_trigger_rumble);
        assert!(v4.hidden_buttons.is_empty());
        assert!(v4.has_sleep_timer);
        // Only Vader 4 Pro (85/91/105) has the sleep timer; other V1 models
        // and non-V1 kinds do not.
        for t in [91u16, 105] {
            assert!(capabilities_for("flydigi-v1", Some(t)).has_sleep_timer);
        }
        // Apex 4: no C/Z, LED/config read-only, no trigger rumble.
        let apex = capabilities_for("flydigi-v1", Some(84));
        assert_eq!(apex.hidden_buttons, &["C", "Z"]);
        assert!(!apex.has_led_config && !apex.config_writable);
        assert!(!apex.has_trigger_rumble);
        assert!(!apex.has_sleep_timer);
        // Vader 3 Pro (80/81): C/Z present, config writing and trigger
        // rumble are not confirmed.
        let v3 = capabilities_for("flydigi-v1", Some(80));
        assert!(v3.hidden_buttons.is_empty());
        assert!(!v3.has_led_config && !v3.config_writable);
        assert!(!v3.has_trigger_rumble);
        // An unknown V1 DeviceType keeps the previous V4P behavior.
        let unknown = capabilities_for("flydigi-v1", Some(28));
        assert!(unknown.has_led_config && unknown.has_trigger_rumble);
        assert!(!unknown.has_sleep_timer);
        // Vader 2 Pro (22) and Vader 2 (20/21/23): C/Z present, gyro — as two
        // packed axes (the section is visible and works). Config writing
        // is allowed: the full blob with read-back was verified by the LED patch on hardware
        // (2026-12-13).
        for t in [22u16, 20, 21, 23] {
            let v2 = capabilities_for("flydigi-v1", Some(t));
            assert!(v2.hidden_buttons.is_empty(), "device_type={t}");
            assert!(v2.has_gyro, "device_type={t}");
            // No LED blob (229 is silent), but lighting is written via the
            // Basic LED patch of the main config — led_writable is enabled.
            assert!(!v2.has_led_blob && v2.led_writable, "device_type={t}");
            assert!(v2.has_led_config && v2.config_writable, "device_type={t}");
            assert!(!v2.has_trigger_rumble, "device_type={t}");
            assert!(!v2.has_sleep_timer, "device_type={t}");
        }
        // Sony: gyro present, no config/trigger rumble; paddles — only Edge.
        let ds = capabilities_for("dualsense", None);
        assert!(ds.has_gyro && !ds.has_led_config && !ds.has_trigger_rumble);
        assert!(!ds.has_back_buttons);
        assert!(ds.hidden_buttons.contains(&"M1") && ds.hidden_buttons.contains(&"FN"));
        assert!(ds.polling_mutable);
        let edge = capabilities_for("dualsense-edge", None);
        assert!(edge.has_back_buttons);
        assert!(!edge.hidden_buttons.contains(&"M1"));
        assert!(edge.hidden_buttons.contains(&"C"));
        let ds4 = capabilities_for("dualshock4", None);
        assert_eq!(ds4.device_kind, "dualshock4");
        assert!(ds4.has_gyro && !ds4.config_writable);
    }

    #[tokio::test]
    async fn mock_backend_speaks_real_types() {
        let mock = MockBackend::new();
        let snap = mock.load_snapshot().await;
        let status = snap.status.expect("mock status");
        assert!(status.device_connected);
        assert_eq!(status.device_kind, "flydigi-v1");
        let (name, toml, _stem) = mock.load_profile().await.expect("mock profile");
        assert_eq!(name, "mock");
        let profile = Profile::from_toml(&toml).expect("mock toml parses");
        assert!(profile.validate().is_ok());
        let applied = mock.apply_profile(toml, None).await.expect("mock apply");
        assert!(!applied.is_empty());
    }

    #[tokio::test]
    async fn mock_backend_multi_gamepad_switcher_roundtrip() {
        let mock = MockBackend::new();
        // Auto: two pads, the first (priority) is active.
        let (pads, selected) = mock.list_devices().await.expect("mock devices");
        assert_eq!(pads.len(), 2);
        assert!(selected.is_none());
        assert!(pads[0].active);
        assert!(!pads[1].active);
        // Pin the second pad: it becomes active, selection is reported back.
        mock.select_device(Some("mock-xinput".into()))
            .await
            .expect("mock select");
        let (pads, selected) = mock.list_devices().await.expect("mock devices 2");
        assert_eq!(selected.as_deref(), Some("mock-xinput"));
        assert!(!pads[0].active);
        assert!(pads[1].active);
        // Back to auto.
        mock.select_device(None).await.expect("mock auto");
        let (pads, selected) = mock.list_devices().await.expect("mock devices 3");
        assert!(selected.is_none());
        assert!(pads[0].active);
    }

    #[tokio::test]
    async fn mock_backend_sleep_timer_accepts_slider_range() {
        let mock = MockBackend::new();
        assert_eq!(mock.load_sleep_timeout(false).await.unwrap(), 15);
        for minutes in [0u8, 1, 7, 30, 60, 180] {
            assert_eq!(mock.set_sleep_timeout(minutes).await.unwrap(), minutes);
            assert_eq!(mock.load_sleep_timeout(false).await.unwrap(), minutes);
        }
        for bad in [31u8, 61, 255] {
            assert!(mock.set_sleep_timeout(bad).await.is_err(), "{bad}");
        }
    }

    #[tokio::test]
    async fn mock_backend_seeds_bundled_rumble_library() {
        use input_engine::rumble::{RumblePattern, RumbleStep};
        let mock = MockBackend::new();
        let lib = mock.list_rumble_patterns().await.expect("mock library");
        assert_eq!(lib.len(), 12);
        assert!(lib.iter().any(|p| p.name == "pistol"));
        // Descriptions survive a save round-trip; delete removes the pattern.
        let mut edited = lib.iter().find(|p| p.name == "pistol").unwrap().clone();
        edited.description = Some("свой пистолет".into());
        mock.save_rumble_pattern(edited).await.unwrap();
        let lib = mock.list_rumble_patterns().await.unwrap();
        assert_eq!(lib.len(), 12);
        assert_eq!(
            lib.iter()
                .find(|p| p.name == "pistol")
                .unwrap()
                .description
                .as_deref(),
            Some("свой пистолет")
        );
        let own = RumblePattern {
            name: "custom".into(),
            steps: vec![RumbleStep::Pause { ms: 5 }],
            looped: false,
            description: None,
        };
        mock.save_rumble_pattern(own).await.unwrap();
        assert_eq!(mock.list_rumble_patterns().await.unwrap().len(), 13);
        mock.delete_rumble_pattern("custom".into()).await.unwrap();
        assert_eq!(mock.list_rumble_patterns().await.unwrap().len(), 12);
    }
}
