//! Mapping: building blocks of the workspace (UI 2.0, stage 6c.3) —
//! the layer strip, the button inspector with progressive disclosure
//! of activators and the bindings list with search. The pad
//! diagram lives in widgets/pad_diagram and is assembled in app.rs.
//! All edits go through ProfileDraft; the page only renders the profile
//! and sends LayoutMessage.

use crate::number_edit::{NumberEdit, NumberTarget};
use crate::theme;
use crate::widgets::help_tip::help_tip;
use crate::widgets::icon::{self, Icon, Tone};
use crate::widgets::number_field::number_field;
use crate::widgets::pad_diagram::{is_switch_hidden, is_xinput_hidden, PadView};
use iced::widget::{button, column, container, pick_list, row, slider, text, text_input};
use iced::{Element, Length};
use input_engine::activators::ActivatorKind;
use input_engine::engine::ALL_BUTTONS;
use input_engine::profile::{Action, Layer, Profile};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionKindChoice {
    None,
    Button,
    Key,
    MouseButton,
    Turbo,
    Toggle,
    Shift,
    /// Macro — a sequence of steps (the engine's Action::Combo).
    Combo,
    /// Chord — simultaneous press of 2–4 targets (Action::Chord).
    Chord,
    /// Radial menu — opens while the button is held (Action::Radial).
    Radial,
    /// Gyroscope: toggle on/off (Action::GyroToggle).
    GyroToggle,
    /// Gyroscope: turn on (Action::GyroOn).
    GyroOn,
    /// Gyroscope: turn off (Action::GyroOff).
    GyroOff,
}

impl ActionKindChoice {
    pub fn label(self) -> &'static str {
        match self {
            Self::None => crate::i18n::tr("Нет", "None"),
            Self::Button => crate::i18n::tr("Кнопка", "Button"),
            Self::Key => crate::i18n::tr("Клавиша", "Key"),
            Self::MouseButton => crate::i18n::tr("Мышь", "Mouse"),
            Self::Turbo => "Turbo",
            Self::Toggle => "Toggle",
            Self::Shift => "Shift",
            Self::Combo => crate::i18n::tr("Макрос", "Macro"),
            Self::Chord => crate::i18n::tr("Комбо", "Combo"),
            Self::Radial => "Radial",
            Self::GyroToggle => crate::i18n::tr("Гиро вкл/выкл", "Gyro on/off"),
            Self::GyroOn => crate::i18n::tr("Гиро вкл", "Gyro on"),
            Self::GyroOff => crate::i18n::tr("Гиро выкл", "Gyro off"),
        }
    }

    pub fn from_action(action: Option<&Action>) -> Self {
        match action {
            None => Self::None,
            Some(Action::Button { .. }) => Self::Button,
            Some(Action::Key { .. }) => Self::Key,
            Some(Action::MouseButton { .. }) => Self::MouseButton,
            Some(Action::Turbo { .. }) => Self::Turbo,
            Some(Action::Toggle { .. }) => Self::Toggle,
            Some(Action::Shift { .. }) => Self::Shift,
            Some(Action::Combo { .. }) => Self::Combo,
            Some(Action::Chord { .. }) => Self::Chord,
            Some(Action::Radial { .. }) => Self::Radial,
            Some(Action::GyroToggle) => Self::GyroToggle,
            Some(Action::GyroOn) => Self::GyroOn,
            Some(Action::GyroOff) => Self::GyroOff,
        }
    }
}

pub fn activator_label(kind: ActivatorKind) -> &'static str {
    match kind {
        ActivatorKind::Start => crate::i18n::tr("при нажатии", "on press"),
        ActivatorKind::Single => crate::i18n::tr("одиночное", "single"),
        ActivatorKind::Double => crate::i18n::tr("двойное", "double"),
        ActivatorKind::Triple => crate::i18n::tr("тройное", "triple"),
        ActivatorKind::Long => crate::i18n::tr("длинное", "long"),
        ActivatorKind::Release => crate::i18n::tr("при отпускании", "on release"),
    }
}

/// Mouse buttons accepted by the engine (`platform::parse_mouse_button`
/// and the wheel pseudo-buttons `BTN_WHEEL_*`).
pub const MOUSE_BUTTONS: [&str; 7] = [
    "BTN_LEFT",
    "BTN_RIGHT",
    "BTN_MIDDLE",
    "BTN_SIDE",
    "BTN_EXTRA",
    "BTN_WHEEL_UP",
    "BTN_WHEEL_DOWN",
];

/// Human-readable mouse button label instead of the evdev code.
pub fn mouse_button_label(code: &str) -> &str {
    match code {
        "BTN_LEFT" => crate::i18n::tr("Левая к. м.", "Left mouse"),
        "BTN_RIGHT" => crate::i18n::tr("Правая к. м.", "Right mouse"),
        "BTN_MIDDLE" => crate::i18n::tr("Средняя к. м.", "Middle mouse"),
        "BTN_SIDE" => crate::i18n::tr("Боковая 1 (M4)", "Side 1 (M4)"),
        "BTN_EXTRA" => crate::i18n::tr("Боковая 2 (M5)", "Side 2 (M5)"),
        "BTN_WHEEL_UP" => crate::i18n::tr("Колесо вверх", "Wheel up"),
        "BTN_WHEEL_DOWN" => crate::i18n::tr("Колесо вниз", "Wheel down"),
        other => other,
    }
}

/// Drop-down option: the code is stored in the profile, the label is
/// what the user sees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetChoice {
    pub value: String,
    pub label: String,
}

impl std::fmt::Display for TargetChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.label)
    }
}

/// Mouse button list with human-readable labels and the current value.
pub fn mouse_choices(current: &str) -> Vec<TargetChoice> {
    let codes = options_with_current(
        MOUSE_BUTTONS.iter().map(|s| s.to_string()).collect(),
        current,
    );
    codes
        .into_iter()
        .map(|value| TargetChoice {
            label: mouse_button_label(&value).to_string(),
            value,
        })
        .collect()
}

