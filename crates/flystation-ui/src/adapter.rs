//! Единый адаптер бэкенда для UI (`DeviceBackend`): приложение работает
//! только через него, а не напрямую с IPC. Реальная реализация —
//! [`DaemonBackend`] поверх `ipc_client` (блокирующий Unix-сокет в
//! `spawn_blocking`, см. там). [`MockBackend`] — за тем же интерфейсом
//! и на тех же реальных типах (`DaemonStatus`/`LiveState`/`Profile`…),
//! включается `FLYSTATION_UI_MOCK=1` или в тестах адаптера: данные
//! не выдумываются, отсутствующие у демона возможности помечены
//! capability-флагами, а не фиктивными полями.

use crate::ipc_client::{self, DaemonSnapshot};
use flystation_ipc::{LiveState, MotionSettings, ProfileSummary};
use input_engine::profile::Profile;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

/// Boxed future для object-safe trait (async-fn в trait не dyn-совместим).
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Возможности подключённого устройства: capability-driven UI
/// (нет gyro/LED — секция скрыта или задизейблена с пояснением).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capabilities {
    /// Канонический вид устройства: flydigi-v1 / xinput / switch-pro.
    pub device_kind: String,
    pub has_gyro: bool,
    pub has_led_config: bool,
    /// Есть ли отдельный LED-блоб (229/231). У Vader 2/2 Pro нет:
    /// подсветка — Basic LED в основном конфиге.
    pub has_led_blob: bool,
    /// Можно ли писать подсветку (LED-блоб у V4P/Unknown; у V2/V2P —
    /// патч Basic LED в основном конфиге через safety-модель демона).
    pub led_writable: bool,
    pub has_back_buttons: bool,
    /// Отдельная вибрация триггеров (у Apex 4 / Vader 3 Pro её нет).
    pub has_trigger_rumble: bool,
    /// Разрешена ли запись config/LED-блоба (Apex 4/V3P — только чтение).
    pub config_writable: bool,
    /// Кнопки, отсутствующие на этом устройстве (ALL_BUTTONS-имена).
    pub hidden_buttons: &'static [&'static str],
    /// Поддерживаемые `output_device` профиля.
    pub output_kinds: &'static [&'static str],
    /// Частоты хост-опроса демоном, которые можно установить (Гц);
    /// пусто — частота задана подключением/драйвером и не меняется.
    pub polling_rates_hz: &'static [u16],
    /// Можно ли менять частоту опроса (сессия демона пейсит поток).
    pub polling_mutable: bool,
}

