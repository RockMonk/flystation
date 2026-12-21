//! Profile model (serde/TOML). Draft format, extended in Phases 3–4.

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

/// Values of the profile's `device` field and the corresponding connected
/// device types (`DaemonStatus.device_kind`).
pub const DEVICE_VADER4PRO: &str = "vader4pro";
/// Apex 4 and Vader 3 Pro use the same V1 protocol but different buttons/sensors.
/// `connected_kind_of` maps them to "flydigi-v1", so profiles are
/// interchangeable; the `device` field is needed for the label and future
/// model checks.
pub const DEVICE_APEX4: &str = "apex4";
pub const DEVICE_VADER3PRO: &str = "vader3pro";
pub const DEVICE_VADER2PRO: &str = "vader2pro";
pub const DEVICE_VADER2: &str = "vader2";
pub const DEVICE_XINPUT: &str = "xinput";
pub const DEVICE_SWITCH_PRO: &str = "switch-pro";
/// Sony controllers via evdev/hid-playstation: the daemon's `device_kind`
/// matches the profile value (as with xinput/switch-pro).
pub const DEVICE_DUALSHOCK4: &str = "dualshock4";
pub const DEVICE_DUALSENSE: &str = "dualsense";
pub const DEVICE_DUALSENSE_EDGE: &str = "dualsense-edge";

/// Profile `device` value for a V1 model. An unknown model is mapped
/// to `vader4pro` (the behavior before the model existed).
pub fn device_for_v1_model(model: flydigi_proto::v1::V1Model) -> &'static str {
    match model {
        flydigi_proto::v1::V1Model::Apex4 => DEVICE_APEX4,
        flydigi_proto::v1::V1Model::Vader3Pro => DEVICE_VADER3PRO,
        flydigi_proto::v1::V1Model::Vader2Pro => DEVICE_VADER2PRO,
        flydigi_proto::v1::V1Model::Vader2 => DEVICE_VADER2,
        _ => DEVICE_VADER4PRO,
    }
}

/// The connected device type the profile was created for:
/// `vader4pro`/`apex4`/`vader3pro` (and legacy `flydigi-v1`) — "flydigi-v1",
/// `xinput` — "xinput". An unknown value yields None.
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

/// Whether the profile is compatible with a connected gamepad of this type.
/// An empty connected_kind (no gamepad connected) means no conflict:
/// the profile can be viewed and edited. Applying it to hardware is only
/// possible with a connected device — see `can_apply_to_connected`.
pub fn profile_matches_connected(device: &str, connected_kind: &str) -> bool {
    if connected_kind.is_empty() {
        return true;
    }
    match connected_kind_of(device) {
        Some(kind) => kind == connected_kind,
        None => device == connected_kind,
    }
}

/// Whether the profile can be applied to the connected hardware right now:
/// a device must be connected and match by type.
pub fn can_apply_to_connected(device: &str, connected_kind: &str) -> bool {
    !connected_kind.is_empty() && profile_matches_connected(device, connected_kind)
}

/// The `device` value for a new profile targeting the connected type.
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

/// Values of the profile's `output_device` field: the virtual pad standard.
pub const OUTPUT_XINPUT: &str = "xinput";
pub const OUTPUT_SWITCH_PRO: &str = "switch-pro";
/// Native mode: no virtual pad, the physical gamepad stays
/// in its original standard, the profile adds keyboard/mouse.
pub const OUTPUT_NATIVE: &str = "native";

/// Human-readable label of the output standard for the UI.
pub fn output_device_label(output: &str) -> &'static str {
    match output {
        OUTPUT_SWITCH_PRO => "Switch Pro Controller",
        OUTPUT_NATIVE => "Родной режим (без виртуального пада)",
        _ => "XInput Controller",
    }
}

/// Virtual pad model for an output_device value.
pub fn output_pad_model(output: &str) -> vdev::PadModel {
    match output {
        OUTPUT_SWITCH_PRO => vdev::PadModel::SwitchPro,
        _ => vdev::PadModel::Xbox360,
    }
}

/// Native output mode: no virtual pad, the physical gamepad
/// remains visible to games in its original standard (for the Vader 4 Pro —
/// DirectInput), and the profile only adds keyboard/mouse on top.
/// output_pad_model is not called for native.
pub fn is_native_output(output: &str) -> bool {
    output == OUTPUT_NATIVE
}