/// Human-readable label for a KEY_* key, for lists.
pub fn key_label(code: &str) -> String {
    let base = code.strip_prefix("KEY_").unwrap_or(code);
    match base {
        "ESC" => "Esc".into(),
        "SPACE" => crate::i18n::tr("Пробел", "Space").into(),
        "ENTER" => "Enter".into(),
        "BACKSPACE" => "Backspace".into(),
        "TAB" => "Tab".into(),
        "CAPSLOCK" => "Caps Lock".into(),
        "LEFTCTRL" => crate::i18n::tr("Ctrl (левый)", "Ctrl (left)").into(),
        "RIGHTCTRL" => crate::i18n::tr("Ctrl (правый)", "Ctrl (right)").into(),
        "LEFTSHIFT" => crate::i18n::tr("Shift (левый)", "Shift (left)").into(),
        "RIGHTSHIFT" => crate::i18n::tr("Shift (правый)", "Shift (right)").into(),
        "LEFTALT" => crate::i18n::tr("Alt (левый)", "Alt (left)").into(),
        "RIGHTALT" => crate::i18n::tr("Alt (правый)", "Alt (right)").into(),
        "LEFTMETA" => crate::i18n::tr("Super (левый)", "Super (left)").into(),
        "RIGHTMETA" => crate::i18n::tr("Super (правый)", "Super (right)").into(),
        "UP" => crate::i18n::tr("Стрелка вверх", "Up arrow").into(),
        "DOWN" => crate::i18n::tr("Стрелка вниз", "Down arrow").into(),
        "LEFT" => crate::i18n::tr("Стрелка влево", "Left arrow").into(),
        "RIGHT" => crate::i18n::tr("Стрелка вправо", "Right arrow").into(),
        "PAGEUP" => "Page Up".into(),
        "PAGEDOWN" => "Page Down".into(),
        "HOME" => "Home".into(),
        "END" => "End".into(),
        "INSERT" => "Insert".into(),
        "DELETE" => "Delete".into(),
        "MINUS" => "-".into(),
        "EQUAL" => "=".into(),
        "LEFTBRACE" => "[".into(),
        "RIGHTBRACE" => "]".into(),
        "SEMICOLON" => ";".into(),
        "APOSTROPHE" => "'".into(),
        "GRAVE" => "`".into(),
        "BACKSLASH" => "\\".into(),
        "COMMA" => ",".into(),
        "DOT" => ".".into(),
        "SLASH" => "/".into(),
        "KP0" => "NumPad 0".into(),
        "KP1" => "NumPad 1".into(),
        "KP2" => "NumPad 2".into(),
        "KP3" => "NumPad 3".into(),
        "KP4" => "NumPad 4".into(),
        "KP5" => "NumPad 5".into(),
        "KP6" => "NumPad 6".into(),
        "KP7" => "NumPad 7".into(),
        "KP8" => "NumPad 8".into(),
        "KP9" => "NumPad 9".into(),
        "KPDOT" => "NumPad .".into(),
        "KPPLUS" => "NumPad +".into(),
        "KPMINUS" => "NumPad -".into(),
        "KPASTERISK" => "NumPad *".into(),
        "KPSLASH" => "NumPad /".into(),
        "KPENTER" => "NumPad Enter".into(),
        "NUMLOCK" => "Num Lock".into(),
        _ => base.to_string(),
    }
}

/// Engine key list with human-readable labels and the current value.
pub fn key_choices(current: &str) -> Vec<TargetChoice> {
    let codes = options_with_current(
        vdev::KEY_NAMES.iter().map(|s| s.to_string()).collect(),
        current,
    );
    codes
        .into_iter()
        .map(|value| TargetChoice {
            label: key_label(&value),
            value,
        })
        .collect()
}

/// evdev pad button name → short name for the drop-down list.
pub fn short_button_name(code: &str) -> &str {
    match code {
        "BTN_SOUTH" => "A",
        "BTN_EAST" => "B",
        "BTN_WEST" => "X",
        "BTN_NORTH" => "Y",
        "BTN_TL" => "LB",
        "BTN_TR" => "RB",
        "BTN_THUMBL" => "LS",
        "BTN_THUMBR" => "RS",
        "BTN_START" => "START",
        "BTN_SELECT" => "BACK",
        "BTN_MODE" => "GUIDE",
        "BTN_TRIGGER_HAPPY1" => "M1",
        "BTN_TRIGGER_HAPPY2" => "M2",
        "BTN_TRIGGER_HAPPY3" => "M3",
        "BTN_TRIGGER_HAPPY4" => "M4",
        "BTN_TRIGGER_HAPPY5" => "C",
        "BTN_TRIGGER_HAPPY6" => "Z",
        "BTN_TL2" | "LT_DIGITAL" => "LT",
        "BTN_TR2" | "RT_DIGITAL" => "RT",
        other => other,
    }
}

/// List options including the current value even if it is not part
/// of the standard set (e.g. an unknown code from an old profile).
pub(crate) fn options_with_current(mut options: Vec<String>, current: &str) -> Vec<String> {
    if !options.iter().any(|o| o == current) {
        options.push(current.to_string());
    }
    options
}

/// Target button names per the profile's output standard (output_device):
/// Switch Pro has no M1–M4 or C/Z but has CAPTURE; XInput lacks CAPTURE too.
/// The argument is the output_device value ("xinput" / "switch-pro"),
/// not the type of the connected input.
pub fn button_names_for_kind(kind: &str) -> Vec<String> {
    ALL_BUTTONS
        .iter()
        .filter(|(name, _)| match kind {
            "xinput" => !is_xinput_hidden(name),
            "switch-pro" => !is_switch_hidden(name),
            _ => true,
        })
        .map(|(name, _)| name.to_string())
        .collect()
}

/// The "Rumble on press" block in the button inspector: a pattern on top
/// of the mapping (does not replace the action) + while_held/toggle mode.
/// Writes `Layer.rumble[button]`. Shown only if the device has rumble;
/// an empty library shows a hint to create a pattern.
pub fn rumble_overlay<'a>(
    profile: &'a Profile,
    selected: Option<&str>,
    layer_name: &str,
    library: &'a [input_engine::rumble::RumblePattern],
    has_rumble: bool,
) -> Element<'a, LayoutMessage> {
    use input_engine::rumble::RumbleMode;
    if !has_rumble {
        return column![].into();
    }
    let Some(btn) = selected else {
        return column![text(crate::i18n::tr(
            "Вибрация при нажатии: выберите кнопку на схеме",
            "Rumble on press: select a button on the diagram"
        ))
        .size(12)
        .style(theme::muted_style)]
        .into();
    };
    let binding = profile
        .layers
        .iter()
        .find(|l| l.name == layer_name)
        .and_then(|l| l.rumble.get(btn));
    let mut col =
        column![text(crate::i18n::tr("Вибрация при нажатии", "Rumble on press")).size(14)]
            .spacing(6);
    if library.is_empty() {
        col = col.push(
            text(crate::i18n::tr(
                "Создайте паттерн в разделе «Паттерны вибрации», затем назначьте его здесь",
                "Create a pattern in “Rumble patterns”, then assign it here",
            ))
            .size(12)
            .style(theme::muted_style),
        );
        return col.into();
    }
    let options: Vec<String> = library.iter().map(|p| p.name.clone()).collect();
    let current = binding.map(|b| b.pattern.clone());
    col = col.push(
        row![
            pick_list(options, current, |name| {
                LayoutMessage::SetRumblePattern(Some(name))
            })
            .placeholder(crate::i18n::tr("нет вибрации", "no rumble"))
            .text_size(13),
            button(text(crate::i18n::tr("Убрать", "Remove")).size(12))
                .style(theme::secondary_style)
                .padding([4, 10])
                .on_press(LayoutMessage::SetRumblePattern(None)),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center),
    );
    if let Some(b) = binding {
        if let Some(p) = library.iter().find(|p| p.name == b.pattern) {
            col = col.push(
                text(format!(
                    "{} · {} · {}",
                    crate::pages::rumble_patterns::pattern_preview(p),
                    p.steps.len(),
                    if p.looped {
                        crate::i18n::tr("цикл", "loop")
                    } else {
                        crate::i18n::tr("один раз", "once")
                    }
                ))
                .size(11)
                .font(theme::MONO)
                .style(theme::muted_style),
            );
        }
        col = col.push(
            row![
                button(text(crate::i18n::tr("Пока зажато", "While held")).size(12))
                    .style(theme::chip_style(b.mode == RumbleMode::WhileHeld))
                    .padding([4, 10])
                    .on_press(LayoutMessage::SetRumbleMode(RumbleMode::WhileHeld)),
                button(text("Toggle").size(12))
                    .style(theme::chip_style(b.mode == RumbleMode::Toggle))
                    .padding([4, 10])
                    .on_press(LayoutMessage::SetRumbleMode(RumbleMode::Toggle)),
            ]
            .spacing(6),
        );
        col = col.push(
            text(
                crate::i18n::tr("«Пока зажато» — играть/циклить пока кнопка нажата, стоп по отпусканию; \
                 Toggle — нажал старт, нажал ещё раз стоп.", "“While held” plays/loops while the button is pressed and stops on release; Toggle starts on one press and stops on the next."),
            )
            .size(11)
            .style(theme::muted_style),
        );
    }
    col.into()
}

