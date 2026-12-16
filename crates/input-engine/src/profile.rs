//! Модель профиля (serde/TOML). Черновой формат, расширяется в Фазах 3–4.

use crate::activators::{ActivatorConfig, ActivatorKind};
use crate::analog::{
    parse_zone_action, validate_zones, StickSettings, TriggerSettings, ZoneAction,
};
use crate::combos::Combo;
use crate::gyro::GyroSettings;
use crate::layers::{Shortcut, SlotHotkey, MAX_LAYERS};
use crate::rumble::{RumbleBinding, RumblePattern, MAX_RUMBLE_PATTERNS};
use crate::stick_mouse::{MouseToStickSettings, StickToMouseSettings};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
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
/// Apex 4 и Vader 3 Pro — тот же V1-протокол, но другие кнопки/сенсоры.
/// `connected_kind_of` относит их к "flydigi-v1", поэтому профили
/// взаимозаменяемы; поле `device` нужно для подписи и будущей проверки
/// модели.
pub const DEVICE_APEX4: &str = "apex4";
pub const DEVICE_VADER3PRO: &str = "vader3pro";
pub const DEVICE_VADER2PRO: &str = "vader2pro";
pub const DEVICE_VADER2: &str = "vader2";
pub const DEVICE_XINPUT: &str = "xinput";
pub const DEVICE_SWITCH_PRO: &str = "switch-pro";
/// Sony-контроллеры через evdev/hid-playstation: `device_kind` демона
/// совпадает со значением профиля (как у xinput/switch-pro).
pub const DEVICE_DUALSHOCK4: &str = "dualshock4";
pub const DEVICE_DUALSENSE: &str = "dualsense";
pub const DEVICE_DUALSENSE_EDGE: &str = "dualsense-edge";

/// Значение `device` профиля для модели V1. Неизвестную модель относим
/// к `vader4pro` (поведение до появления модели).
pub fn device_for_v1_model(model: flydigi_proto::v1::V1Model) -> &'static str {
    match model {
        flydigi_proto::v1::V1Model::Apex4 => DEVICE_APEX4,
        flydigi_proto::v1::V1Model::Vader3Pro => DEVICE_VADER3PRO,
        flydigi_proto::v1::V1Model::Vader2Pro => DEVICE_VADER2PRO,
        flydigi_proto::v1::V1Model::Vader2 => DEVICE_VADER2,
        _ => DEVICE_VADER4PRO,
    }
}

