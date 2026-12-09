//! Модель профиля (serde/TOML). Черновой формат, расширяется в Фазах 3–4.

use crate::activators::ActivatorConfig;
use crate::analog::{validate_zones, StickSettings, TriggerSettings};
use crate::combos::Combo;
use crate::gyro::GyroSettings;
use crate::layers::{Shortcut, SlotHotkey, MAX_LAYERS};
use crate::stick_mouse::{MouseToStickSettings, StickToMouseSettings};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct AnalogSettings {
    #[serde(default)]
    pub left_stick: StickSettings,
    #[serde(default)]
    pub right_stick: StickSettings,
    #[serde(default)]
    pub left_trigger: TriggerSettings,
    #[serde(default)]
    pub right_trigger: TriggerSettings,
}

/// Значения поля `device` профиля и соответствующие им типы
/// подключённого устройства (`DaemonStatus.device_kind`).
pub const DEVICE_VADER4PRO: &str = "vader4pro";
pub const DEVICE_XINPUT: &str = "xinput";
pub const DEVICE_SWITCH_PRO: &str = "switch-pro";

/// Тип подключённого устройства, для которого создан профиль:
/// `vader4pro` (и legacy `flydigi-v1`) — «flydigi-v1», `xinput` —
/// «xinput». Неизвестное значение — None.
pub fn connected_kind_of(device: &str) -> Option<&'static str> {
    match device {
        "vader4pro" | "flydigi-v1" => Some("flydigi-v1"),
        "xinput" => Some("xinput"),
        "switch-pro" => Some("switch-pro"),
        _ => None,
    }
}

/// Совместим ли профиль с подключённым геймпадом этого типа.
/// Пустой connected_kind (геймпад не подключён) — конфликта нет:
/// профиль можно просматривать и редактировать. Применять к железу
/// можно только при подключённом устройстве — см. `can_apply_to_connected`.
pub fn profile_matches_connected(device: &str, connected_kind: &str) -> bool {
    if connected_kind.is_empty() {
        return true;
    }
    match connected_kind_of(device) {
        Some(kind) => kind == connected_kind,
        None => device == connected_kind,
    }
}

/// Можно ли прямо сейчас применить профиль к подключённому железу:
/// устройство должно быть подключено и совпадать по типу.
pub fn can_apply_to_connected(device: &str, connected_kind: &str) -> bool {
    !connected_kind.is_empty() && profile_matches_connected(device, connected_kind)
}

/// Значение `device` для нового профиля под подключённый тип.
pub fn default_device_for_connected_kind(connected_kind: &str) -> &'static str {
    match connected_kind {
        "xinput" => DEVICE_XINPUT,
        "switch-pro" => DEVICE_SWITCH_PRO,
        _ => DEVICE_VADER4PRO,
    }
}

/// Значения поля `output_device` профиля: стандарт виртуального пада.
pub const OUTPUT_XINPUT: &str = "xinput";
pub const OUTPUT_SWITCH_PRO: &str = "switch-pro";
/// Родной режим: виртуального пада нет, физический геймпад остаётся
/// в своём исходном стандарте, профиль добавляет клавиатуру/мышь.
pub const OUTPUT_NATIVE: &str = "native";

/// Человекочитаемая подпись стандарта выхода для UI.
pub fn output_device_label(output: &str) -> &'static str {
    match output {
        OUTPUT_SWITCH_PRO => "Switch Pro Controller",
        OUTPUT_NATIVE => "Родной режим (без виртуального пада)",
        _ => "XInput Controller",
    }
}

/// Модель виртуального пада для значения output_device.
pub fn output_pad_model(output: &str) -> vdev::PadModel {
    match output {
        OUTPUT_SWITCH_PRO => vdev::PadModel::SwitchPro,
        _ => vdev::PadModel::Xbox360,
    }
}

/// Родной режим вывода: виртуального пада нет, физический геймпад
/// остаётся виден играм в своём исходном стандарте (для Vader 4 Pro —
/// DirectInput), а профиль добавляет только клавиатуру/мышь поверх.
/// output_pad_model для native не вызывается.
pub fn is_native_output(output: &str) -> bool {
    output == OUTPUT_NATIVE
}