#[derive(Debug, Clone)]
pub enum LayoutMessage {
    SelectButton(String),
    SelectLayer(String),
    SearchChanged(String),
    SetView(PadView),
    SetActionKind(ActionKindChoice),
    TargetChanged(String),
    StartKeyCapture,
    CancelKeyCapture,
    KeyCaptured(String),
    TurboRateChanged(f32),
    /// Slider release: commit the transient series as one undo step.
    SliderReleased,
    ActivatorKind(ActivatorKind),
    ActivatorWindow(f32),
    ActivatorLong(f32),
    ClearActivator,
    NewLayerNameChanged(String),
    CreateLayer,
    DeleteLayer,
    ClearBinding,
    ToggleAdvanced,
    /// Rumble on top of the button mapping: pattern selection (None removes it)
    /// and mode (while_held / toggle).
    SetRumblePattern(Option<String>),
    SetRumbleMode(input_engine::rumble::RumbleMode),
    /// Chord (simultaneous press): target editor.
    ChordTargetKindChanged(usize, ChordTargetKind),
    ChordTargetChanged(usize, String),
    AddChordTarget,
    DeleteChordTarget(usize),
    /// Extra activator bindings of a button (several per button).
    AddActivatorBinding,
    DeleteActivatorBinding(usize),
    BindingActivatorKind(usize, ActivatorKind),
    BindingWindow(usize, f32),
    BindingLong(usize, f32),
    BindingActionKind(usize, ActionKindChoice),
    BindingTargetChanged(usize, String),
    BindingTurboRateChanged(usize, f32),
    BindingChordTargetKindChanged(usize, usize, ChordTargetKind),
    BindingChordTargetChanged(usize, usize, String),
    BindingAddChordTarget(usize),
    BindingDeleteChordTarget(usize, usize),
    /// Manual number entry (turbo/activators): clicking the number opens
    /// a field, Enter applies.
    NumberEditStarted(NumberTarget),
    NumberTextChanged(String),
    NumberSubmitted,
}

/// Chord target kind: the engine string prefix (`key:`/`button:`/`mouse:`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChordTargetKind {
    Key,
    Button,
    Mouse,
}

impl ChordTargetKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Key => crate::i18n::tr("Клавиша", "Key"),
            Self::Button => crate::i18n::tr("Кнопка пада", "Pad button"),
            Self::Mouse => crate::i18n::tr("Мышь", "Mouse"),
        }
    }
    pub fn prefix(self) -> &'static str {
        match self {
            Self::Key => "key:",
            Self::Button => "button:",
            Self::Mouse => "mouse:",
        }
    }
    pub fn default_code(self) -> &'static str {
        match self {
            Self::Key => "KEY_A",
            Self::Button => "A",
            Self::Mouse => "BTN_LEFT",
        }
    }
    pub fn from_mapping(m: &str) -> Self {
        match input_engine::profile::parse_target(m) {
            Some(("button", _)) => Self::Button,
            Some(("mouse", _)) => Self::Mouse,
            _ => Self::Key,
        }
    }
}

impl std::fmt::Display for ChordTargetKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

pub fn action_label(action: &Action) -> String {
    match action {
        Action::Button { code } => crate::tr_format!("кнопка {code}", "button {code}"),
        Action::Key { code } => crate::tr_format!("клавиша {code}", "key {code}"),
        Action::MouseButton { button } => {
            crate::tr_format!("мышь: {}", "mouse: {}", mouse_button_label(button))
        }
        Action::Turbo { code, rate_hz } => {
            crate::tr_format!("turbo {code} {rate_hz} Гц", "turbo {code} {rate_hz} Hz")
        }
        Action::Toggle { code } => format!("toggle {code}"),
        Action::Shift { layer } => {
            crate::tr_format!("shift на слой {layer}", "shift to layer {layer}")
        }
        Action::Combo { name } => crate::tr_format!("макрос {name}", "macro {name}"),
        Action::Chord { targets } => crate::tr_format!(
            "комбо: {}",
            "combo: {}",
            targets
                .iter()
                .map(|t| target_label(t))
                .collect::<Vec<_>>()
                .join(" + ")
        ),
        Action::Radial { menu } => crate::tr_format!("radial-меню {menu}", "radial menu {menu}"),
        Action::GyroToggle => crate::i18n::tr("гиро: вкл/выкл", "gyro: on/off").to_string(),
        Action::GyroOn => crate::i18n::tr("гиро: вкл", "gyro: on").to_string(),
        Action::GyroOff => crate::i18n::tr("гиро: выкл", "gyro: off").to_string(),
    }
}

/// Human-readable target label with the prefix (`key:`/`button:`/`mouse:`).
pub fn target_label(mapping: &str) -> String {
    match input_engine::profile::parse_target(mapping) {
        Some(("key", code)) => key_label(code),
        Some(("button", code)) => short_button_name(code).to_string(),
        Some(("mouse", code)) => mouse_button_label(code).to_string(),
        _ => mapping.to_string(),
    }
}

pub fn action_target(action: &Action) -> String {
    match action {
        Action::Button { code }
        | Action::Key { code }
        | Action::Turbo { code, .. }
        | Action::Toggle { code } => code.clone(),
        Action::MouseButton { button } => button.clone(),
        Action::Shift { layer } => layer.clone(),
        Action::Combo { name } => name.clone(),
        Action::Chord { targets } => targets.join("+"),
        Action::Radial { menu } => menu.clone(),
        Action::GyroToggle => "gyro_toggle".to_string(),
        Action::GyroOn => "gyro_on".to_string(),
        Action::GyroOff => "gyro_off".to_string(),
    }
}

/// Short action label for the badge on the pad diagram.
pub fn action_badge(action: &Action) -> String {
    match action {
        Action::Button { code } => short_button_name(code).to_string(),
        Action::Key { code } => code
            .strip_prefix("KEY_")
            .unwrap_or(code)
            .chars()
            .take(5)
            .collect(),
        Action::MouseButton { button } => match button.as_str() {
            "BTN_LEFT" => "LMB".to_string(),
            "BTN_RIGHT" => "RMB".to_string(),
            "BTN_MIDDLE" => "MMB".to_string(),
            "BTN_SIDE" => "M4".to_string(),
            "BTN_EXTRA" => "M5".to_string(),
            "BTN_WHEEL_UP" => "WU".to_string(),
            "BTN_WHEEL_DOWN" => "WD".to_string(),
            other => other.trim_start_matches("BTN_").chars().take(3).collect(),
        },
        Action::Turbo { code, .. } => format!("T:{}", short_button_name(code)),
        Action::Toggle { code } => format!("Tg:{}", short_button_name(code)),
        Action::Shift { layer } => format!("Sh:{}", layer.chars().take(4).collect::<String>()),
        Action::Combo { name } => format!("Co:{}", name.chars().take(4).collect::<String>()),
        Action::Chord { targets } => format!("Ch{}", targets.len()),
        Action::Radial { menu } => format!("Rd:{}", menu.chars().take(4).collect::<String>()),
        Action::GyroToggle => "Gy~".to_string(),
        Action::GyroOn => "Gy+".to_string(),
        Action::GyroOff => "Gy-".to_string(),
    }
}