/// Human-readable label of the profile's gamepad type for the UI.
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
    /// The virtual pad standard that games see: "xinput",
    /// "switch-pro", or "native" (native mode without a virtual pad).
    /// Independent of the input device — any input can work as
    /// any output. Old profiles without the field default to xinput.
    #[serde(default = "default_output_device")]
    pub output_device: String,
    #[serde(default)]
    pub layers: Vec<Layer>,
    #[serde(default)]
    pub analog: AnalogSettings,
    /// Shortcuts of 2–4 buttons (Phase 4), e.g. `slot:2`.
    #[serde(default)]
    pub shortcuts: Vec<Shortcut>,
    /// Profile slot hotkeys 1..=4 (Phase 4).
    #[serde(default)]
    pub slot_hotkeys: Vec<SlotHotkey>,
    /// Combos/macros by name (Phase 4); Action::Combo references them.
    #[serde(default)]
    pub combos: Vec<Combo>,
    /// Radial menus by name (Phase 4b); Action::Radial references them.
    #[serde(default)]
    pub radial_menus: Vec<RadialMenu>,
    /// Rumble patterns by name; assigned on top of button mappings
    /// (`Layer.rumble`). Built-in definitions override the global
    /// library by name (profile portability).
    #[serde(default)]
    pub rumble_patterns: Vec<RumblePattern>,
    /// Gyro→mouse/stick, flick stick, and virtual gyro (Phase 4).
    #[serde(default)]
    pub gyro: GyroSettings,
    /// Stick→mouse: stick deflection moves the cursor (Phase 4).
    #[serde(default)]
    pub stick_to_mouse: StickToMouseSettings,
    /// Mouse→stick: physical mouse deltas move the virtual stick (Phase 4).
    #[serde(default)]
    pub mouse_to_stick: MouseToStickSettings,
    /// Overall rumble level, 0..=100 %: scales game FF
    /// and combo rumble in the daemon's mixer.
    #[serde(default = "default_rumble_level")]
    pub rumble_level: u8,
}

fn default_rumble_level() -> u8 {
    100
}

fn default_output_device() -> String {
    OUTPUT_XINPUT.to_string()
}

/// Minimum and maximum number of radial menu sectors.
pub const MIN_RADIAL_SECTORS: usize = 2;
pub const MAX_RADIAL_SECTORS: usize = 8;

/// One radial menu sector: a label for the overlay and a target in the
/// zone mapping format — `key:KEY_…`, `button:A`, `mouse:BTN_…`,
/// plus `combo:<macro name>`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RadialSector {
    pub label: String,
    pub target: String,
}

/// Radial menu (Phase 4b): opens while a button with
/// Action::Radial is held, the sector is selected with the right stick,
/// the action fires as a pulse when the button is released.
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
    /// Activators by source button name (Phase 4). A missing
    /// entry = regular Start (action while the button is held).
    #[serde(default)]
    pub activators: BTreeMap<String, ActivatorConfig>,
    /// Additional actions via activators: several bindings per
    /// button (double, long, release...), each with its own
    /// action. The button's main action stays in `map` (with
    /// the legacy activator from `activators` or without it).
    #[serde(default)]
    pub activator_bindings: Vec<ActivatorBinding>,
    /// Rumble on top of a button mapping: button → pattern binding.
    /// Does not require an action in `map` (the pattern can be the button's
    /// only effect); usually added to an existing action.
    #[serde(default)]
    pub rumble: BTreeMap<String, RumbleBinding>,
}

/// An "activator → action" binding for a button: the activator
/// firing launches `action` as a pulse, like an action with
/// a legacy activator in `map`.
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
    /// Radial menu: while the button is held the menu is open, the sector
    /// is chosen with the right stick; on release the sector's action fires as a pulse.
    Radial {
        menu: String,
    },
    /// Gyroscope: toggle the gyro master switch (on the press edge).
    GyroToggle,
    /// Gyroscope: turn the gyro master switch on.
    GyroOn,
    /// Gyroscope: turn the gyro master switch off.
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
    /// Chord: simultaneous press of 2–4 targets (keys/pad buttons/mouse),
    /// while the source button is held. Targets are strings with the
    /// `key:KEY_…`, `button:A`, `mouse:BTN_…` prefix (like zone mappings).
    Chord {
        targets: Vec<String>,
    },
}