/// Человекочитаемая подпись типа геймпада профиля для UI.
pub fn device_label(device: &str) -> &'static str {
    match connected_kind_of(device) {
        Some("xinput") => "XInput Controller",
        Some("switch-pro") => "Switch Pro Controller",
        Some(_) => "Vader 4 Pro",
        None => "другой геймпад",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    pub device: String,
    /// Стандарт виртуального пада, который видят игры: "xinput",
    /// "switch-pro" или "native" (родной режим без виртуального пада).
    /// Не зависит от device входа — любой вход может работать как
    /// любой выход. Старые профили без поля — xinput.
    #[serde(default = "default_output_device")]
    pub output_device: String,
    #[serde(default)]
    pub layers: Vec<Layer>,
    #[serde(default)]
    pub analog: AnalogSettings,
    /// Шорткаты 2–4 кнопки (Фаза 4), например `slot:2`.
    #[serde(default)]
    pub shortcuts: Vec<Shortcut>,
    /// Хоткеи слотов профилей 1..=4 (Фаза 4).
    #[serde(default)]
    pub slot_hotkeys: Vec<SlotHotkey>,
    /// Комбо/макросы по имени (Фаза 4); Action::Combo ссылается на них.
    #[serde(default)]
    pub combos: Vec<Combo>,
    /// Radial-меню по имени (Фаза 4b); Action::Radial ссылается на них.
    #[serde(default)]
    pub radial_menus: Vec<RadialMenu>,
    /// Gyro→mouse/stick, flick stick и виртуальный gyro (Фаза 4).
    #[serde(default)]
    pub gyro: GyroSettings,
    /// Stick→mouse: отклонение стика двигает курсор (Фаза 4).
    #[serde(default)]
    pub stick_to_mouse: StickToMouseSettings,
    /// Mouse→stick: дельты физической мыши двигают виртуальный стик (Фаза 4).
    #[serde(default)]
    pub mouse_to_stick: MouseToStickSettings,
    /// Общий уровень вибрации, 0..=100 %: масштабирует игровую FF
    /// и rumble комбо в микшере демона.
    #[serde(default = "default_rumble_level")]
    pub rumble_level: u8,
}

fn default_rumble_level() -> u8 {
    100
}

fn default_output_device() -> String {
    OUTPUT_XINPUT.to_string()
}

/// Минимум и максимум секторов radial-меню.
pub const MIN_RADIAL_SECTORS: usize = 2;
pub const MAX_RADIAL_SECTORS: usize = 8;

/// Один сектор radial-меню: подпись для оверлея и цель в формате
/// маппингов зон — `key:KEY_…`, `button:A`, `mouse:BTN_…`,
/// плюс `combo:<имя макроса>`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RadialSector {
    pub label: String,
    pub target: String,
}

/// Radial-меню (Фаза 4b): открывается удержанием кнопки с
/// Action::Radial, сектор выбирается правым стиком, действие
/// срабатывает импульсом при отпускании кнопки.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RadialMenu {
    pub name: String,
    #[serde(default)]
    pub sectors: Vec<RadialSector>,
}