pub fn find_conflicts(profile: &Profile, layer: &Layer) -> Vec<String> {
    let mut warnings = Vec::new();
    let mut seen: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (src, action) in &layer.map {
        if let Action::Button { code } = action {
            if code.eq_ignore_ascii_case("none") {
                continue;
            }
        }
        seen.entry(action_target(action))
            .or_default()
            .push(src.clone());
    }
    for (target, srcs) in seen {
        if srcs.len() > 1 {
            warnings.push(crate::tr_format!(
                "цель {target} назначена на несколько кнопок: {}",
                "target {target} is assigned to multiple buttons: {}",
                srcs.join(", ")
            ));
        }
    }
    for (src, action) in &layer.map {
        match action {
            Action::Shift { layer: target }
                if !profile.layers.iter().any(|l| &l.name == target) =>
            {
                warnings.push(crate::tr_format!(
                    "{src}: Shift на несуществующий слой {target}",
                    "{src}: Shift to a nonexistent layer {target}"
                ));
            }
            Action::Combo { name } if !profile.combos.iter().any(|c| &c.name == name) => {
                warnings.push(crate::tr_format!(
                    "{src}: Combo на несуществующее комбо {name}",
                    "{src}: Combo to a nonexistent combo {name}"
                ));
            }
            _ => {}
        }
    }
    for src in layer.activators.keys() {
        if !layer.map.contains_key(src) {
            warnings.push(crate::tr_format!(
                "активатор без действия: {src}",
                "activator without an action: {src}"
            ));
        }
    }
    warnings
}

fn chip<'a>(label: String, active: bool, msg: LayoutMessage) -> Element<'a, LayoutMessage> {
    button(text(label).size(13))
        .style(theme::chip_style(active))
        .padding([5, 12])
        .on_press(msg)
        .into()
}

/// One chord target: kind + target from a list (+ mouse icon) + delete.
fn chord_target_row<'a>(
    i: usize,
    mapping: &'a str,
    device_kind: &str,
) -> Element<'a, LayoutMessage> {
    let kind = ChordTargetKind::from_mapping(mapping);
    let code = input_engine::profile::parse_target(mapping)
        .map(|(_, c)| c)
        .unwrap_or(mapping);
    let kind_picker = pick_list(
        vec![
            ChordTargetKind::Key,
            ChordTargetKind::Button,
            ChordTargetKind::Mouse,
        ],
        Some(kind),
        move |k| LayoutMessage::ChordTargetKindChanged(i, k),
    );
    let target_picker: Element<'a, LayoutMessage> = match kind {
        ChordTargetKind::Key => {
            let choices = key_choices(code);
            let current = choices.iter().find(|c| c.value == code).cloned();
            pick_list(choices, current, move |c| {
                LayoutMessage::ChordTargetChanged(i, c.value)
            })
            .into()
        }
        ChordTargetKind::Button => {
            let options = options_with_current(button_names_for_kind(device_kind), code);
            pick_list(options, Some(code.to_string()), move |v| {
                LayoutMessage::ChordTargetChanged(i, v)
            })
            .into()
        }
        ChordTargetKind::Mouse => {
            let choices = mouse_choices(code);
            let current = choices.iter().find(|c| c.value == code).cloned();
            row![
                icon::mouse(icon::MousePart::from_code(code), 26.0),
                pick_list(choices, current, move |c| {
                    LayoutMessage::ChordTargetChanged(i, c.value)
                }),
            ]
            .spacing(6)
            .align_y(iced::Alignment::Center)
            .into()
        }
    };
    row![
        kind_picker,
        target_picker,
        button(text(crate::i18n::tr("Удалить", "Delete")).size(12))
            .style(theme::danger_style_button)
            .padding([4, 10])
            .on_press(LayoutMessage::DeleteChordTarget(i)),
    ]
    .spacing(8)
    .align_y(iced::Alignment::Center)
    .wrap()
    .into()
}

/// Layer strip: Base + Shift layers, creating a layer copy, deletion.
pub fn layer_strip<'a>(
    profile: &'a Profile,
    layer_name: &str,
    new_layer_name: &'a str,
) -> Element<'a, LayoutMessage> {
    let mut layers_row = row![text(crate::i18n::tr("Слой", "Layer"))
        .size(13)
        .style(theme::muted_style)]
    .spacing(6)
    .align_y(iced::Alignment::Center);
    for (i, l) in profile.layers.iter().enumerate() {
        // Layer color dot (redesign: Base is cyan, Shift 1–4 use the
        // theme::layer_color palette) to the left of the layer chip.
        layers_row = layers_row.push(
            row![
                icon::dot(theme::layer_color(i), 8.0),
                chip(
                    l.name.clone(),
                    l.name == layer_name,
                    LayoutMessage::SelectLayer(l.name.clone()),
                ),
            ]
            .spacing(4)
            .align_y(iced::Alignment::Center),
        );
    }
    let is_first = profile.layers.first().map(|l| l.name.as_str()) == Some(layer_name);
    let mut strip = column![layers_row.wrap()].spacing(6);
    let mut manage = row![
        text_input(
            crate::i18n::tr("имя нового слоя", "new layer name"),
            new_layer_name
        )
        .style(theme::text_input_style)
        .on_input(LayoutMessage::NewLayerNameChanged)
        .width(Length::Fixed(160.0)),
        button(text(crate::i18n::tr("Создать слой", "Create layer")).size(13))
            .style(theme::secondary_style)
            .padding([5, 12])
            .on_press(LayoutMessage::CreateLayer),
    ]
    .spacing(6)
    .align_y(iced::Alignment::Center);
    if !is_first && profile.layers.len() > 1 {
        manage = manage.push(
            button(text(crate::i18n::tr("Удалить слой", "Delete layer")).size(13))
                .style(theme::danger_style_button)
                .padding([5, 12])
                .on_press(LayoutMessage::DeleteLayer),
        );
    }
    strip = strip.push(manage.wrap());
    strip.into()
}

/// Manual-entry number button for this page's messages.
fn nf<'a>(
    target: NumberTarget,
    display: String,
    edit: Option<&'a NumberEdit>,
) -> Element<'a, LayoutMessage> {
    number_field(
        target.clone(),
        display,
        edit,
        LayoutMessage::NumberEditStarted(target),
        LayoutMessage::NumberTextChanged,
        LayoutMessage::NumberSubmitted,
    )
}