/// Тип подключённого устройства, для которого создан профиль:
/// `vader4pro`/`apex4`/`vader3pro` (и legacy `flydigi-v1`) — «flydigi-v1»,
/// `xinput` — «xinput». Неизвестное значение — None.
pub fn connected_kind_of(device: &str) -> Option<&'static str> {
    match device {
        "vader4pro" | "apex4" | "vader3pro" | "vader2pro" | "vader2" | "flydigi-v1" => {
            Some("flydigi-v1")
        }
        "xinput" => Some("xinput"),
        "switch-pro" => Some("switch-pro"),
        "dualshock4" => Some("dualshock4"),
        "dualsense" => Some("dualsense"),
        "dualsense-edge" => Some("dualsense-edge"),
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
        "dualshock4" => DEVICE_DUALSHOCK4,
        "dualsense" => DEVICE_DUALSENSE,
        "dualsense-edge" => DEVICE_DUALSENSE_EDGE,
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
    match device {
        DEVICE_VADER4PRO => "Vader 4 Pro",
        DEVICE_APEX4 => "Apex 4",
        DEVICE_VADER3PRO => "Vader 3 Pro",
        DEVICE_VADER2PRO => "Vader 2 Pro",
        DEVICE_VADER2 => "Vader 2",
        DEVICE_DUALSHOCK4 => "DualShock 4",
        DEVICE_DUALSENSE => "DualSense",
        DEVICE_DUALSENSE_EDGE => "DualSense Edge",
        _ => match connected_kind_of(device) {
            Some("xinput") => "XInput Controller",
            Some("switch-pro") => "Switch Pro Controller",
            Some(_) => "Vader 4 Pro",
            None => "другой геймпад",
        },
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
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
    /// Паттерны вибрации по имени; назначаются поверх маппингов кнопок
    /// (`Layer.rumble`). Встроенные определения перекрывают глобальную
    /// библиотеку по имени (переносимость профиля).
    #[serde(default)]
    pub rumble_patterns: Vec<RumblePattern>,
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
#[serde(deny_unknown_fields)]
pub struct RadialSector {
    pub label: String,
    pub target: String,
}

/// Radial-меню (Фаза 4b): открывается удержанием кнопки с
/// Action::Radial, сектор выбирается правым стиком, действие
/// срабатывает импульсом при отпускании кнопки.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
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
#[serde(deny_unknown_fields)]
pub struct Layer {
    pub name: String,
    #[serde(default)]
    pub map: BTreeMap<String, Action>,
    /// Активаторы по имени кнопки-источника (Фаза 4). Отсутствующая
    /// запись = обычный Start (действие пока кнопка зажата).
    #[serde(default)]
    pub activators: BTreeMap<String, ActivatorConfig>,
    /// Дополнительные действия по активаторам: несколько привязок на
    /// одну кнопку (двойное, длинное, отпускание...), каждая со своим
    /// действием. Основное действие кнопки остаётся в `map` (с
    /// legacy-активатором из `activators` или без него).
    #[serde(default)]
    pub activator_bindings: Vec<ActivatorBinding>,
    /// Вибрация поверх маппинга кнопки: кнопка → привязка паттерна.
    /// Не требует действия в `map` (паттерн может быть единственным
    /// эффектом кнопки); обычно добавляется к существующему действию.
    #[serde(default)]
    pub rumble: BTreeMap<String, RumbleBinding>,
}

/// Привязка «активатор → действие» для кнопки: срабатывание
/// активатора запускает `action` импульсом, как действие с
/// legacy-активатором в `map`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActivatorBinding {
    pub button: String,
    #[serde(default)]
    pub kind: ActivatorKind,
    #[serde(default = "default_binding_window_ms")]
    pub window_ms: u64,
    #[serde(default = "default_binding_long_ms")]
    pub long_ms: u64,
    pub action: Action,
}

fn default_binding_window_ms() -> u64 {
    300
}
fn default_binding_long_ms() -> u64 {
    500
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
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
    #[error("profile validation error: {0}")]
    Validation(String),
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

    /// Загрузка профиля из TOML: разбор с `deny_unknown_fields`,
    /// нормализация алиасов источников в канонические имена и полная
    /// валидация. Аудит 2026-12-10: раньше опечатка в поле молча
    /// откатывалась к default и при перезаписи исчезала из файла, а
    /// алиасы источников (`BTN_SOUTH`) проходили валидацию, но движок
    /// их не видел (искал только канонические имена).
    pub fn from_toml(s: &str) -> Result<Self, ProfileError> {
        let profile = Self::parse_toml(s)?;
        profile.validate().map_err(ProfileError::Validation)?;
        Ok(profile)
    }

    /// Разбор TOML без валидации: десериализация + канонизация имён кнопок +
    /// миграция legacy stick_to_mouse. Нужен, чтобы разрешить ссылки
    /// `Layer.rumble` на глобальную библиотеку паттернов ДО валидации
    /// (иначе validate отклоняет ссылку как «паттерн не найден»). После
    /// разрешения вызывающий обязан вызвать `validate`.
    pub fn parse_toml(s: &str) -> Result<Self, ProfileError> {
        let mut profile: Profile = toml::from_str(s)?;
        profile
            .canonicalize_button_names()
            .map_err(ProfileError::Validation)?;
        // Legacy stick_to_mouse (плоский источник) → независимые
        // настройки стиков до валидации.
        profile.stick_to_mouse.migrate_legacy();
        Ok(profile)
    }

    /// Разрешает ссылки `Layer.rumble` на паттерны из глобальной библиотеки:
    /// недостающие определения внедряются в `rumble_patterns`, встроенные в
    /// профиль перекрывают библиотечные по имени. Вызывается до `validate`
    /// (демон при применении/сохранении/загрузке слота, UI перед валидацией
    /// и сериализацией черновика). Ссылка, не найденная ни в профиле, ни в
    /// библиотеке, остаётся неразрешённой — её отклонит `validate`.
    pub fn resolve_rumble_library(&mut self, library: &[RumblePattern]) {
        let needed: std::collections::BTreeSet<String> = self
            .layers
            .iter()
            .flat_map(|l| l.rumble.values().map(|b| b.pattern.clone()))
            .filter(|name| !self.rumble_patterns.iter().any(|p| &p.name == name))
            .collect();
        for name in needed {
            if let Some(p) = library.iter().find(|p| p.name == name) {
                self.rumble_patterns.push(p.clone());
            }
        }
    }

    /// Нормализовать имена кнопок-источников к каноническим из
    /// `ALL_BUTTONS` (`BTN_SOUTH` → `A`, `L` → `LB`): движок смотрит
    /// источники только по каноническим именам. Конфликт двух aliased
    /// записей на одну кнопку — ошибка. Неизвестные имена оставляем
    /// как есть — их отклонит `validate`.
    pub fn canonicalize_button_names(&mut self) -> Result<(), String> {
        fn canon(src: &str) -> String {
            crate::engine::parse_button(src)
                .and_then(crate::engine::canonical_button_name)
                .map(|s| s.to_string())
                .unwrap_or_else(|| src.to_string())
        }
        for layer in &mut self.layers {
            // Предварительная проверка дублей — до изъятия карты, чтобы
            // ошибка не оставила слой с пустым map.
            {
                let mut seen = std::collections::HashSet::new();
                for src in layer.map.keys() {
                    if !seen.insert(canon(src)) {
                        return Err(format!(
                            "кнопка-источник повторяется после нормализации алиасов в слое {}: {src}",
                            layer.name
                        ));
                    }
                }
                let mut seen = std::collections::HashSet::new();
                for src in layer.activators.keys() {
                    if !seen.insert(canon(src)) {
                        return Err(format!(
                            "активатор повторяется после нормализации алиасов в слое {}: {src}",
                            layer.name
                        ));
                    }
                }
                let mut seen = std::collections::HashSet::new();
                for src in layer.rumble.keys() {
                    if !seen.insert(canon(src)) {
                        return Err(format!(
                            "вибрация повторяется после нормализации алиасов в слое {}: {src}",
                            layer.name
                        ));
                    }
                }
            }
            let mut map = BTreeMap::new();
            for (src, action) in std::mem::take(&mut layer.map) {
                let key = canon(&src);
                if map.contains_key(&key) {
                    return Err(format!(
                        "кнопка-источник повторяется после нормализации алиасов: {src} -> {key}"
                    ));
                }
                map.insert(key, action);
            }
            layer.map = map;
            let mut activators = BTreeMap::new();
            for (src, cfg) in std::mem::take(&mut layer.activators) {
                let key = canon(&src);
                if activators.contains_key(&key) {
                    return Err(format!(
                        "активатор повторяется после нормализации алиасов: {src} -> {key}"
                    ));
                }
                activators.insert(key, cfg);
            }
            layer.activators = activators;
            let mut rumble = BTreeMap::new();
            for (src, binding) in std::mem::take(&mut layer.rumble) {
                let key = canon(&src);
                if rumble.contains_key(&key) {
                    return Err(format!(
                        "вибрация повторяется после нормализации алиасов: {src} -> {key}"
                    ));
                }
                rumble.insert(key, binding);
            }
            layer.rumble = rumble;
            for binding in &mut layer.activator_bindings {
                binding.button = canon(&binding.button);
            }
        }
        if let Some(name) = &self.gyro.activation_button {
            self.gyro.activation_button = Some(canon(name));
        }
        for shortcut in &mut self.shortcuts {
            for button in &mut shortcut.buttons {
                *button = canon(button);
            }
        }
        for hotkey in &mut self.slot_hotkeys {
            for button in &mut hotkey.buttons {
                *button = canon(button);
            }
        }
        Ok(())
    }

    pub fn to_toml(&self) -> Result<String, ProfileError> {
        Ok(toml::to_string(self)?)
    }

    /// Валидация одного действия (основного или из привязки активатора).
    fn validate_action(&self, action: &Action) -> Result<(), String> {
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
                if crate::engine::parse_button(code).is_none() && !vdev::is_supported_key(code) {
                    return Err(format!("неизвестная цель Turbo: {code}"));
                }
            }
            Action::Toggle { code } => {
                if crate::engine::parse_button(code).is_none() && !vdev::is_supported_key(code) {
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
                    return Err(format!("комбо: целей должно быть 2..={MAX_CHORD_TARGETS}"));
                }
                for t in targets {
                    if !chord_target_valid(t) {
                        return Err(format!("неверная цель комбо: {t}"));
                    }
                }
            }
        }
        Ok(())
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
                if layer.name.trim().is_empty() {
                    return Err("пустое имя слоя".into());
                }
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
            // Аудит 2026-12-10: дубли номеров слотов раньше проходили
            // валидацию, а движок молча отключал ВСЕ хоткеи слотов.
            let mut slots = std::collections::HashSet::new();
            for hotkey in &self.slot_hotkeys {
                if !slots.insert(hotkey.slot) {
                    return Err(format!("хоткей слота {} задан дважды", hotkey.slot));
                }
            }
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
        {
            if self.rumble_patterns.len() > MAX_RUMBLE_PATTERNS {
                return Err(format!(
                    "паттернов вибрации не больше {MAX_RUMBLE_PATTERNS}"
                ));
            }
            let mut pattern_names = std::collections::HashSet::new();
            for pattern in &self.rumble_patterns {
                pattern.validate()?;
                if !pattern_names.insert(pattern.name.as_str()) {
                    return Err(format!("паттерн вибрации повторяется: {}", pattern.name));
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
            validate_zones(&s.zones, false)?;
        }
        for t in [&self.analog.left_trigger, &self.analog.right_trigger] {
            if !(0.0..=0.9).contains(&t.deadzone) {
                return Err("deadzone триггера вне 0.0..=0.9".into());
            }
            if !t.curve.is_valid() {
                return Err("невалидная кривая триггера".into());
            }
            validate_zones(&t.zones, true)?;
        }
        // Ссылки зон на именованные сущности: синтаксис проверен выше в
        // validate_zones, здесь — существование слоя/комбо/radial-меню,
        // как у действий кнопок (иначе зона молча молчала бы в движке).
        for zones in [
            &self.analog.left_stick.zones,
            &self.analog.right_stick.zones,
            &self.analog.left_trigger.zones,
            &self.analog.right_trigger.zones,
        ] {
            for zone in zones.iter() {
                for mapping in &zone.mappings {
                    match parse_zone_action(mapping) {
                        Some(ZoneAction::Shift(layer))
                            if !self.layers.iter().any(|l| l.name == layer) =>
                        {
                            return Err(format!(
                                "зона {}: Shift на несуществующий слой: {layer}",
                                zone.name
                            ));
                        }
                        Some(ZoneAction::Combo(name))
                            if !self.combos.iter().any(|c| c.name == name) =>
                        {
                            return Err(format!(
                                "зона {}: Combo на несуществующее комбо: {name}",
                                zone.name
                            ));
                        }
                        Some(ZoneAction::Radial(menu))
                            if !self.radial_menus.iter().any(|m| m.name == menu) =>
                        {
                            return Err(format!(
                                "зона {}: Radial на несуществующее меню: {menu}",
                                zone.name
                            ));
                        }
                        _ => {}
                    }
                }
            }
        }
        for layer in &self.layers {
            {
                // Две записи-источника на одну физическую кнопку (алиасы
                // до нормализации) — ошибка, а не молчаливый второй ключ.
                let mut seen_src: Vec<flydigi_proto::Buttons> = Vec::new();
                for src in layer.map.keys() {
                    if let Some(flag) = crate::engine::parse_button(src) {
                        if seen_src.contains(&flag) {
                            return Err(format!(
                                "кнопка-источник повторяется в слое {}: {src}",
                                layer.name
                            ));
                        }
                        seen_src.push(flag);
                    }
                }
            }
            for (src, cfg) in &layer.activators {
                let src_flag = match crate::engine::parse_button(src) {
                    Some(flag) => flag,
                    None => {
                        return Err(format!("активатор на неизвестной кнопке: {src}"));
                    }
                };
                let action = layer
                    .map
                    .iter()
                    .find(|(k, _)| crate::engine::parse_button(k) == Some(src_flag))
                    .map(|(_, a)| a);
                if action.is_none() {
                    return Err(format!("активатор без действия: {src}"));
                }
                // Аудит 2026-12-10: Shift действует удержанием, импульсная
                // семантика активаторов к нему неприменима — запрещаем,
                // вместо того чтобы молча игнорировать на этом действии.
                if matches!(action, Some(Action::Shift { .. })) {
                    return Err(format!("активатор не поддерживается для Shift-слоя: {src}"));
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
                self.validate_action(action)?;
            }
            // Привязки вибрации: кнопка известна, паттерн существует.
            // Действие в map не требуется (вибро может быть единственным
            // эффектом кнопки).
            for (src, binding) in &layer.rumble {
                if crate::engine::parse_button(src).is_none() {
                    return Err(format!("вибрация на неизвестной кнопке: {src}"));
                }
                if !self
                    .rumble_patterns
                    .iter()
                    .any(|p| p.name == binding.pattern)
                {
                    return Err(format!(
                        "вибрация {src}: паттерн не найден: {}",
                        binding.pattern
                    ));
                }
            }
        }
        // Дополнительные привязки активаторов: кнопка с действием в
        // map, вид не Start и не повторяет legacy-активатор или другую
        // привязку той же кнопки; действие валидно как у кнопки.
        for layer in &self.layers {
            let mut kinds: std::collections::BTreeMap<String, Vec<ActivatorKind>> =
                std::collections::BTreeMap::new();
            for (src, cfg) in &layer.activators {
                if cfg.kind != ActivatorKind::Start {
                    if let Some(flag) = crate::engine::parse_button(src) {
                        let canon = crate::engine::canonical_button_name(flag)
                            .unwrap_or("?")
                            .to_string();
                        kinds.entry(canon).or_default().push(cfg.kind);
                    }
                }
            }
            for binding in &layer.activator_bindings {
                let flag = match crate::engine::parse_button(&binding.button) {
                    Some(flag) => flag,
                    None => {
                        return Err(format!(
                            "активатор на неизвестной кнопке: {}",
                            binding.button
                        ));
                    }
                };
                let has_action = layer
                    .map
                    .keys()
                    .any(|k| crate::engine::parse_button(k) == Some(flag));
                if !has_action {
                    return Err(format!("активатор без действия: {}", binding.button));
                }
                if binding.kind == ActivatorKind::Start {
                    return Err(format!(
                        "{}: Start задаётся основным действием кнопки",
                        binding.button
                    ));
                }
                if matches!(binding.action, Action::Shift { .. }) {
                    return Err(format!(
                        "{}: Shift в дополнительном активаторе не поддерживается",
                        binding.button
                    ));
                }
                let cfg = ActivatorConfig {
                    kind: binding.kind,
                    window_ms: binding.window_ms,
                    long_ms: binding.long_ms,
                };
                if !cfg.is_valid() {
                    return Err(format!(
                        "невалидный активатор для {}: window_ms 1..=5000, long_ms 1..=10000",
                        binding.button
                    ));
                }
                let canon = crate::engine::canonical_button_name(flag)
                    .unwrap_or("?")
                    .to_string();
                let used = kinds.entry(canon.clone()).or_default();
                if used.contains(&binding.kind) {
                    return Err(format!(
                        "активатор {:?} задан дважды для кнопки {} в слое {}",
                        binding.kind, binding.button, layer.name
                    ));
                }
                used.push(binding.kind);
                self.validate_action(&binding.action)?;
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
                activator_bindings: Vec::new(),
                rumble: Default::default(),
            }],
            shortcuts: Default::default(),
            slot_hotkeys: Default::default(),
            combos: Default::default(),
            radial_menus: Default::default(),
            rumble_patterns: Default::default(),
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
    fn zone_named_actions_must_reference_existing_entities() {
        fn zone(mapping: &str) -> crate::analog::AnalogZone {
            crate::analog::AnalogZone {
                name: "z".into(),
                min: 0.2,
                max: 0.8,
                mappings: vec![mapping.into()],
                direction: crate::analog::ZoneDirection::Any,
            }
        }
        let mut p = Profile::default();
        // Shift на несуществующий слой, комбо и radial — ошибки.
        p.analog.left_stick.zones = vec![zone("shift:aim")];
        assert!(p.validate().is_err());
        p.analog.left_stick.zones = vec![zone("combo:reload")];
        assert!(p.validate().is_err());
        p.analog.right_trigger.zones = vec![zone("radial:menu1")];
        p.analog.left_stick.zones = vec![];
        assert!(p.validate().is_err());
        // Создаём упомянутые сущности — те же маппинги становятся валидны.
        p.layers.push(Layer {
            name: "aim".into(),
            map: Default::default(),
            activators: Default::default(),
            activator_bindings: Vec::new(),
            rumble: Default::default(),
        });
        p.combos.push(Combo {
            name: "reload".into(),
            steps: vec![crate::combos::ComboStep::PressKey {
                code: "KEY_R".into(),
            }],
            repeat: 1,
        });
        p.radial_menus.push(RadialMenu {
            name: "menu1".into(),
            sectors: vec![
                RadialSector {
                    label: "a".into(),
                    target: "key:KEY_A".into(),
                },
                RadialSector {
                    label: "b".into(),
                    target: "key:KEY_B".into(),
                },
            ],
        });
        p.analog.left_stick.zones = vec![zone("shift:aim"), zone("combo:reload")];
        p.analog.left_stick.zones[1].name = "z2".into();
        p.validate().unwrap();
        // TOML-roundtrip новых форматов зон не теряет.
        let p2 = Profile::from_toml(&p.to_toml().unwrap()).unwrap();
        assert_eq!(p, p2);
    }

    #[test]
    fn activator_bindings_validate_multi_actions_per_button() {
        use crate::activators::{ActivatorConfig, ActivatorKind};
        fn binding(button: &str, kind: ActivatorKind, action: Action) -> ActivatorBinding {
            ActivatorBinding {
                button: button.into(),
                kind,
                window_ms: 300,
                long_ms: 500,
                action,
            }
        }
        fn base() -> Profile {
            let mut p = Profile::default();
            p.layers[0].map.insert(
                "M1".into(),
                Action::Key {
                    code: "KEY_A".into(),
                },
            );
            p
        }
        let key_r = || Action::Key {
            code: "KEY_R".into(),
        };
        // Несколько разных активаторов на одну кнопку — валидно.
        let mut p = base();
        p.layers[0].activator_bindings = vec![
            binding("M1", ActivatorKind::Double, key_r()),
            binding(
                "M1",
                ActivatorKind::Long,
                Action::Key {
                    code: "KEY_T".into(),
                },
            ),
        ];
        p.validate().unwrap();
        let p2 = Profile::from_toml(&p.to_toml().unwrap()).unwrap();
        assert_eq!(p, p2);
        // Повтор вида на той же кнопке — ошибка.
        let mut p = base();
        p.layers[0].activator_bindings = vec![
            binding("M1", ActivatorKind::Double, key_r()),
            binding(
                "M1",
                ActivatorKind::Double,
                Action::Key {
                    code: "KEY_T".into(),
                },
            ),
        ];
        assert!(p.validate().is_err());
        // Вид равен legacy-активатору основного действия — ошибка.
        let mut p = base();
        p.layers[0].activators.insert(
            "M1".into(),
            ActivatorConfig {
                kind: ActivatorKind::Double,
                window_ms: 300,
                long_ms: 500,
            },
        );
        p.layers[0].activator_bindings = vec![binding("M1", ActivatorKind::Double, key_r())];
        assert!(p.validate().is_err());
        // Привязка без основного действия, Start и Shift — ошибки.
        let mut p = base();
        p.layers[0].activator_bindings = vec![binding("M2", ActivatorKind::Double, key_r())];
        assert!(p.validate().is_err());
        let mut p = base();
        p.layers[0].activator_bindings = vec![binding("M1", ActivatorKind::Start, key_r())];
        assert!(p.validate().is_err());
        let mut p = base();
        p.layers[0].activator_bindings = vec![binding(
            "M1",
            ActivatorKind::Long,
            Action::Shift {
                layer: "base".into(),
            },
        )];
        assert!(p.validate().is_err());
        // Параметры и цель действия проверяются как у основного.
        let mut p = base();
        let mut bad = binding("M1", ActivatorKind::Double, key_r());
        bad.window_ms = 0;
        p.layers[0].activator_bindings = vec![bad];
        assert!(p.validate().is_err());
        let mut p = base();
        p.layers[0].activator_bindings = vec![binding(
            "M1",
            ActivatorKind::Double,
            Action::Key {
                code: "KEY_NOPE".into(),
            },
        )];
        assert!(p.validate().is_err());
        // Неизвестная кнопка-источник — ошибка.
        let mut p = base();
        p.layers[0].activator_bindings = vec![binding("NOPE", ActivatorKind::Double, key_r())];
        assert!(p.validate().is_err());
    }

    #[test]
    fn legacy_stick_to_mouse_migrates_to_source_side() {
        // Старый плоский формат одного источника.
        let legacy = "name = \"t\"\ndevice = \"vader4pro\"\n[[layers]]\nname = \"base\"\n[stick_to_mouse]\nenabled = true\nsource = \"left\"\nsensitivity_x = 2000.0\ndeadzone = 0.2\n";
        let p = Profile::from_toml(legacy).unwrap();
        assert!(p.stick_to_mouse.left.enabled);
        assert_eq!(p.stick_to_mouse.left.sensitivity_x, 2000.0);
        assert_eq!(p.stick_to_mouse.left.deadzone, 0.2);
        assert_eq!(p.stick_to_mouse.right, Default::default());
        assert!(!p.stick_to_mouse.enabled);
        // Сериализация пишет только вложенные стороны, roundtrip стабилен.
        let s = p.to_toml().unwrap();
        assert!(s.contains("[stick_to_mouse.left]"), "{s}");
        assert!(s.contains("[stick_to_mouse.right]"), "{s}");
        let p2 = Profile::from_toml(&s).unwrap();
        assert_eq!(p, p2);
        // Новый вложенный формат.
        let current = "name = \"t\"\ndevice = \"vader4pro\"\n[[layers]]\nname = \"base\"\n[stick_to_mouse.right]\nenabled = true\nsensitivity_y = 800.0\n";
        let p = Profile::from_toml(current).unwrap();
        assert!(p.stick_to_mouse.right.enabled);
        assert_eq!(p.stick_to_mouse.right.sensitivity_y, 800.0);
        assert!(!p.stick_to_mouse.left.enabled);
        // Опечатка в legacy-полях отклоняется (deny_unknown_fields).
        let typo = "name = \"t\"\ndevice = \"vader4pro\"\n[[layers]]\nname = \"base\"\n[stick_to_mouse]\nsensitvity_x = 2.0\n";
        assert!(Profile::from_toml(typo).is_err());
    }

    #[test]
    fn from_toml_rejects_unknown_fields() {
        // Аудит 2026-12-10: опечатка в поле тихо откатывалась к default
        // и терялась при перезаписи. Теперь deny_unknown_fields.
        let base = "name = \"t\"\ndevice = \"vader4pro\"\n[[layers]]\nname = \"base\"\n";
        assert!(Profile::from_toml(base).is_ok());
        let typo_top = format!("{base}unknown_top_field = true\n");
        assert!(Profile::from_toml(&typo_top).is_err());
        let typo_gyro = format!("{base}[gyro]\nsensitvity_x = 2.0\n");
        assert!(Profile::from_toml(&typo_gyro).is_err());
        let typo_zone = format!(
            "{base}[analog.left_stick]\n[[analog.left_stick.zones]]\nname = \"w\"\nmin = 0.1\nmax = 0.5\nmappings = []\nunknown_zone_field = 1\n"
        );
        assert!(Profile::from_toml(&typo_zone).is_err());
    }

    #[test]
    fn from_toml_rejects_invalid_profiles() {
        // Валидация выполняется самой загрузкой, а не «где-нибудь потом».
        let bad_deadzone = "name = \"t\"\ndevice = \"vader4pro\"\n[[layers]]\nname = \"base\"\n[analog.left_stick]\ndeadzone = 2.0\n";
        assert!(Profile::from_toml(bad_deadzone).is_err());
        let empty_layer_name = "name = \"t\"\ndevice = \"vader4pro\"\n[[layers]]\nname = \"\"\n";
        assert!(Profile::from_toml(empty_layer_name).is_err());
    }

    #[test]
    fn rumble_library_ref_resolves_before_validate() {
        // Регрессия: ссылка на библиотечный паттерн отклонялась как «паттерн
        // не найден», т.к. from_toml валидировал ДО разрешения ссылок.
        let toml = "name = \"t\"\ndevice = \"vader4pro\"\n[[layers]]\nname = \"base\"\n[layers.rumble.RT]\npattern = \"recoil\"\nmode = \"while_held\"\n";
        // Без разрешения загрузка отклоняет ссылку.
        assert!(Profile::from_toml(toml).is_err());
        // parse без валидации проходит; разрешение внедряет паттерн.
        let mut p = Profile::parse_toml(toml).unwrap();
        assert!(p.rumble_patterns.is_empty());
        let lib = vec![RumblePattern {
            name: "recoil".into(),
            steps: vec![crate::rumble::RumbleStep::Rumble {
                left: 200,
                right: 200,
                left_trigger: 0,
                right_trigger: 0,
                duration_ms: 60,
            }],
            looped: true,
        }];
        p.resolve_rumble_library(&lib);
        assert_eq!(p.rumble_patterns.len(), 1);
        p.validate().unwrap();
        // Повторное разрешение не дублирует (встроенный перекрывает).
        p.resolve_rumble_library(&lib);
        assert_eq!(p.rumble_patterns.len(), 1);
    }

    #[test]
    fn rumble_binding_key_canonicalized() {
        // Алиас источника в привязке вибрации нормализуется как в map.
        let toml = "name = \"t\"\ndevice = \"vader4pro\"\n[[layers]]\nname = \"base\"\n[layers.rumble.BTN_SOUTH]\npattern = \"x\"\nmode = \"while_held\"\n";
        let p = Profile::parse_toml(toml).unwrap();
        assert!(p.layers[0].rumble.contains_key("A"));
        assert!(!p.layers[0].rumble.contains_key("BTN_SOUTH"));
    }

    #[test]
    fn duplicate_slot_hotkeys_rejected() {
        // Аудит: дубли слотов проходили валидацию, движок молча отключал все.
        let p = Profile {
            slot_hotkeys: vec![
                SlotHotkey {
                    slot: 1,
                    buttons: vec!["LB".into(), "RB".into()],
                },
                SlotHotkey {
                    slot: 1,
                    buttons: vec!["START".into(), "BACK".into()],
                },
            ],
            ..Profile::default()
        };
        assert!(p.validate().is_err());
    }

    #[test]
    fn activator_on_shift_rejected() {
        // Аудит: активатор на Shift молча игнорировался движком.
        let mut p = Profile::default();
        p.layers.push(Layer {
            name: "aim".into(),
            map: Default::default(),
            activators: Default::default(),
            activator_bindings: Vec::new(),
            rumble: Default::default(),
        });
        p.layers[0].map.insert(
            "C".into(),
            Action::Shift {
                layer: "aim".into(),
            },
        );
        p.layers[0].activators.insert(
            "C".into(),
            ActivatorConfig {
                kind: crate::activators::ActivatorKind::Double,
                window_ms: 300,
                long_ms: 500,
            },
        );
        assert!(p.validate().is_err());
    }

    #[test]
    fn profile_device_matching() {
        assert!(profile_matches_connected("vader4pro", "flydigi-v1"));
        assert!(profile_matches_connected("flydigi-v1", "flydigi-v1"));
        assert!(profile_matches_connected("apex4", "flydigi-v1"));
        assert!(profile_matches_connected("vader3pro", "flydigi-v1"));
        assert!(profile_matches_connected("xinput", "xinput"));
        assert!(profile_matches_connected("switch-pro", "switch-pro"));
        assert!(!profile_matches_connected("vader4pro", "xinput"));
        assert!(!profile_matches_connected("apex4", "xinput"));
        assert!(!profile_matches_connected("switch-pro", "xinput"));
        assert!(!profile_matches_connected("xinput", "switch-pro"));
        assert!(!profile_matches_connected("xinput", "flydigi-v1"));
        assert!(profile_matches_connected("vader4pro", ""));
        assert!(can_apply_to_connected("vader4pro", "flydigi-v1"));
        assert!(can_apply_to_connected("apex4", "flydigi-v1"));
        assert!(!can_apply_to_connected("vader4pro", "xinput"));
        assert!(!can_apply_to_connected("vader4pro", ""));
        assert_eq!(device_label("vader4pro"), "Vader 4 Pro");
        assert_eq!(device_label("apex4"), "Apex 4");
        assert_eq!(device_label("vader3pro"), "Vader 3 Pro");
        assert_eq!(device_label("vader2pro"), "Vader 2 Pro");
        assert_eq!(device_label("vader2"), "Vader 2");
        assert!(profile_matches_connected("dualsense", "dualsense"));
        assert!(profile_matches_connected("dualshock4", "dualshock4"));
        assert!(profile_matches_connected(
            "dualsense-edge",
            "dualsense-edge"
        ));
        assert!(!profile_matches_connected("dualsense", "dualshock4"));
        assert!(!can_apply_to_connected("dualsense", "flydigi-v1"));
        assert_eq!(device_label("dualsense"), "DualSense");
        assert_eq!(device_label("dualshock4"), "DualShock 4");
        assert_eq!(device_label("dualsense-edge"), "DualSense Edge");
        assert_eq!(default_device_for_connected_kind("dualsense"), "dualsense");
        assert_eq!(
            default_device_for_connected_kind("dualshock4"),
            "dualshock4"
        );
        assert_eq!(
            default_device_for_connected_kind("dualsense-edge"),
            "dualsense-edge"
        );
        assert!(profile_matches_connected("vader2pro", "flydigi-v1"));
        assert!(can_apply_to_connected("vader2pro", "flydigi-v1"));
        assert_eq!(device_label("xinput"), "XInput Controller");
        assert_eq!(device_label("switch-pro"), "Switch Pro Controller");
        assert_eq!(default_device_for_connected_kind("xinput"), "xinput");
        assert_eq!(
            default_device_for_connected_kind("switch-pro"),
            "switch-pro"
        );
        assert_eq!(default_device_for_connected_kind("flydigi-v1"), "vader4pro");
        assert_eq!(
            device_for_v1_model(flydigi_proto::v1::V1Model::Apex4),
            "apex4"
        );
        assert_eq!(
            device_for_v1_model(flydigi_proto::v1::V1Model::Vader3Pro),
            "vader3pro"
        );
        assert_eq!(
            device_for_v1_model(flydigi_proto::v1::V1Model::Vader4Pro),
            "vader4pro"
        );
        assert_eq!(
            device_for_v1_model(flydigi_proto::v1::V1Model::Vader2Pro),
            "vader2pro"
        );
        assert_eq!(
            device_for_v1_model(flydigi_proto::v1::V1Model::Vader2),
            "vader2"
        );
    }
}