impl RadialMenu {
    pub fn validate(&self, combos: &[Combo]) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("пустое имя radial-меню".into());
        }
        if !(MIN_RADIAL_SECTORS..=MAX_RADIAL_SECTORS).contains(&self.sectors.len()) {
            return Err(format!(
                "radial-меню {}: секторов должно быть {MIN_RADIAL_SECTORS}..={MAX_RADIAL_SECTORS}",
                self.name
            ));
        }
        for sector in &self.sectors {
            if sector.label.trim().is_empty() {
                return Err(format!("radial-меню {}: пустая подпись сектора", self.name));
            }
            if let Some(name) = sector.target.strip_prefix("combo:") {
                if !combos.iter().any(|c| c.name == name) {
                    return Err(format!(
                        "radial-меню {}: сектор на несуществующий макрос: {name}",
                        self.name
                    ));
                }
            } else if !chord_target_valid(&sector.target) {
                return Err(format!(
                    "radial-меню {}: неверная цель сектора: {}",
                    self.name, sector.target
                ));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Layer {
    pub name: String,
    #[serde(default)]
    pub map: BTreeMap<String, Action>,
    /// Активаторы по имени кнопки-источника (Фаза 4). Отсутствующая
    /// запись = обычный Start (действие пока кнопка зажата).
    #[serde(default)]
    pub activators: BTreeMap<String, ActivatorConfig>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    Button {
        code: String,
    },
    Key {
        code: String,
    },
    Shift {
        layer: String,
    },
    Combo {
        name: String,
    },
    /// Radial-меню: пока кнопка зажата — меню открыто, сектор —
    /// правым стиком; при отпускании действие сектора — импульсом.
    Radial {
        menu: String,
    },
    /// Гироскоп: переключить главный выключатель gyro (по фронту нажатия).
    GyroToggle,
    /// Гироскоп: включить главный выключатель gyro.
    GyroOn,
    /// Гироскоп: выключить главный выключатель gyro.
    GyroOff,
    Turbo {
        code: String,
        rate_hz: u32,
    },
    Toggle {
        code: String,
    },
    MouseButton {
        button: String,
    },
    /// Комбо: одновременное нажатие 2–4 целей (клавиши/кнопки пада/мыши),
    /// пока зажата кнопка-источник. Цели — строки с префиксом
    /// `key:KEY_…`, `button:A`, `mouse:BTN_…` (как маппинги зон).
    Chord {
        targets: Vec<String>,
    },
}

/// Максимум целей в комбо (одновременное нажатие).
pub const MAX_CHORD_TARGETS: usize = 4;

/// Разбор цели комбо/зоны: префикс `key:`/`button:`/`mouse:` → код.
/// Возвращает (вид, код); незнакомый префикс — None.
pub fn parse_target(mapping: &str) -> Option<(&str, &str)> {
    if let Some(code) = mapping.strip_prefix("key:") {
        Some(("key", code))
    } else if let Some(code) = mapping.strip_prefix("button:") {
        Some(("button", code))
    } else if let Some(code) = mapping.strip_prefix("mouse:") {
        Some(("mouse", code))
    } else {
        None
    }
}

/// Валидность одной цели комбо (префикс + известный код).
pub fn chord_target_valid(mapping: &str) -> bool {
    match parse_target(mapping) {
        Some(("key", code)) => vdev::is_supported_key(code),
        Some(("button", code)) => crate::engine::parse_button(code).is_some(),
        Some(("mouse", code)) => vdev::is_supported_mouse_button(code),
        _ => false,
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ProfileError {
    #[error("TOML parse error: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("TOML serialize error: {0}")]
    Serialize(#[from] toml::ser::Error),
}

impl Profile {
    /// Passthrough-профиль по умолчанию для подключённого типа
    /// геймпада: device соответствует типу, чтобы черновик в UI
    /// можно было применить к этому геймпаду.
    pub fn default_for_connected_kind(connected_kind: &str) -> Self {
        Self {
            device: default_device_for_connected_kind(connected_kind).to_string(),
            ..Self::default()
        }
    }

    pub fn from_toml(s: &str) -> Result<Self, ProfileError> {
        Ok(toml::from_str(s)?)
    }

    pub fn to_toml(&self) -> Result<String, ProfileError> {
        Ok(toml::to_string(self)?)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("пустое имя профиля".into());
        }
        if self.device.trim().is_empty() {
            return Err("пустое поле device".into());
        }
        if !matches!(
            self.output_device.as_str(),
            OUTPUT_XINPUT | OUTPUT_SWITCH_PRO | OUTPUT_NATIVE
        ) {
            return Err(format!(
                "неизвестный output_device: {} (ожидается xinput, switch-pro или native)",
                self.output_device
            ));
        }
        if self.rumble_level > 100 {
            return Err("общий уровень вибрации должен быть 0..=100".into());
        }
        if self.layers.is_empty() {
            return Err("профиль без слоёв".into());
        }
        if self.layers.len() > MAX_LAYERS {
            return Err(format!("слоёв не больше {MAX_LAYERS}"));
        }
        {
            let mut names = std::collections::HashSet::new();
            for layer in &self.layers {
                if !names.insert(layer.name.as_str()) {
                    return Err(format!("слой повторяется: {}", layer.name));
                }
            }
        }
        for shortcut in &self.shortcuts {
            shortcut.validate()?;
        }
        for hotkey in &self.slot_hotkeys {
            hotkey.validate()?;
        }
        {
            let mut combo_names = std::collections::HashSet::new();
            for combo in &self.combos {
                combo.validate()?;
                if !combo_names.insert(combo.name.as_str()) {
                    return Err(format!("комбо повторяется: {}", combo.name));
                }
            }
        }
        {
            let mut menu_names = std::collections::HashSet::new();
            for menu in &self.radial_menus {
                menu.validate(&self.combos)?;
                if !menu_names.insert(menu.name.as_str()) {
                    return Err(format!("radial-меню повторяется: {}", menu.name));
                }
            }
        }
        if !self.gyro.is_valid() {
            return Err("невалидные настройки gyro".into());
        }
        if !self.stick_to_mouse.is_valid() {
            return Err("невалидные настройки stick_to_mouse".into());
        }
        if !self.mouse_to_stick.is_valid() {
            return Err("невалидные настройки mouse_to_stick".into());
        }
        for s in [&self.analog.left_stick, &self.analog.right_stick] {
            if !(0.0..=0.9).contains(&s.deadzone) {
                return Err("deadzone стика вне 0.0..=0.9".into());
            }
            if !s.curve.is_valid() {
                return Err("невалидная кривая стика".into());
            }
            validate_zones(&s.zones)?;
        }
        for t in [&self.analog.left_trigger, &self.analog.right_trigger] {
            if !(0.0..=0.9).contains(&t.deadzone) {
                return Err("deadzone триггера вне 0.0..=0.9".into());
            }
            if !t.curve.is_valid() {
                return Err("невалидная кривая триггера".into());
            }
            validate_zones(&t.zones)?;
        }
        for layer in &self.layers {
            for (src, cfg) in &layer.activators {
                if crate::engine::parse_button(src).is_none() {
                    return Err(format!("активатор на неизвестной кнопке: {src}"));
                }
                if !layer.map.contains_key(src) {
                    return Err(format!("активатор без действия: {src}"));
                }
                if !cfg.is_valid() {
                    return Err(format!(
                        "невалидный активатор для {src}: window_ms 1..=5000, long_ms 1..=10000"
                    ));
                }
            }
            for (src, action) in &layer.map {
                if crate::engine::parse_button(src).is_none() {
                    return Err(format!("неизвестная кнопка-источник: {src}"));
                }
                match action {
                    Action::Button { code } => {
                        // none/mute/пусто — глушение источника (как в движке).
                        if !code.eq_ignore_ascii_case("none")
                            && !code.eq_ignore_ascii_case("mute")
                            && !code.is_empty()
                            && crate::engine::parse_button(code).is_none()
                        {
                            return Err(format!("неизвестная кнопка-цель: {code}"));
                        }
                    }
                    Action::Key { code } => {
                        if !vdev::is_supported_key(code) {
                            return Err(format!("неподдерживаемый код клавиши: {code}"));
                        }
                    }
                    Action::MouseButton { button } => {
                        if !vdev::is_supported_mouse_button(button) {
                            return Err(format!("неподдерживаемая кнопка мыши: {button}"));
                        }
                    }
                    Action::Turbo { code, rate_hz } => {
                        if *rate_hz == 0 || *rate_hz > 50 {
                            return Err("Turbo rate_hz должен быть 1..=50".into());
                        }
                        if crate::engine::parse_button(code).is_none()
                            && !vdev::is_supported_key(code)
                        {
                            return Err(format!("неизвестная цель Turbo: {code}"));
                        }
                    }
                    Action::Toggle { code } => {
                        if crate::engine::parse_button(code).is_none()
                            && !vdev::is_supported_key(code)
                        {
                            return Err(format!("неизвестная цель Toggle: {code}"));
                        }
                    }
                    Action::Shift { layer: target } => {
                        if !self.layers.iter().any(|l| &l.name == target) {
                            return Err(format!("Shift на несуществующий слой: {target}"));
                        }
                    }
                    Action::Combo { name } => {
                        if !self.combos.iter().any(|c| &c.name == name) {
                            return Err(format!("Combo на несуществующее комбо: {name}"));
                        }
                    }
                    Action::Radial { menu } => {
                        if !self.radial_menus.iter().any(|m| &m.name == menu) {
                            return Err(format!("Radial на несуществующее меню: {menu}"));
                        }
                    }
                    Action::GyroToggle | Action::GyroOn | Action::GyroOff => {}
                    Action::Chord { targets } => {
                        if targets.len() < 2 || targets.len() > MAX_CHORD_TARGETS {
                            return Err(format!(
                                "комбо: целей должно быть 2..={MAX_CHORD_TARGETS}"
                            ));
                        }
                        for t in targets {
                            if !chord_target_valid(t) {
                                return Err(format!("неверная цель комбо: {t}"));
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let mut map = BTreeMap::new();
        map.insert(
            "M1".into(),
            Action::Key {
                code: "KEY_LEFTSHIFT".into(),
            },
        );
        map.insert(
            "M2".into(),
            Action::Turbo {
                code: "BTN_SOUTH".into(),
                rate_hz: 10,
            },
        );
        let p = Profile {
            name: "test".into(),
            device: "vader4pro".into(),
            output_device: "xinput".into(),
            analog: AnalogSettings::default(),
            layers: vec![Layer {
                name: "base".into(),
                map,
                activators: Default::default(),
            }],
            shortcuts: Default::default(),
            slot_hotkeys: Default::default(),
            combos: Default::default(),
            radial_menus: Default::default(),
            gyro: Default::default(),
            stick_to_mouse: Default::default(),
            mouse_to_stick: Default::default(),
            rumble_level: 100,
        };
        let s = p.to_toml().unwrap();
        let p2 = Profile::from_toml(&s).unwrap();
        assert_eq!(p, p2);
    }

    #[test]
    fn output_device_defaults_and_validates() {
        // Старый профиль без output_device — xinput, поведение прежнее.
        let p = Profile::from_toml(
            "name = \"old\"\ndevice = \"xinput\"\n[[layers]]\nname = \"base\"\n",
        )
        .unwrap();
        assert_eq!(p.output_device, OUTPUT_XINPUT);
        p.validate().unwrap();
        // Кросс-стандарт: вход XInput, выход Switch Pro.
        let mut p = p;
        p.output_device = OUTPUT_SWITCH_PRO.to_string();
        p.validate().unwrap();
        assert_eq!(
            output_pad_model(&p.output_device),
            vdev::PadModel::SwitchPro
        );
        let p2 = Profile::from_toml(&p.to_toml().unwrap()).unwrap();
        assert_eq!(p2.output_device, OUTPUT_SWITCH_PRO);
        // Родной режим: валиден, виртуального пада нет.
        p.output_device = OUTPUT_NATIVE.to_string();
        p.validate().unwrap();
        assert!(is_native_output(&p.output_device));
        let p3 = Profile::from_toml(&p.to_toml().unwrap()).unwrap();
        assert_eq!(p3.output_device, OUTPUT_NATIVE);
        // Неизвестный стандарт выхода отклоняется валидацией.
        p.output_device = "dualshock4".to_string();
        assert!(p.validate().is_err());
    }

    #[test]
    fn example_profiles_parse_and_validate() {
        for text in [
            include_str!("../../../profiles/default.toml"),
            include_str!("../../../profiles/fps.toml"),
            include_str!("../../../profiles/advanced.toml"),
        ] {
            let p = Profile::from_toml(text).unwrap();
            p.validate().unwrap();
            assert!(!p.layers.is_empty());
        }
    }

    #[test]
    fn chord_validation_and_roundtrip() {
        let mut p = Profile::default();
        p.layers[0].map.insert(
            "M1".into(),
            Action::Chord {
                targets: vec!["key:KEY_LEFTCTRL".into(), "key:KEY_C".into()],
            },
        );
        p.validate().unwrap();
        let p2 = Profile::from_toml(&p.to_toml().unwrap()).unwrap();
        assert_eq!(p, p2);
        // Одна цель — мало, пять — много, неизвестный код — ошибка.
        for bad in [
            vec!["key:KEY_A".to_string()],
            vec![
                "key:KEY_A".to_string(),
                "key:KEY_B".to_string(),
                "key:KEY_C".to_string(),
                "key:KEY_D".to_string(),
                "key:KEY_E".to_string(),
            ],
            vec!["key:KEY_A".to_string(), "key:KEY_NOPE".to_string()],
            vec!["key:KEY_A".to_string(), "nope".to_string()],
        ] {
            p.layers[0]
                .map
                .insert("M1".into(), Action::Chord { targets: bad });
            assert!(p.validate().is_err());
        }
    }

    #[test]
    fn profile_device_matching() {
        assert!(profile_matches_connected("vader4pro", "flydigi-v1"));
        assert!(profile_matches_connected("flydigi-v1", "flydigi-v1"));
        assert!(profile_matches_connected("xinput", "xinput"));
        assert!(profile_matches_connected("switch-pro", "switch-pro"));
        assert!(!profile_matches_connected("vader4pro", "xinput"));
        assert!(!profile_matches_connected("switch-pro", "xinput"));
        assert!(!profile_matches_connected("xinput", "switch-pro"));
        assert!(!profile_matches_connected("xinput", "flydigi-v1"));
        assert!(profile_matches_connected("vader4pro", ""));
        assert!(can_apply_to_connected("vader4pro", "flydigi-v1"));
        assert!(!can_apply_to_connected("vader4pro", "xinput"));
        assert!(!can_apply_to_connected("vader4pro", ""));
        assert_eq!(device_label("vader4pro"), "Vader 4 Pro");
        assert_eq!(device_label("xinput"), "XInput Controller");
        assert_eq!(device_label("switch-pro"), "Switch Pro Controller");
        assert_eq!(default_device_for_connected_kind("xinput"), "xinput");
        assert_eq!(
            default_device_for_connected_kind("switch-pro"),
            "switch-pro"
        );
        assert_eq!(default_device_for_connected_kind("flydigi-v1"), "vader4pro");
    }
}