/// One chord target of an activator binding: kind + target + delete.
fn binding_chord_target_row<'a>(
    bi: usize,
    i: usize,
    mapping: &'a str,
    device_kind: &str,
) -> Element<'a, LayoutMessage> {
    let kind = ChordTargetKind::from_mapping(mapping);
    let code = input_engine::profile::parse_target(mapping)
        .map(|(_, c)| c)
        .unwrap_or(mapping);
    let kind_picker = pick_list(
        vec![
            ChordTargetKind::Key,
            ChordTargetKind::Button,
            ChordTargetKind::Mouse,
        ],
        Some(kind),
        move |k| LayoutMessage::BindingChordTargetKindChanged(bi, i, k),
    );
    let target_picker: Element<'a, LayoutMessage> = match kind {
        ChordTargetKind::Key => {
            let choices = key_choices(code);
            let current = choices.iter().find(|c| c.value == code).cloned();
            pick_list(choices, current, move |c| {
                LayoutMessage::BindingChordTargetChanged(bi, i, c.value)
            })
            .into()
        }
        ChordTargetKind::Button => {
            let options = options_with_current(button_names_for_kind(device_kind), code);
            pick_list(options, Some(code.to_string()), move |v| {
                LayoutMessage::BindingChordTargetChanged(bi, i, v)
            })
            .into()
        }
        ChordTargetKind::Mouse => {
            let choices = mouse_choices(code);
            let current = choices.iter().find(|c| c.value == code).cloned();
            row![
                icon::mouse(icon::MousePart::from_code(code), 26.0),
                pick_list(choices, current, move |c| {
                    LayoutMessage::BindingChordTargetChanged(bi, i, c.value)
                }),
            ]
            .spacing(6)
            .align_y(iced::Alignment::Center)
            .into()
        }
    };
    row![
        kind_picker,
        target_picker,
        button(text(crate::i18n::tr("Удалить", "Delete")).size(12))
            .style(theme::danger_style_button)
            .padding([4, 10])
            .on_press(LayoutMessage::BindingDeleteChordTarget(bi, i)),
    ]
    .spacing(8)
    .align_y(iced::Alignment::Center)
    .wrap()
    .into()
}

/// Action editor for a single activator binding: action kind
/// (without None/Shift), its target and the Turbo rate.
fn binding_action_editor<'a>(
    profile: &'a Profile,
    bi: usize,
    action: &'a Action,
    device_kind: &str,
    number_edit: Option<&'a NumberEdit>,
) -> Element<'a, LayoutMessage> {
    let kind = ActionKindChoice::from_action(Some(action));
    let mut kind_row = row![text(crate::i18n::tr("Действие", "Action"))
        .size(13)
        .style(theme::muted_style)]
    .spacing(6)
    .align_y(iced::Alignment::Center);
    for k in [
        ActionKindChoice::Button,
        ActionKindChoice::Key,
        ActionKindChoice::MouseButton,
        ActionKindChoice::Chord,
        ActionKindChoice::Turbo,
        ActionKindChoice::Toggle,
        ActionKindChoice::Combo,
        ActionKindChoice::Radial,
        ActionKindChoice::GyroToggle,
        ActionKindChoice::GyroOn,
        ActionKindChoice::GyroOff,
    ] {
        kind_row = kind_row.push(chip(
            k.label().to_string(),
            kind == k,
            LayoutMessage::BindingActionKind(bi, k),
        ));
    }
    let mut col = column![
        kind_row.wrap(),
        text(crate::tr_format!(
            "Текущее: {}",
            "Current: {}",
            action_label(action)
        ))
        .size(13)
        .style(theme::muted_style),
    ]
    .spacing(8);
    let target = action_target(action);
    match action {
        Action::Button { .. } | Action::Turbo { .. } | Action::Toggle { .. } => {
            let options = options_with_current(
                button_names_for_kind(device_kind),
                short_button_name(&target),
            );
            col = col.push(
                row![
                    text(crate::i18n::tr("Кнопка пада", "Pad button")).size(13),
                    pick_list(
                        options,
                        Some(short_button_name(&target).to_string()),
                        move |v| { LayoutMessage::BindingTargetChanged(bi, v) }
                    ),
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center),
            );
        }
        Action::Key { .. } => {
            let choices = key_choices(&target);
            let current = choices.iter().find(|c| c.value == target).cloned();
            col = col.push(
                row![
                    text(crate::i18n::tr("Клавиша", "Key")).size(13),
                    pick_list(choices, current, move |c| {
                        LayoutMessage::BindingTargetChanged(bi, c.value)
                    }),
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center),
            );
        }
        Action::MouseButton { .. } => {
            let choices = mouse_choices(&target);
            let current = choices.iter().find(|c| c.value == target).cloned();
            col = col.push(
                row![
                    text(crate::i18n::tr("Кнопка мыши", "Mouse button")).size(13),
                    icon::mouse(icon::MousePart::from_code(&target), 26.0),
                    pick_list(choices, current, move |c| {
                        LayoutMessage::BindingTargetChanged(bi, c.value)
                    }),
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center),
            );
        }
        Action::Combo { .. } => {
            let options = options_with_current(
                profile.combos.iter().map(|c| c.name.clone()).collect(),
                &target,
            );
            col = col.push(
                row![
                    text(crate::i18n::tr("Макрос", "Macro")).size(13),
                    pick_list(options, Some(target.clone()), move |v| {
                        LayoutMessage::BindingTargetChanged(bi, v)
                    }),
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center),
            );
        }
        Action::Radial { .. } => {
            let options = options_with_current(
                profile
                    .radial_menus
                    .iter()
                    .map(|m| m.name.clone())
                    .collect(),
                &target,
            );
            col = col.push(
                row![
                    text(crate::i18n::tr("Radial-меню", "Radial menu")).size(13),
                    pick_list(options, Some(target.clone()), move |v| {
                        LayoutMessage::BindingTargetChanged(bi, v)
                    }),
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center),
            );
        }
        Action::GyroToggle | Action::GyroOn | Action::GyroOff => {}
        Action::Chord { targets } => {
            for (i, t) in targets.iter().enumerate() {
                col = col.push(binding_chord_target_row(bi, i, t, device_kind));
            }
            let mut add = button(text(crate::i18n::tr("Добавить цель", "Add target")).size(13))
                .style(theme::secondary_style)
                .padding([5, 12]);
            if targets.len() < input_engine::profile::MAX_CHORD_TARGETS {
                add = add.on_press(LayoutMessage::BindingAddChordTarget(bi));
            }
            col = col.push(add);
        }
        Action::Shift { .. } => {}
    }
    if let Action::Turbo { rate_hz, .. } = action {
        col = col.push(
            row![
                text(crate::tr_format!(
                    "Частота: {rate_hz} Гц",
                    "Rate: {rate_hz} Hz"
                ))
                .size(13),
                slider(1.0..=50.0, *rate_hz as f32, move |v| {
                    LayoutMessage::BindingTurboRateChanged(bi, v)
                })
                .style(theme::slider_style)
                .step(1.0_f32)
                .on_release(LayoutMessage::SliderReleased),
                nf(
                    NumberTarget::BindingTurboRate(bi),
                    format!("{rate_hz}"),
                    number_edit,
                ),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center),
        );
    }
    col.into()
}