/// Maximum targets in a chord (simultaneous press).
pub const MAX_CHORD_TARGETS: usize = 4;

/// Parse a chord/zone target: prefix `key:`/`button:`/`mouse:` → code.
/// Returns (kind, code); an unknown prefix yields None.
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

/// Validity of a single chord target (prefix + known code).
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
    /// Default passthrough profile for the connected gamepad type:
    /// device matches the type so a draft in the UI
    /// can be applied to this gamepad.
    pub fn default_for_connected_kind(connected_kind: &str) -> Self {
        Self {
            device: default_device_for_connected_kind(connected_kind).to_string(),
            ..Self::default()
        }
    }

    /// Load a profile from TOML: parsing with `deny_unknown_fields`,
    /// normalization of source aliases to canonical names, and full
    /// validation. Audit 2026-12-10: a typo in a field used to silently
    /// fall back to the default and disappear from the file on rewrite, and
    /// source aliases (`BTN_SOUTH`) passed validation but the engine
    /// did not see them (it only looked for canonical names).
    pub fn from_toml(s: &str) -> Result<Self, ProfileError> {
        let profile = Self::parse_toml(s)?;
        profile.validate().map_err(ProfileError::Validation)?;
        Ok(profile)
    }

    /// Parse TOML without validation: deserialization + button name canonicalization +
    /// legacy stick_to_mouse migration. Needed to allow `Layer.rumble` references
    /// to the global pattern library BEFORE validation
    /// (otherwise validate rejects the reference as "pattern not found"). After
    /// resolution the caller must call `validate`.
    pub fn parse_toml(s: &str) -> Result<Self, ProfileError> {
        let mut profile: Profile = toml::from_str(s)?;
        profile
            .canonicalize_button_names()
            .map_err(ProfileError::Validation)?;
        // Legacy stick_to_mouse (flat single source) → independent
        // stick settings before validation.
        profile.stick_to_mouse.migrate_legacy();
        Ok(profile)
    }

    /// Resolves `Layer.rumble` and zone `rumble:<name>` references to patterns
    /// from the global library: missing definitions are injected into
    /// `rumble_patterns`, definitions built into the profile override library
    /// ones by name. Called before `validate` (the daemon on apply/save/slot
    /// load, the UI before validating and serializing a draft). A reference
    /// found neither in the profile nor in the library remains unresolved —
    /// `validate` will reject it.
    pub fn resolve_rumble_library(&mut self, library: &[RumblePattern]) {
        let zone_refs = [
            &self.analog.left_stick.zones,
            &self.analog.right_stick.zones,
            &self.analog.left_trigger.zones,
            &self.analog.right_trigger.zones,
        ]
        .into_iter()
        .flat_map(|zones| zones.iter())
        .flat_map(|z| z.mappings.iter())
        .filter_map(|m| m.strip_prefix("rumble:"))
        .map(|name| name.to_string());
        let needed: std::collections::BTreeSet<String> = self
            .layers
            .iter()
            .flat_map(|l| l.rumble.values().map(|b| b.pattern.clone()))
            .chain(zone_refs)
            .filter(|name| !self.rumble_patterns.iter().any(|p| &p.name == name))
            .collect();
        for name in needed {
            if let Some(p) = library.iter().find(|p| p.name == name) {
                self.rumble_patterns.push(p.clone());
            }
        }
    }

    /// Normalize source button names to the canonical ones from
    /// `ALL_BUTTONS` (`BTN_SOUTH` → `A`, `L` → `LB`): the engine looks up
    /// sources only by canonical names. A conflict of two aliased
    /// entries for one button is an error. Unknown names are left
    /// as is — `validate` will reject them.
    pub fn canonicalize_button_names(&mut self) -> Result<(), String> {
        fn canon(src: &str) -> String {
            crate::engine::parse_button(src)
                .and_then(crate::engine::canonical_button_name)
                .map(|s| s.to_string())
                .unwrap_or_else(|| src.to_string())
        }
        for layer in &mut self.layers {
            // Preliminary duplicate check — before taking the map, so an
            // error does not leave the layer with an empty map.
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

    /// Validate a single action (the main one or from an activator binding).
    fn validate_action(&self, action: &Action) -> Result<(), String> {
        match action {
            Action::Button { code } => {
                // none/mute/empty — muting the source (as in the engine).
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
            // Audit 2026-12-10: duplicate slot numbers used to pass
            // validation, and the engine silently disabled ALL slot hotkeys.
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
            if !s.outer_deadzone.is_finite()
                || s.outer_deadzone <= s.deadzone
                || s.outer_deadzone > 1.0
            {
                return Err(
                    "наружная мёртвая зона стика должна быть больше внутренней и не выше 1.0"
                        .into(),
                );
            }
            if !s.filtering.is_finite() || !(-1.0..=1.0).contains(&s.filtering) {
                return Err("фильтрация стика вне -1.0..=1.0".into());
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
            if !t.outer_deadzone.is_finite()
                || t.outer_deadzone <= t.deadzone
                || t.outer_deadzone > 1.0
            {
                return Err(
                    "наружная мёртвая зона триггера должна быть больше внутренней и не выше 1.0"
                        .into(),
                );
            }
            if !t.curve.is_valid() {
                return Err("невалидная кривая триггера".into());
            }
            validate_zones(&t.zones, true)?;
        }
        // Zone references to named entities: syntax was checked above in
        // validate_zones, here we check the existence of the layer/combo/radial menu,
        // like for button actions (otherwise the zone would silently do nothing in the engine).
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
                        Some(ZoneAction::Rumble(pattern))
                            if !self.rumble_patterns.iter().any(|p| p.name == pattern) =>
                        {
                            return Err(format!(
                                "зона {}: вибро-паттерн не найден: {pattern}",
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
                // Two source entries for one physical button (aliases
                // before normalization) are an error, not a silent second key.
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
                // Audit 2026-12-10: Shift works by holding, the pulse
                // semantics of activators do not apply to it — forbid it
                // instead of silently ignoring it on this action.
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
            // Rumble bindings: the button is known, the pattern exists.
            // An action in map is not required (rumble can be the button's
            // only effect).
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
        // Additional activator bindings: a button with an action in
        // map, a kind other than Start that does not repeat the legacy activator
        // or another binding of the same button; the action is valid like a button's.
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
        // An old profile without output_device — xinput, the behavior is unchanged.
        let p = Profile::from_toml(
            "name = \"old\"\ndevice = \"xinput\"\n[[layers]]\nname = \"base\"\n",
        )
        .unwrap();
        assert_eq!(p.output_device, OUTPUT_XINPUT);
        p.validate().unwrap();
        // Cross-standard: XInput input, Switch Pro output.
        let mut p = p;
        p.output_device = OUTPUT_SWITCH_PRO.to_string();
        p.validate().unwrap();
        assert_eq!(
            output_pad_model(&p.output_device),
            vdev::PadModel::SwitchPro
        );
        let p2 = Profile::from_toml(&p.to_toml().unwrap()).unwrap();
        assert_eq!(p2.output_device, OUTPUT_SWITCH_PRO);
        // Native mode: valid, no virtual pad.
        p.output_device = OUTPUT_NATIVE.to_string();
        p.validate().unwrap();
        assert!(is_native_output(&p.output_device));
        let p3 = Profile::from_toml(&p.to_toml().unwrap()).unwrap();
        assert_eq!(p3.output_device, OUTPUT_NATIVE);
        // An unknown output standard is rejected by validation.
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
    fn layers_guide_examples_parse_and_validate() {
        // t6 (2026-12-19): the TOML examples in docs/LAYERS.md/.en.md must
        // stay appliable — extract every ```toml block and validate the
        // union (the full example plus the zone fragment referencing its
        // layers). Keeps the guide from drifting from the engine.
        for doc in [
            include_str!("../../../docs/LAYERS.md"),
            include_str!("../../../docs/LAYERS.en.md"),
        ] {
            let mut joined = String::new();
            let mut in_block = false;
            for line in doc.lines() {
                let trimmed = line.trim_start();
                if trimmed.starts_with("```toml") {
                    in_block = true;
                    continue;
                }
                if in_block && trimmed.starts_with("```") {
                    in_block = false;
                    joined.push('\n');
                    continue;
                }
                if in_block {
                    joined.push_str(line);
                    joined.push('\n');
                }
            }
            let p = Profile::from_toml(&joined).unwrap();
            p.validate().unwrap();
            assert_eq!(p.layers.len(), 3);
            assert_eq!(p.layers[0].name, "base");
            assert!(matches!(p.layers[0].map["M1"], Action::Shift { .. }));
            // The nested Shift source lives in the parent layer (aim).
            assert!(matches!(p.layers[1].map["M2"], Action::Shift { .. }));
            assert_eq!(p.analog.left_stick.zones.len(), 1);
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
        // One target is too few, five is too many, an unknown code is an error.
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
        // Shift to a nonexistent layer, combo, and radial are errors.
        p.analog.left_stick.zones = vec![zone("shift:aim")];
        assert!(p.validate().is_err());
        p.analog.left_stick.zones = vec![zone("combo:reload")];
        assert!(p.validate().is_err());
        p.analog.right_trigger.zones = vec![zone("radial:menu1")];
        p.analog.left_stick.zones = vec![];
        assert!(p.validate().is_err());
        // Create the referenced entities — the same mappings become valid.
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
        // The TOML roundtrip does not lose the new zone formats.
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
        // Several different activators on one button are valid.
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
        // Repeating a kind on the same button is an error.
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
        // A kind equal to the main action's legacy activator is an error.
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
        // A binding without a main action, Start, and Shift are errors.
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
        // Parameters and the action target are checked like the main one's.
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
        // An unknown source button is an error.
        let mut p = base();
        p.layers[0].activator_bindings = vec![binding("NOPE", ActivatorKind::Double, key_r())];
        assert!(p.validate().is_err());
    }

    #[test]
    fn legacy_stick_to_mouse_migrates_to_source_side() {
        // The old flat single-source format.
        let legacy = "name = \"t\"\ndevice = \"vader4pro\"\n[[layers]]\nname = \"base\"\n[stick_to_mouse]\nenabled = true\nsource = \"left\"\nsensitivity_x = 2000.0\ndeadzone = 0.2\n";
        let p = Profile::from_toml(legacy).unwrap();
        assert!(p.stick_to_mouse.left.enabled);
        assert_eq!(p.stick_to_mouse.left.sensitivity_x, 2000.0);
        assert_eq!(p.stick_to_mouse.left.deadzone, 0.2);
        assert_eq!(p.stick_to_mouse.right, Default::default());
        assert!(!p.stick_to_mouse.enabled);
        // Serialization writes only the nested sides, the roundtrip is stable.
        let s = p.to_toml().unwrap();
        assert!(s.contains("[stick_to_mouse.left]"), "{s}");
        assert!(s.contains("[stick_to_mouse.right]"), "{s}");
        let p2 = Profile::from_toml(&s).unwrap();
        assert_eq!(p, p2);
        // The new nested format.
        let current = "name = \"t\"\ndevice = \"vader4pro\"\n[[layers]]\nname = \"base\"\n[stick_to_mouse.right]\nenabled = true\nsensitivity_y = 800.0\n";
        let p = Profile::from_toml(current).unwrap();
        assert!(p.stick_to_mouse.right.enabled);
        assert_eq!(p.stick_to_mouse.right.sensitivity_y, 800.0);
        assert!(!p.stick_to_mouse.left.enabled);
        // A typo in the legacy fields is rejected (deny_unknown_fields).
        let typo = "name = \"t\"\ndevice = \"vader4pro\"\n[[layers]]\nname = \"base\"\n[stick_to_mouse]\nsensitvity_x = 2.0\n";
        assert!(Profile::from_toml(typo).is_err());
    }

    #[test]
    fn from_toml_rejects_unknown_fields() {
        // Audit 2026-12-10: a typo in a field silently fell back to the default
        // and was lost on rewrite. Now deny_unknown_fields.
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
        // Validation is performed by the load itself, not "somewhere later".
        let bad_deadzone = "name = \"t\"\ndevice = \"vader4pro\"\n[[layers]]\nname = \"base\"\n[analog.left_stick]\ndeadzone = 2.0\n";
        assert!(Profile::from_toml(bad_deadzone).is_err());
        let empty_layer_name = "name = \"t\"\ndevice = \"vader4pro\"\n[[layers]]\nname = \"\"\n";
        assert!(Profile::from_toml(empty_layer_name).is_err());
        // Outer deadzone must be above the inner one and at most 1.0.
        let base = "name = \"t\"\ndevice = \"vader4pro\"\n[[layers]]\nname = \"base\"\n";
        for bad in [
            "[analog.left_stick]\ndeadzone = 0.2\nouter_deadzone = 0.1\n",
            "[analog.left_stick]\ndeadzone = 0.2\nouter_deadzone = 0.2\n",
            "[analog.right_trigger]\ndeadzone = 0.1\nouter_deadzone = 1.5\n",
            "[analog.left_stick]\nfiltering = 1.5\n",
            "[analog.right_stick]\nfiltering = -2.0\n",
        ] {
            assert!(
                Profile::from_toml(&format!("{base}{bad}")).is_err(),
                "{bad}"
            );
        }
        // A valid inner+outer pair loads.
        let good = format!("{base}[analog.right_stick]\ndeadzone = 0.1\nouter_deadzone = 0.8\n");
        let p = Profile::from_toml(&good).unwrap();
        assert_eq!(p.analog.right_stick.outer_deadzone, 0.8);
    }

    #[test]
    fn rumble_library_ref_resolves_before_validate() {
        // Regression: a reference to a library pattern was rejected as "pattern
        // not found" because from_toml validated BEFORE resolving references.
        let toml = "name = \"t\"\ndevice = \"vader4pro\"\n[[layers]]\nname = \"base\"\n[layers.rumble.RT]\npattern = \"recoil\"\nmode = \"while_held\"\n";
        // Without resolution the load rejects the reference.
        assert!(Profile::from_toml(toml).is_err());
        // parse without validation passes; resolution injects the pattern.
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
            description: None,
        }];
        p.resolve_rumble_library(&lib);
        assert_eq!(p.rumble_patterns.len(), 1);
        p.validate().unwrap();
        // Repeated resolution does not duplicate (the built-in one overrides).
        p.resolve_rumble_library(&lib);
        assert_eq!(p.rumble_patterns.len(), 1);
    }

    #[test]
    fn zone_rumble_ref_resolves_and_validates() {
        // Zone rumble (owner request 2026-12-21): a zone may reference a
        // library pattern exactly like Layer.rumble does.
        let toml = "name = \"t\"\ndevice = \"vader4pro\"\n[[layers]]\nname = \"base\"\n[[analog.left_trigger.zones]]\nname = \"rz\"\nmin = 0.5\nmax = 1.0\nmappings = [\"rumble:recoil\"]\n";
        // Without resolution the load rejects the unknown pattern.
        assert!(Profile::from_toml(toml).is_err());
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
            description: None,
        }];
        p.resolve_rumble_library(&lib);
        assert_eq!(p.rumble_patterns.len(), 1);
        p.validate().unwrap();
        // Repeated resolution does not duplicate.
        p.resolve_rumble_library(&lib);
        assert_eq!(p.rumble_patterns.len(), 1);
        // An unknown pattern is a validation error, not a silent no-op zone.
        let bad = toml.replace("rumble:recoil", "rumble:missing");
        let mut pb = Profile::parse_toml(&bad).unwrap();
        pb.resolve_rumble_library(&lib);
        assert!(pb.validate().is_err());
    }

    #[test]
    fn rumble_binding_key_canonicalized() {
        // A source alias in a rumble binding is normalized like in map.
        let toml = "name = \"t\"\ndevice = \"vader4pro\"\n[[layers]]\nname = \"base\"\n[layers.rumble.BTN_SOUTH]\npattern = \"x\"\nmode = \"while_held\"\n";
        let p = Profile::parse_toml(toml).unwrap();
        assert!(p.layers[0].rumble.contains_key("A"));
        assert!(!p.layers[0].rumble.contains_key("BTN_SOUTH"));
    }

    #[test]
    fn duplicate_slot_hotkeys_rejected() {
        // Audit: duplicate slots passed validation, the engine silently disabled all of them.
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
        // Audit: an activator on Shift was silently ignored by the engine.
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