/// Возможности по виду подключённого устройства (connected_kind из
/// `input_engine::profile::connected_kind_of`) и модели V1 из ответа
/// device info (`DeviceInfo.device_type`). None — ответа ещё не было:
/// ведём себя как с Vader 4 Pro, чтобы не менять прежнее поведение.
pub fn capabilities_for(connected_kind: &str, device_type: Option<u16>) -> Capabilities {
    match connected_kind {
        "xinput" => Capabilities {
            device_kind: "xinput".to_string(),
            has_gyro: false,
            has_led_config: false,
            has_led_blob: false,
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
            led_writable: false,
            has_back_buttons: false,
            has_trigger_rumble: false,
            config_writable: false,
            hidden_buttons: &["M1", "M2", "M3", "M4", "C", "Z", "FN"],
            output_kinds: &["xinput", "switch-pro", "native"],
            polling_rates_hz: &[],
            polling_mutable: false,
        },
        // Sony через evdev (hid-playstation): gyro/accel с узла Motion
        // Sensors есть, Flydigi-конфига и LED-подсветки нет, отдельных
        // моторов триггеров нет. Лепестки M1–M4 — только у Edge.
        "dualshock4" | "dualsense" | "dualsense-edge" => {
            let edge = connected_kind == "dualsense-edge";
            Capabilities {
                device_kind: connected_kind.to_string(),
                has_gyro: true,
                has_led_config: false,
                has_led_blob: false,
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
                // Vader 2/2 Pro: gyro двумя упакованными 12-битными осями
                // в байтах 4..6 (без accel и roll) — секция gyro работает.
                has_gyro: model.has_sensors() || model.has_packed_gyro(),
                // LED-конфиг пишется тем же блобом, что и основной: для
                // непроверенных моделей запись отключена, поэтому и
                // LED-секцию не показываем.
                has_led_config: model.config_writable(),
                has_led_blob: model.has_separate_led_blob(),
                // Подсветка пишется: LED-блобом у V4P/Unknown и патчем
                // Basic LED в основном конфиге у V2/V2P (демон маршрутизирует).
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

/// Единый интерфейс UI к бэкенду. Все методы асинхронны и не должны
/// блокировать UI-поток: реализация демона уходит в `spawn_blocking`.
pub trait DeviceBackend: Send + Sync {
    fn capabilities(&self, connected_kind: &str, device_type: Option<u16>) -> Capabilities;
    fn load_snapshot(&self) -> BoxFuture<'static, DaemonSnapshot>;
    fn load_live_state(&self) -> BoxFuture<'static, Result<LiveState, String>>;
    fn load_profile(&self) -> BoxFuture<'static, Result<(String, String), String>>;
    fn load_motion(&self) -> BoxFuture<'static, Result<MotionSettings, String>>;
    fn save_motion(
        &self,
        settings: MotionSettings,
    ) -> BoxFuture<'static, Result<MotionSettings, String>>;
    fn apply_profile(&self, toml: String) -> BoxFuture<'static, Result<String, String>>;
    fn save_profile_file(&self, toml: String) -> BoxFuture<'static, Result<String, String>>;
    fn list_profiles(&self) -> BoxFuture<'static, Result<Vec<ProfileSummary>, String>>;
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

/// Реальный бэкенд: демон FlyStation по IPC.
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
    fn load_profile(&self) -> BoxFuture<'static, Result<(String, String), String>> {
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
    fn apply_profile(&self, toml: String) -> BoxFuture<'static, Result<String, String>> {
        Box::pin(ipc_client::apply_profile(toml))
    }
    fn save_profile_file(&self, toml: String) -> BoxFuture<'static, Result<String, String>> {
        Box::pin(ipc_client::save_profile_file(toml))
    }
    fn list_profiles(&self) -> BoxFuture<'static, Result<Vec<ProfileSummary>, String>> {
        Box::pin(ipc_client::list_profiles())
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

/// Мок за тем же интерфейсом: те же реальные типы, детерминированные
/// значения (Vader 4 Pro, батарея 87%, профиль по умолчанию). Живой
/// ввод — пустой кадр; методы записи подтверждают операцию и хранят
/// профиль в памяти, чтобы сценарии UI проходили без демона.
pub struct MockBackend {
    profile_toml: std::sync::Mutex<String>,
    rumble_library: std::sync::Mutex<Vec<input_engine::rumble::RumblePattern>>,
}

impl MockBackend {
    pub fn new() -> Self {
        let mut profile = Profile::default_for_connected_kind("vader4pro");
        profile.name = "mock".to_string();
        let toml = profile.to_toml().unwrap_or_default();
        Self {
            profile_toml: std::sync::Mutex::new(toml),
            rumble_library: std::sync::Mutex::new(Vec::new()),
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
                latency_p50_us: 800,
                latency_p95_us: 1500,
                latency_max_us: 3000,
            }),
            error: None,
            profile_name: Some("mock".to_string()),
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
    fn load_profile(&self) -> BoxFuture<'static, Result<(String, String), String>> {
        let toml = self
            .profile_toml
            .lock()
            .map(|t| t.clone())
            .unwrap_or_default();
        Box::pin(async move { Ok(("mock".to_string(), toml)) })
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
    fn apply_profile(&self, toml: String) -> BoxFuture<'static, Result<String, String>> {
        Box::pin(async move {
            match Profile::from_toml(&toml) {
                Ok(p) => Ok(p.name),
                Err(e) => Err(e.to_string()),
            }
        })
    }
    fn save_profile_file(&self, toml: String) -> BoxFuture<'static, Result<String, String>> {
        if let Ok(mut slot) = self.profile_toml.lock() {
            *slot = toml.clone();
        }
        Box::pin(async move {
            match Profile::from_toml(&toml) {
                Ok(p) => Ok(p.name),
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

/// Выбор бэкенда по окружению: `FLYSTATION_UI_MOCK=1` — мок (сценарии
/// без демона/устройства), иначе реальный IPC-демон.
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
        assert!(v.hidden_buttons.is_empty());
        assert!(v.polling_mutable);
        assert_eq!(v.polling_rates_hz, &[125, 250, 500, 1000]);
        let s = capabilities_for("switch-pro", None);
        assert!(s.has_gyro && !s.has_led_config);
        assert!(s.hidden_buttons.contains(&"FN"));
    }

    #[test]
    fn v1_capabilities_follow_device_type() {
        // Vader 4 Pro (85/91/105): полный набор.
        let v4 = capabilities_for("flydigi-v1", Some(85));
        assert!(v4.has_led_config && v4.config_writable);
        assert!(v4.has_led_blob && v4.led_writable);
        assert!(v4.has_trigger_rumble);
        assert!(v4.hidden_buttons.is_empty());
        // Apex 4: нет C/Z, LED/конфиг только чтение, триггерной вибрации нет.
        let apex = capabilities_for("flydigi-v1", Some(84));
        assert_eq!(apex.hidden_buttons, &["C", "Z"]);
        assert!(!apex.has_led_config && !apex.config_writable);
        assert!(!apex.has_trigger_rumble);
        // Vader 3 Pro (80/81): C/Z есть, запись конфига и триггерная
        // вибрация не подтверждены.
        let v3 = capabilities_for("flydigi-v1", Some(80));
        assert!(v3.hidden_buttons.is_empty());
        assert!(!v3.has_led_config && !v3.config_writable);
        assert!(!v3.has_trigger_rumble);
        // Неизвестный V1-DeviceType сохраняет прежнее поведение V4P.
        let unknown = capabilities_for("flydigi-v1", Some(28));
        assert!(unknown.has_led_config && unknown.has_trigger_rumble);
        // Vader 2 Pro (22) и Vader 2 (20/21/23): C/Z есть, gyro — двумя
        // упакованными осями (секция видна и работает). Запись конфига
        // разрешена: полный блоб с read-back проверен LED-патчем на железе
        // (2026-12-13).
        for t in [22u16, 20, 21, 23] {
            let v2 = capabilities_for("flydigi-v1", Some(t));
            assert!(v2.hidden_buttons.is_empty(), "device_type={t}");
            assert!(v2.has_gyro, "device_type={t}");
            // LED-блоба нет (229 молчит), но подсветка пишется патчем
            // Basic LED основного конфига — led_writable включён.
            assert!(!v2.has_led_blob && v2.led_writable, "device_type={t}");
            assert!(v2.has_led_config && v2.config_writable, "device_type={t}");
            assert!(!v2.has_trigger_rumble, "device_type={t}");
        }
        // Sony: gyro есть, конфига/триггерной вибрации нет; лепестки — только Edge.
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
        let (name, toml) = mock.load_profile().await.expect("mock profile");
        assert_eq!(name, "mock");
        let profile = Profile::from_toml(&toml).expect("mock toml parses");
        assert!(profile.validate().is_ok());
        let applied = mock.apply_profile(toml).await.expect("mock apply");
        assert!(!applied.is_empty());
    }
}