/// One extra activator binding: activator kind,
/// its parameters and the action editor.
fn binding_editor<'a>(
    profile: &'a Profile,
    bi: usize,
    binding: &'a input_engine::profile::ActivatorBinding,
    device_kind: &str,
    number_edit: Option<&'a NumberEdit>,
) -> Element<'a, LayoutMessage> {
    let mut kind_row = row![].spacing(6);
    for k in [
        ActivatorKind::Single,
        ActivatorKind::Double,
        ActivatorKind::Triple,
        ActivatorKind::Long,
        ActivatorKind::Release,
    ] {
        kind_row = kind_row.push(chip(
            activator_label(k).to_string(),
            binding.kind == k,
            LayoutMessage::BindingActivatorKind(bi, k),
        ));
    }
    match &binding.action {
        Action::GyroToggle | Action::GyroOn | Action::GyroOff => {
            kind_row = kind_row.push(help_tip(crate::i18n::tr(
                "Действие гироскопа без цели: срабатывает по активатору привязки.",
                "Gyroscope action without a target: fires on the binding activator.",
            )));
        }
        Action::Chord { .. } => {
            kind_row = kind_row.push(help_tip(crate::i18n::tr(
                "Комбо — одновременное нажатие целей по активатору привязки.",
                "Combo presses targets simultaneously on the binding activator.",
            )));
        }
        Action::Shift { .. } => {
            kind_row = kind_row.push(help_tip(crate::i18n::tr(
                "Shift в привязке активатора не поддерживается.",
                "Shift is not supported in an activator binding.",
            )));
        }
        _ => {}
    }
    let mut col = column![
        row![
            text(format!(
                "{}: {}",
                activator_label(binding.kind),
                action_label(&binding.action)
            ))
            .size(13),
            button(text(crate::i18n::tr("Удалить привязку", "Delete binding")).size(12))
                .style(theme::danger_style_button)
                .padding([4, 10])
                .on_press(LayoutMessage::DeleteActivatorBinding(bi)),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center)
        .wrap(),
        kind_row.wrap(),
    ]
    .spacing(8);
    if matches!(
        binding.kind,
        ActivatorKind::Single | ActivatorKind::Double | ActivatorKind::Triple
    ) {
        col = col.push(
            row![
                text(crate::tr_format!(
                    "Окно: {} мс",
                    "Window: {} ms",
                    binding.window_ms
                ))
                .size(13),
                slider(50.0..=5000.0, binding.window_ms as f32, move |v| {
                    LayoutMessage::BindingWindow(bi, v)
                })
                .style(theme::slider_style)
                .step(50.0_f32)
                .on_release(LayoutMessage::SliderReleased),
                nf(
                    NumberTarget::BindingWindow(bi),
                    format!("{}", binding.window_ms),
                    number_edit,
                ),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center),
        );
    }
    if binding.kind == ActivatorKind::Long {
        col = col.push(
            row![
                text(crate::tr_format!(
                    "Порог: {} мс",
                    "Threshold: {} ms",
                    binding.long_ms
                ))
                .size(13),
                slider(100.0..=10000.0, binding.long_ms as f32, move |v| {
                    LayoutMessage::BindingLong(bi, v)
                })
                .style(theme::slider_style)
                .step(100.0_f32)
                .on_release(LayoutMessage::SliderReleased),
                nf(
                    NumberTarget::BindingLong(bi),
                    format!("{}", binding.long_ms),
                    number_edit,
                ),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center),
        );
    }
    col = col.push(binding_action_editor(
        profile,
        bi,
        &binding.action,
        device_kind,
        number_edit,
    ));
    container(col)
        .style(theme::card_style)
        .padding(10)
        .width(Length::Fill)
        .into()
}

/// Button inspector: default action and target, activators are
/// under "Advanced" (progressive disclosure).
pub fn button_inspector<'a>(
    profile: &'a Profile,
    selected: Option<&'a str>,
    layer_name: &str,
    capturing: bool,
    advanced_open: bool,
    number_edit: Option<&'a NumberEdit>,
    device_kind: &str,
) -> Element<'a, LayoutMessage> {
    let Some(name) = selected else {
        return column![
            text(crate::i18n::tr("Кнопка не выбрана", "No button selected")).size(15),
            text(crate::i18n::tr("Кликните кнопку на схеме пада — или нажмите её на геймпаде: живая подсветка покажет, какая именно.", "Click a button on the pad diagram — or press it on the gamepad: live highlighting will show which one it is."))
                .size(13)
                .style(theme::muted_style),
        ]
        .spacing(8)
        .into();
    };
    let layer = profile
        .layers
        .iter()
        .find(|l| l.name == layer_name)
        .or(profile.layers.first());
    let mut col =
        column![text(crate::tr_format!("Кнопка {name}", "Button {name}")).size(16)].spacing(10);
    let Some(layer) = layer else {
        return col.into();
    };
    let action = layer.map.get(name);
    let kind = ActionKindChoice::from_action(action);
    let mut kind_row = row![text(crate::i18n::tr("Действие", "Action"))
        .size(13)
        .style(theme::muted_style)]
    .spacing(6)
    .align_y(iced::Alignment::Center);
    for k in [
        ActionKindChoice::None,
        ActionKindChoice::Button,
        ActionKindChoice::Key,
        ActionKindChoice::MouseButton,
        ActionKindChoice::Chord,
        ActionKindChoice::Turbo,
        ActionKindChoice::Toggle,
        ActionKindChoice::Shift,
        ActionKindChoice::Combo,
        ActionKindChoice::Radial,
        ActionKindChoice::GyroToggle,
        ActionKindChoice::GyroOn,
        ActionKindChoice::GyroOff,
    ] {
        kind_row = kind_row.push(chip(
            k.label().to_string(),
            kind == k,
            LayoutMessage::SetActionKind(k),
        ));
    }
    match action {
        Some(Action::GyroToggle | Action::GyroOn | Action::GyroOff) => {
            kind_row = kind_row.push(help_tip(crate::i18n::tr("Действие гироскопа без цели: срабатывает по нажатию кнопки-источника и меняет главный выключатель gyro поверх режимов активации.", "Gyroscope action without a target: fires when the source button is pressed and changes the main gyro switch on top of the activation modes.")));
        }
        Some(Action::Chord { .. }) => {
            kind_row = kind_row.push(help_tip(crate::i18n::tr(
                "Комбо — одновременное нажатие 2–4 целей, пока зажата кнопка.",
                "Combo presses 2–4 targets simultaneously while the button is held.",
            )));
        }
        _ => {}
    }
    col = col.push(kind_row.wrap());
    if let Some(action) = action {
        col = col.push(
            text(crate::tr_format!(
                "Текущее: {}",
                "Current: {}",
                action_label(action)
            ))
            .size(13)
            .style(theme::muted_style),
        );
        let target = action_target(action);
        match action {
            Action::Button { .. } | Action::Turbo { .. } | Action::Toggle { .. } => {
                let options = options_with_current(
                    button_names_for_kind(device_kind),
                    short_button_name(&target),
                );
                col = col.push(
                    row![
                        text(crate::i18n::tr("Кнопка пада", "Pad button")).size(13),
                        pick_list(
                            options,
                            Some(short_button_name(&target).to_string()),
                            LayoutMessage::TargetChanged
                        ),
                    ]
                    .spacing(8)
                    .align_y(iced::Alignment::Center),
                );
            }
            Action::Key { .. } => {
                let mut capture_row = row![
                    text(crate::tr_format!("Клавиша: {target}", "Key: {target}")).size(13),
                    button(
                        text(crate::i18n::tr("Записать нажатием", "Record by pressing")).size(13)
                    )
                    .style(theme::chip_style(capturing))
                    .padding([5, 12])
                    .on_press(LayoutMessage::StartKeyCapture),
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center);
                if capturing {
                    capture_row = capture_row.push(
                        text(crate::i18n::tr(
                            "Нажмите нужную клавишу — Esc отменяет",
                            "Press the desired key — Esc cancels",
                        ))
                        .size(12)
                        .style(theme::accent_style),
                    );
                    capture_row = capture_row.push(
                        button(text(crate::i18n::tr("Отменить", "Cancel")).size(13))
                            .style(theme::secondary_style)
                            .padding([5, 12])
                            .on_press(LayoutMessage::CancelKeyCapture),
                    );
                }
                col = col.push(capture_row.wrap());
            }
            Action::MouseButton { .. } => {
                let choices = mouse_choices(&target);
                let current = choices.iter().find(|c| c.value == target).cloned();
                col = col.push(
                    row![
                        text(crate::i18n::tr("Кнопка мыши", "Mouse button")).size(13),
                        icon::mouse(icon::MousePart::from_code(&target), 30.0),
                        pick_list(choices, current, |c| LayoutMessage::TargetChanged(c.value)),
                    ]
                    .spacing(8)
                    .align_y(iced::Alignment::Center),
                );
            }
            Action::Shift { .. } => {
                let options = options_with_current(
                    profile.layers.iter().map(|l| l.name.clone()).collect(),
                    &target,
                );
                col = col.push(
                    row![
                        text(crate::i18n::tr("Слой", "Layer")).size(13),
                        pick_list(options, Some(target.clone()), LayoutMessage::TargetChanged),
                    ]
                    .spacing(8)
                    .align_y(iced::Alignment::Center),
                );
            }
            Action::Combo { .. } => {
                let options = options_with_current(
                    profile.combos.iter().map(|c| c.name.clone()).collect(),
                    &target,
                );
                col = col.push(
                    row![
                        text(crate::i18n::tr("Макрос", "Macro")).size(13),
                        pick_list(options, Some(target.clone()), LayoutMessage::TargetChanged),
                    ]
                    .spacing(8)
                    .align_y(iced::Alignment::Center),
                );
            }
            Action::Radial { .. } => {
                let options = options_with_current(
                    profile
                        .radial_menus
                        .iter()
                        .map(|m| m.name.clone())
                        .collect(),
                    &target,
                );
                col = col.push(
                    row![
                        text(crate::i18n::tr("Radial-меню", "Radial menu")).size(13),
                        pick_list(options, Some(target.clone()), LayoutMessage::TargetChanged),
                    ]
                    .spacing(8)
                    .align_y(iced::Alignment::Center),
                );
            }
            Action::GyroToggle | Action::GyroOn | Action::GyroOff => {}
            Action::Chord { targets } => {
                for (i, t) in targets.iter().enumerate() {
                    col = col.push(chord_target_row(i, t, device_kind));
                }
                let mut add = button(text(crate::i18n::tr("Добавить цель", "Add target")).size(13))
                    .style(theme::secondary_style)
                    .padding([5, 12]);
                if targets.len() < input_engine::profile::MAX_CHORD_TARGETS {
                    add = add.on_press(LayoutMessage::AddChordTarget);
                }
                col = col.push(add);
            }
        }
        if let Action::Turbo { rate_hz, .. } = action {
            col = col.push(
                row![
                    text(crate::tr_format!(
                        "Частота: {rate_hz} Гц",
                        "Rate: {rate_hz} Hz"
                    ))
                    .size(13),
                    slider(1.0..=50.0, *rate_hz as f32, LayoutMessage::TurboRateChanged)
                        .style(theme::slider_style)
                        .step(1.0_f32)
                        .on_release(LayoutMessage::SliderReleased),
                    nf(NumberTarget::TurboRate, format!("{rate_hz}"), number_edit),
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center),
            );
        }
        col = col.push(
            button(text(crate::i18n::tr("Убрать действие", "Remove action")).size(13))
                .style(theme::danger_style_button)
                .padding([5, 12])
                .on_press(LayoutMessage::ClearBinding),
        );
    } else {
        col = col.push(
            text(crate::i18n::tr(
                "Действие не задано — кнопка проходит как есть (passthrough)",
                "No action set — the button passes through as is (passthrough)",
            ))
            .size(13)
            .style(theme::muted_style),
        );
    }

    // Progressive disclosure: activators stay hidden until needed.
    col = col.push(
        row![
            button(
                row![
                    text(crate::i18n::tr("Дополнительно: активаторы", "Advanced: activators")).size(13),
                    icon::icon(
                        if advanced_open {
                            Icon::ChevronDown
                        } else {
                            Icon::ChevronRight
                        },
                        12.0,
                        if advanced_open {
                            Tone::Accent
                        } else {
                            Tone::Text
                        },
                    ),
                ]
                .spacing(6)
                .align_y(iced::Alignment::Center),
            )
            .style(theme::chip_style(advanced_open))
            .padding([5, 12])
            .on_press(LayoutMessage::ToggleAdvanced),
            help_tip(crate::i18n::tr("Start — основное действие при нажатии; другой вид — основное действие срабатывает только по этому активатору. Single срабатывает после истечения окна: при отпускании + window_ms. Ниже можно добавить ещё привязок на эту же кнопку, каждую со своим действием.", "Start means the main action fires on press; another kind means the main action fires only on that activator. Single fires after the window expires: on release + window_ms. Below, you can add more bindings to the same button, each with its own action.")),
        ]
        .spacing(6)
        .align_y(iced::Alignment::Center),
    );
    if advanced_open {
        let cfg = layer.activators.get(name).copied().unwrap_or_default();
        let mut act_row = row![].spacing(6);
        for k in [
            ActivatorKind::Start,
            ActivatorKind::Single,
            ActivatorKind::Double,
            ActivatorKind::Triple,
            ActivatorKind::Long,
            ActivatorKind::Release,
        ] {
            act_row = act_row.push(chip(
                activator_label(k).to_string(),
                cfg.kind == k,
                LayoutMessage::ActivatorKind(k),
            ));
        }
        let mut adv = column![
            text(crate::i18n::tr(
                "Активатор основного действия",
                "Main action activator"
            ))
            .size(13),
            act_row.wrap(),
        ]
        .spacing(8);
        if matches!(
            cfg.kind,
            ActivatorKind::Single | ActivatorKind::Double | ActivatorKind::Triple
        ) {
            adv = adv.push(
                row![
                    text(crate::tr_format!(
                        "Окно: {} мс",
                        "Window: {} ms",
                        cfg.window_ms
                    ))
                    .size(13),
                    slider(
                        50.0..=5000.0,
                        cfg.window_ms as f32,
                        LayoutMessage::ActivatorWindow
                    )
                    .style(theme::slider_style)
                    .step(50.0_f32)
                    .on_release(LayoutMessage::SliderReleased),
                    nf(
                        NumberTarget::ActivatorWindow,
                        format!("{}", cfg.window_ms),
                        number_edit,
                    ),
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center),
            );
        }
        if cfg.kind == ActivatorKind::Long {
            adv = adv.push(
                row![
                    text(crate::tr_format!(
                        "Порог: {} мс",
                        "Threshold: {} ms",
                        cfg.long_ms
                    ))
                    .size(13),
                    slider(
                        100.0..=10000.0,
                        cfg.long_ms as f32,
                        LayoutMessage::ActivatorLong
                    )
                    .style(theme::slider_style)
                    .step(100.0_f32)
                    .on_release(LayoutMessage::SliderReleased),
                    nf(
                        NumberTarget::ActivatorLong,
                        format!("{}", cfg.long_ms),
                        number_edit,
                    ),
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center),
            );
        }
        if layer.activators.contains_key(name) {
            adv = adv.push(
                button(text(crate::i18n::tr("Сбросить активатор", "Reset activator")).size(13))
                    .style(theme::secondary_style)
                    .padding([5, 12])
                    .on_press(LayoutMessage::ClearActivator),
            );
        }
        // Extra bindings: several activators on one button.
        let mut bindings_col = column![
            row![
                text(crate::i18n::tr("Дополнительные действия по активаторам", "Extra actions by activator")).size(13),
                help_tip(crate::i18n::tr("Каждая привязка — свой вид активатора и своё действие. Один вид активатора на кнопку занят только одной привязкой (включая основное действие выше).", "Each binding has its own activator kind and action. One activator kind per button can be used by only one binding, including the main action above.")),
            ]
            .spacing(6)
            .align_y(iced::Alignment::Center),
        ]
        .spacing(8);
        for (bi, binding) in layer
            .activator_bindings
            .iter()
            .enumerate()
            .filter(|(_, b)| b.button == name)
        {
            bindings_col = bindings_col.push(binding_editor(
                profile,
                bi,
                binding,
                device_kind,
                number_edit,
            ));
        }
        bindings_col = bindings_col.push(
            button(text(crate::i18n::tr("Добавить активатор", "Add activator")).size(13))
                .style(theme::secondary_style)
                .padding([5, 12])
                .on_press(LayoutMessage::AddActivatorBinding),
        );
        adv = adv.push(bindings_col);
        col = col.push(
            container(adv)
                .style(theme::card_style)
                .padding(10)
                .width(Length::Fill),
        );
    }
    col.into()
}

/// Layer bindings list with search and warnings.
/// `hidden_buttons` are sources absent on the input device
/// (capabilities of the connected gamepad, e.g. C/Z on Apex 4): they are
/// not shown so a non-existent button cannot be assigned.
pub fn bindings_list<'a>(
    profile: &'a Profile,
    layer_name: &str,
    search: &'a str,
    hidden_buttons: &[&str],
) -> Element<'a, LayoutMessage> {
    let layer = profile
        .layers
        .iter()
        .find(|l| l.name == layer_name)
        .or(profile.layers.first());
    let mut col = column![text_input(
        crate::i18n::tr(
            "поиск: кнопка или цель (Ctrl+K)",
            "search: button or target (Ctrl+K)"
        ),
        search
    )
    .style(theme::text_input_style)
    .id(iced::widget::text_input::Id::new("layout-search"))
    .on_input(LayoutMessage::SearchChanged),]
    .spacing(8);
    let query = search.to_lowercase();
    if let Some(layer) = layer {
        for (name, _) in ALL_BUTTONS {
            if hidden_buttons.contains(&name) {
                continue;
            }
            let label = layer
                .map
                .get(name)
                .map(action_label)
                .unwrap_or_else(|| "— passthrough".to_string());
            if !query.is_empty()
                && !name.to_lowercase().contains(&query)
                && !label.to_lowercase().contains(&query)
            {
                continue;
            }
            let mut r = row![
                button(text(name).size(13))
                    .style(theme::chip_style(false))
                    .padding([4, 10])
                    .on_press(LayoutMessage::SelectButton(name.to_string())),
                text(label).size(13),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center);
            if let Some(cfg) = layer.activators.get(name) {
                if cfg.kind != ActivatorKind::Start {
                    r = r.push(
                        text(crate::tr_format!(
                            "активатор: {}",
                            "activator: {}",
                            activator_label(cfg.kind)
                        ))
                        .size(12)
                        .style(theme::muted_style),
                    );
                }
            }
            let binding_count = layer
                .activator_bindings
                .iter()
                .filter(|b| b.button == name)
                .count();
            if binding_count > 0 {
                r = r.push(
                    text(crate::tr_format!(
                        "+{binding_count} активатор(ов)",
                        "+{binding_count} activator(s)"
                    ))
                    .size(12)
                    .style(theme::muted_style),
                );
            }
            col = col.push(r);
        }
        let warnings = find_conflicts(profile, layer);
        if !warnings.is_empty() {
            let mut warn_col =
                column![text(crate::i18n::tr("Предупреждения", "Warnings")).size(14)].spacing(4);
            for w in warnings {
                warn_col = warn_col.push(text(w).size(12).style(theme::danger_style));
            }
            col = col.push(
                container(warn_col)
                    .style(theme::card_style)
                    .padding(10)
                    .width(Length::Fill),
            );
        }
    }
    col.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn badges_are_short_and_kind_specific() {
        assert_eq!(
            action_badge(&Action::Key {
                code: "KEY_SPACE".into()
            }),
            "SPACE"
        );
        assert_eq!(
            action_badge(&Action::MouseButton {
                button: "BTN_LEFT".into()
            }),
            "LMB"
        );
        assert_eq!(
            action_badge(&Action::Button {
                code: "BTN_SOUTH".into()
            }),
            "A"
        );
        assert_eq!(
            action_badge(&Action::Shift {
                layer: "aiming".into()
            }),
            "Sh:aimi"
        );
        assert_eq!(
            action_badge(&Action::Combo {
                name: "reload".into()
            }),
            "Co:relo"
        );
    }

    #[test]
    fn mouse_labels_are_human_readable_and_cover_wheel() {
        assert_eq!(mouse_button_label("BTN_LEFT"), "Левая к. м.");
        assert_eq!(mouse_button_label("BTN_RIGHT"), "Правая к. м.");
        assert_eq!(mouse_button_label("BTN_WHEEL_UP"), "Колесо вверх");
        assert_eq!(mouse_button_label("BTN_WHEEL_DOWN"), "Колесо вниз");
        for code in MOUSE_BUTTONS {
            assert_ne!(mouse_button_label(code), code, "код {code} без подписи");
        }
        assert_eq!(
            action_badge(&Action::MouseButton {
                button: "BTN_WHEEL_UP".into()
            }),
            "WU"
        );
    }

    #[test]
    fn choices_keep_unknown_current_value() {
        let choices = mouse_choices("BTN_CUSTOM");
        assert!(choices.iter().any(|c| c.value == "BTN_CUSTOM"));
        assert_eq!(choices.len(), MOUSE_BUTTONS.len() + 1);
        let keys = key_choices("KEY_CUSTOM");
        assert!(keys.iter().any(|c| c.value == "KEY_CUSTOM"));
        assert_eq!(key_label("KEY_LEFTSHIFT"), "Shift (левый)");
        assert_eq!(key_label("KEY_W"), "W");
        assert_eq!(key_label("KEY_UP"), "Стрелка вверх");
    }

    #[test]
    fn xinput_button_names_hide_absent_buttons() {
        let names = button_names_for_kind("xinput");
        assert!(!names.iter().any(|n| matches!(
            n.as_str(),
            "M1" | "M2" | "M3" | "M4" | "C" | "Z" | "CAPTURE"
        )));
        assert!(names.iter().any(|n| n == "A"));
        assert_eq!(button_names_for_kind("").len(), ALL_BUTTONS.len());
        let switch_names = button_names_for_kind("switch-pro");
        assert!(switch_names.iter().any(|n| n == "CAPTURE"));
        assert!(!switch_names
            .iter()
            .any(|n| matches!(n.as_str(), "M1" | "M2" | "M3" | "M4" | "C" | "Z")));
    }
}
