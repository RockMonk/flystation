//! Mapping: analog input editor (UI 2.0, stage 6c.3) —
//! live visualizer of the selected stick/trigger, deadzone, response
//! curve, inversions; zones are under "Advanced" (progressive
//! disclosure). Advanced gyro settings (target, activator, flick,
//! virtual gyro) live in gyro_advanced for the "Gyro and mouse" panel.
//! All edits go through ProfileDraft in app.rs.
//!
//! Device curves (stick-curve in the pad config) are not edited here:
//! they are written via the CLI `stick-curve` following the phase 5
//! safety model; the UI edits the engine profile curves.

use crate::number_edit::{NumberEdit, NumberTarget};
use crate::pages::layout::{key_choices, mouse_choices, options_with_current};
use crate::theme;
use crate::widgets::curve_view::CurveView;
use crate::widgets::help_tip::help_tip;
use crate::widgets::icon::{self, Icon, Tone};
use crate::widgets::number_field::number_field;
use crate::widgets::range_slider::{RangeEdit, RangeSlider};
use crate::widgets::stick_view::StickView;
use flystation_ipc::LiveState;
use iced::widget::{
    button, canvas, checkbox, column, container, pick_list, progress_bar, row, slider, text,
    text_input,
};
use iced::{Element, Length};
use input_engine::analog::{AnalogZone, Curve, ZoneDirection};
use input_engine::gyro::{GyroActivationMode, GyroTarget, VirtualGyroSource};
use input_engine::profile::Profile;
use input_engine::stick_mouse::StickToMouseSideSettings;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AnalogControl {
    #[default]
    LeftStick,
    RightStick,
    LeftTrigger,
    RightTrigger,
}

impl AnalogControl {
    pub fn label(self) -> &'static str {
        match self {
            Self::LeftStick => crate::i18n::tr("Левый стик", "Left stick"),
            Self::RightStick => crate::i18n::tr("Правый стик", "Right stick"),
            Self::LeftTrigger => crate::i18n::tr("Левый триггер", "Left trigger"),
            Self::RightTrigger => crate::i18n::tr("Правый триггер", "Right trigger"),
        }
    }

    pub fn is_stick(self) -> bool {
        matches!(self, Self::LeftStick | Self::RightStick)
    }

    /// The two controls of this control's family. The Sticks and Triggers nav
    /// tabs are separate editors (user request 2026-12-20): each tab shows only
    /// its own family, so the tabs no longer duplicate one another.
    pub fn family(self) -> [AnalogControl; 2] {
        if self.is_stick() {
            [AnalogControl::LeftStick, AnalogControl::RightStick]
        } else {
            [AnalogControl::LeftTrigger, AnalogControl::RightTrigger]
        }
    }
}

/// Response curve presets. "Custom" is 7 points draggable on the
/// graph (user feedback 2026-12-06).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CurvePreset {
    Linear,
    Smooth,
    Standard,
    Sharp,
    SCurve,
    Staircase,
    Custom,
}

impl CurvePreset {
    pub fn label(self) -> &'static str {
        match self {
            Self::Linear => crate::i18n::tr("Линейная", "Linear"),
            Self::Smooth => crate::i18n::tr("Плавная", "Smooth"),
            Self::Standard => crate::i18n::tr("Стандарт", "Standard"),
            Self::Sharp => crate::i18n::tr("Резкая", "Sharp"),
            Self::SCurve => crate::i18n::tr("S-кривая", "S-curve"),
            Self::Staircase => crate::i18n::tr("Ступень", "Step"),
            Self::Custom => crate::i18n::tr("Своя (7 точек)", "Custom (7 points)"),
        }
    }

    /// Preset curve; "Custom" samples the current curve into 7 points.
    pub fn to_curve(self, current: &Curve) -> Curve {
        match self {
            Self::Linear => Curve::Linear,
            Self::Smooth => Curve::Exponential { exponent: 0.6 },
            Self::Standard => Curve::Exponential { exponent: 1.5 },
            Self::Sharp => Curve::Exponential { exponent: 2.5 },
            Self::SCurve => Curve::Custom {
                points: vec![
                    (0.0, 0.0),
                    (1.0 / 6.0, 0.04),
                    (2.0 / 6.0, 0.18),
                    (0.5, 0.5),
                    (4.0 / 6.0, 0.82),
                    (5.0 / 6.0, 0.96),
                    (1.0, 1.0),
                ],
            },
            Self::Staircase => Curve::Custom {
                points: vec![
                    (0.0, 0.0),
                    (1.0 / 6.0, 0.12),
                    (2.0 / 6.0, 0.12),
                    (0.5, 0.5),
                    (4.0 / 6.0, 0.5),
                    (5.0 / 6.0, 0.88),
                    (1.0, 1.0),
                ],
            },
            Self::Custom => {
                let points = (0..7)
                    .map(|i| {
                        let x = i as f32 / 6.0;
                        (x, current.apply_unsigned(x))
                    })
                    .collect();
                Curve::Custom { points }
            }
        }
    }

    /// Whether the preset is active for the current curve (for chip highlighting).
    pub fn is_active(self, curve: &Curve) -> bool {
        match (self, curve) {
            (Self::Linear, Curve::Linear) => true,
            (Self::Smooth, Curve::Exponential { exponent }) => (*exponent - 0.6).abs() < 0.05,
            (Self::Standard, Curve::Exponential { exponent }) => (*exponent - 1.5).abs() < 0.05,
            (Self::Sharp, Curve::Exponential { exponent }) => (*exponent - 2.5).abs() < 0.05,
            (Self::Custom, Curve::Custom { .. }) => true,
            (Self::SCurve, Curve::Custom { points }) => {
                points.len() == 7 && (points[1].1 - 0.04).abs() < 0.02
            }
            (Self::Staircase, Curve::Custom { points }) => {
                points.len() == 7 && (points[1].1 - 0.12).abs() < 0.02 && points[1].1 == points[2].1
            }
            _ => false,
        }
    }
}

#[derive(Debug, Clone)]
pub enum AnalogMessage {
    Ignore,
    SelectControl(AnalogControl),
    DeadzoneChanged(f32),
    /// Outer deadzone handle of the two-handle range slider (2026-12-19).
    OuterDeadzoneChanged(f32),
    /// Stick filtering slider: -1 (jitter) ..= 1 (smooth), 0 = raw.
    StickFilteringChanged(f32),
    ApplyCurvePreset(CurvePreset),
    ExponentChanged(f32),
    /// Dragging a custom-curve point on the graph.
    CustomPointChanged(usize, f32),
    InvertX(bool),
    InvertY(bool),
    /// Stick→mouse for the selected stick (independent for left/right).
    StickMouseEnabled(bool),
    StickMouseInvertX(bool),
    StickMouseInvertY(bool),
    StickMouseSensitivityX(f32),
    StickMouseSensitivityY(f32),
    StickMouseDeadzone(f32),
    ZoneNameChanged(usize, String),
    ZoneMinChanged(usize, f32),
    ZoneMaxChanged(usize, f32),
    ZoneDirectionChanged(usize, ZoneDirection),
    /// Structural zone mapping editor: kind + target picked from lists.
    ZoneMappingKindChanged(usize, usize, ZoneMappingKind),
    ZoneMappingTargetChanged(usize, usize, String),
    /// Target kind of a Turbo/Toggle zone mapping (key/button/mouse).
    ZoneMappingSubKindChanged(usize, usize, ZoneMappingKind),
    ZoneTurboRateChanged(usize, usize, f32),
    /// Zone chord target editor (like buttons: 2–4 targets).
    ZoneChordTargetKindChanged(usize, usize, usize, ZoneMappingKind),
    ZoneChordTargetChanged(usize, usize, usize, String),
    ZoneAddChordTarget(usize, usize),
    ZoneDeleteChordTarget(usize, usize, usize),
    AddZoneMapping(usize),
    DeleteZoneMapping(usize, usize),
    AddZone,
    DeleteZone(usize),
    ToggleZones,
    GyroTarget(GyroTarget),
    GyroActivationMode(GyroActivationMode),
    GyroActivationChanged(String),
    GyroActivationInvert(bool),
    GyroFullScaleChanged(f32),
    FlickEnabled(bool),
    FlickThresholdChanged(f32),
    FlickDurationChanged(f32),
    FlickCooldownChanged(f32),
    FlickMagnitudeChanged(f32),
    VirtualEnabled(bool),
    VirtualSource(VirtualGyroSource),
    VirtualScaleChanged(f32),
    VirtualInvertX(bool),
    VirtualInvertY(bool),
    /// Slider release: commit the transient series as one undo step.
    SliderReleased,
    /// Manual number entry (sliders): clicking the number opens a field,
    /// Enter applies.
    NumberEditStarted(NumberTarget),
    NumberTextChanged(String),
    NumberSubmitted,
}

/// Zone mapping kind: all button actions in the engine's string form
/// (see `input_engine::analog::parse_zone_action`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZoneMappingKind {
    Key,
    Button,
    Mouse,
    Turbo,
    Toggle,
    Chord,
    Combo,
    Shift,
    Radial,
    /// Rumble pattern on zone entry/exit (owner request 2026-12-21).
    Rumble,
    GyroToggle,
    GyroOn,
    GyroOff,
}

impl ZoneMappingKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Key => crate::i18n::tr("Клавиша", "Key"),
            Self::Button => crate::i18n::tr("Кнопка пада", "Pad button"),
            Self::Mouse => crate::i18n::tr("Мышь", "Mouse"),
            Self::Turbo => "Turbo",
            Self::Toggle => "Toggle",
            Self::Chord => crate::i18n::tr("Комбо", "Combo"),
            Self::Combo => crate::i18n::tr("Макрос", "Macro"),
            Self::Shift => "Shift",
            Self::Radial => "Radial",
            Self::Rumble => crate::i18n::tr("Вибрация", "Rumble"),
            Self::GyroToggle => crate::i18n::tr("Гиро вкл/выкл", "Gyro on/off"),
            Self::GyroOn => crate::i18n::tr("Гиро вкл", "Gyro on"),
            Self::GyroOff => crate::i18n::tr("Гиро выкл", "Gyro off"),
        }
    }

    pub fn prefix(self) -> &'static str {
        match self {
            Self::Key => "key:",
            Self::Button => "button:",
            Self::Mouse => "mouse:",
            Self::Turbo => "turbo:",
            Self::Toggle => "toggle:",
            Self::Chord => "chord:",
            Self::Combo => "combo:",
            Self::Shift => "shift:",
            Self::Radial => "radial:",
            Self::Rumble => "rumble:",
            Self::GyroToggle | Self::GyroOn | Self::GyroOff => "",
        }
    }

    pub fn default_code(self) -> &'static str {
        match self {
            Self::Key => "KEY_A",
            Self::Button => "A",
            Self::Mouse => "BTN_LEFT",
            _ => "",
        }
    }

    /// All kinds for the zone picker (same order as the button inspector:
    /// simple targets first, then composite modes).
    pub const ALL: [ZoneMappingKind; 13] = [
        ZoneMappingKind::Key,
        ZoneMappingKind::Button,
        ZoneMappingKind::Mouse,
        ZoneMappingKind::Turbo,
        ZoneMappingKind::Toggle,
        ZoneMappingKind::Chord,
        ZoneMappingKind::Shift,
        ZoneMappingKind::Combo,
        ZoneMappingKind::Radial,
        ZoneMappingKind::Rumble,
        ZoneMappingKind::GyroToggle,
        ZoneMappingKind::GyroOn,
        ZoneMappingKind::GyroOff,
    ];
}

impl std::fmt::Display for ZoneMappingKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

/// Parsed zone mapping for the editor: the engine parses the string
/// via `input_engine::analog::parse_zone_action`; here it is rendered
/// back into kind + target(s) + mode parameters.
#[derive(Debug, Clone, PartialEq)]
pub enum ParsedZoneMapping<'a> {
    Single {
        kind: ZoneMappingKind,
        code: &'a str,
    },
    Turbo {
        rate_hz: u32,
        inner: ZoneMappingKind,
        code: &'a str,
    },
    Toggle {
        inner: ZoneMappingKind,
        code: &'a str,
    },
    Chord(Vec<(ZoneMappingKind, String)>),
    Named {
        kind: ZoneMappingKind,
        name: &'a str,
    },
    Gyro(ZoneMappingKind),
}

impl ParsedZoneMapping<'_> {
    pub fn kind(&self) -> ZoneMappingKind {
        match self {
            Self::Single { kind, .. } | Self::Named { kind, .. } | Self::Gyro(kind) => *kind,
            Self::Turbo { .. } => ZoneMappingKind::Turbo,
            Self::Toggle { .. } => ZoneMappingKind::Toggle,
            Self::Chord(_) => ZoneMappingKind::Chord,
        }
    }
}

fn engine_target_kind(kind: &str) -> ZoneMappingKind {
    match kind {
        "button" => ZoneMappingKind::Button,
        "mouse" => ZoneMappingKind::Mouse,
        _ => ZoneMappingKind::Key,
    }
}

/// Full parse of a zone mapping string; an unknown format is shown as
/// a key with the original code (the list keeps the current value).
pub fn parse_zone_mapping_full(m: &str) -> ParsedZoneMapping<'_> {
    use input_engine::analog::ZoneAction;
    match input_engine::analog::parse_zone_action(m) {
        Some(ZoneAction::Hold(t)) => ParsedZoneMapping::Single {
            kind: engine_target_kind(t.kind),
            code: t.code,
        },
        Some(ZoneAction::Turbo { rate_hz, target }) => ParsedZoneMapping::Turbo {
            rate_hz,
            inner: engine_target_kind(target.kind),
            code: target.code,
        },
        Some(ZoneAction::Toggle { target }) => ParsedZoneMapping::Toggle {
            inner: engine_target_kind(target.kind),
            code: target.code,
        },
        Some(ZoneAction::Chord(payload)) => ParsedZoneMapping::Chord(
            payload
                .split('+')
                .map(|part| {
                    let (k, c) = parse_zone_mapping(part);
                    (k, c.to_string())
                })
                .collect(),
        ),
        Some(ZoneAction::Combo(name)) => ParsedZoneMapping::Named {
            kind: ZoneMappingKind::Combo,
            name,
        },
        Some(ZoneAction::Shift(name)) => ParsedZoneMapping::Named {
            kind: ZoneMappingKind::Shift,
            name,
        },
        Some(ZoneAction::Radial(name)) => ParsedZoneMapping::Named {
            kind: ZoneMappingKind::Radial,
            name,
        },
        Some(ZoneAction::Rumble(name)) => ParsedZoneMapping::Named {
            kind: ZoneMappingKind::Rumble,
            name,
        },
        Some(ZoneAction::GyroToggle) => ParsedZoneMapping::Gyro(ZoneMappingKind::GyroToggle),
        Some(ZoneAction::GyroOn) => ParsedZoneMapping::Gyro(ZoneMappingKind::GyroOn),
        Some(ZoneAction::GyroOff) => ParsedZoneMapping::Gyro(ZoneMappingKind::GyroOff),
        None => ParsedZoneMapping::Single {
            kind: ZoneMappingKind::Key,
            code: m,
        },
    }
}

/// Compatibility parse (kind, code): for Turbo/Toggle the code is the
/// inner target's code, for named actions the name, for Chord the payload after `chord:`.
pub fn parse_zone_mapping(m: &str) -> (ZoneMappingKind, &str) {
    let chord_payload = m.strip_prefix("chord:").unwrap_or(m);
    match parse_zone_mapping_full(m) {
        ParsedZoneMapping::Single { kind, code } => (kind, code),
        ParsedZoneMapping::Turbo { inner: _, code, .. } => (ZoneMappingKind::Turbo, code),
        ParsedZoneMapping::Toggle { code, .. } => (ZoneMappingKind::Toggle, code),
        ParsedZoneMapping::Chord(_) => (ZoneMappingKind::Chord, chord_payload),
        ParsedZoneMapping::Named { kind, name } => (kind, name),
        ParsedZoneMapping::Gyro(kind) => (kind, ""),
    }
}

/// Builds the mapping string for simple targets and named actions.
/// Turbo/Toggle/Chord are built by the specialized builders below
/// (they take parameters); here they get default values.
pub fn build_zone_mapping(kind: ZoneMappingKind, code: &str) -> String {
    match kind {
        ZoneMappingKind::Key
        | ZoneMappingKind::Button
        | ZoneMappingKind::Mouse
        | ZoneMappingKind::Combo
        | ZoneMappingKind::Shift
        | ZoneMappingKind::Radial
        | ZoneMappingKind::Rumble => format!("{}{code}", kind.prefix()),
        ZoneMappingKind::Turbo => build_turbo_mapping(10, ZoneMappingKind::Key, code),
        ZoneMappingKind::Toggle => build_toggle_mapping(ZoneMappingKind::Key, code),
        ZoneMappingKind::Chord => {
            if code.starts_with("chord:") {
                code.to_string()
            } else {
                format!("chord:{code}")
            }
        }
        ZoneMappingKind::GyroToggle => "gyro_toggle".to_string(),
        ZoneMappingKind::GyroOn => "gyro_on".to_string(),
        ZoneMappingKind::GyroOff => "gyro_off".to_string(),
    }
}

pub fn build_turbo_mapping(rate_hz: u32, inner: ZoneMappingKind, code: &str) -> String {
    format!("turbo:{rate_hz}:{}{code}", inner.prefix())
}

pub fn build_toggle_mapping(inner: ZoneMappingKind, code: &str) -> String {
    format!("toggle:{}{code}", inner.prefix())
}

pub fn build_chord_mapping(targets: &[(ZoneMappingKind, String)]) -> String {
    let parts: Vec<String> = targets
        .iter()
        .map(|(k, c)| format!("{}{c}", k.prefix()))
        .collect();
    format!("chord:{}", parts.join("+"))
}

/// Chord targets of a zone from its mapping string; empty for other mappings.
pub fn chord_targets_of(m: &str) -> Vec<(ZoneMappingKind, String)> {
    match parse_zone_mapping_full(m) {
        ParsedZoneMapping::Chord(targets) => targets,
        _ => Vec::new(),
    }
}

pub fn deadzone_of(profile: &Profile, control: AnalogControl) -> f32 {
    match control {
        AnalogControl::LeftStick => profile.analog.left_stick.deadzone,
        AnalogControl::RightStick => profile.analog.right_stick.deadzone,
        AnalogControl::LeftTrigger => profile.analog.left_trigger.deadzone,
        AnalogControl::RightTrigger => profile.analog.right_trigger.deadzone,
    }
}

pub fn deadzone_mut(profile: &mut Profile, control: AnalogControl) -> &mut f32 {
    match control {
        AnalogControl::LeftStick => &mut profile.analog.left_stick.deadzone,
        AnalogControl::RightStick => &mut profile.analog.right_stick.deadzone,
        AnalogControl::LeftTrigger => &mut profile.analog.left_trigger.deadzone,
        AnalogControl::RightTrigger => &mut profile.analog.right_trigger.deadzone,
    }
}

/// Outer deadzone of the selected control (default 1.0 — no outer zone).
pub fn outer_deadzone_of(profile: &Profile, control: AnalogControl) -> f32 {
    match control {
        AnalogControl::LeftStick => profile.analog.left_stick.outer_deadzone,
        AnalogControl::RightStick => profile.analog.right_stick.outer_deadzone,
        AnalogControl::LeftTrigger => profile.analog.left_trigger.outer_deadzone,
        AnalogControl::RightTrigger => profile.analog.right_trigger.outer_deadzone,
    }
}

pub fn outer_deadzone_mut(profile: &mut Profile, control: AnalogControl) -> &mut f32 {
    match control {
        AnalogControl::LeftStick => &mut profile.analog.left_stick.outer_deadzone,
        AnalogControl::RightStick => &mut profile.analog.right_stick.outer_deadzone,
        AnalogControl::LeftTrigger => &mut profile.analog.left_trigger.outer_deadzone,
        AnalogControl::RightTrigger => &mut profile.analog.right_trigger.outer_deadzone,
    }
}

/// Stick filtering (-1 jitter ..= 1 smooth); triggers have none.
pub fn filtering_of(profile: &Profile, control: AnalogControl) -> f32 {
    match control {
        AnalogControl::LeftStick => profile.analog.left_stick.filtering,
        AnalogControl::RightStick => profile.analog.right_stick.filtering,
        _ => 0.0,
    }
}

pub fn filtering_mut(profile: &mut Profile, control: AnalogControl) -> Option<&mut f32> {
    match control {
        AnalogControl::LeftStick => Some(&mut profile.analog.left_stick.filtering),
        AnalogControl::RightStick => Some(&mut profile.analog.right_stick.filtering),
        _ => None,
    }
}

pub fn curve_of(profile: &Profile, control: AnalogControl) -> &Curve {
    match control {
        AnalogControl::LeftStick => &profile.analog.left_stick.curve,
        AnalogControl::RightStick => &profile.analog.right_stick.curve,
        AnalogControl::LeftTrigger => &profile.analog.left_trigger.curve,
        AnalogControl::RightTrigger => &profile.analog.right_trigger.curve,
    }
}

pub fn curve_mut(profile: &mut Profile, control: AnalogControl) -> &mut Curve {
    match control {
        AnalogControl::LeftStick => &mut profile.analog.left_stick.curve,
        AnalogControl::RightStick => &mut profile.analog.right_stick.curve,
        AnalogControl::LeftTrigger => &mut profile.analog.left_trigger.curve,
        AnalogControl::RightTrigger => &mut profile.analog.right_trigger.curve,
    }
}

pub fn zones_of(profile: &Profile, control: AnalogControl) -> &[AnalogZone] {
    match control {
        AnalogControl::LeftStick => &profile.analog.left_stick.zones,
        AnalogControl::RightStick => &profile.analog.right_stick.zones,
        AnalogControl::LeftTrigger => &profile.analog.left_trigger.zones,
        AnalogControl::RightTrigger => &profile.analog.right_trigger.zones,
    }
}

/// stick→mouse settings of the selected stick; triggers have none.
pub fn stick_mouse_side(
    profile: &Profile,
    control: AnalogControl,
) -> Option<&StickToMouseSideSettings> {
    match control {
        AnalogControl::LeftStick => Some(&profile.stick_to_mouse.left),
        AnalogControl::RightStick => Some(&profile.stick_to_mouse.right),
        _ => None,
    }
}

pub fn stick_mouse_side_mut(
    profile: &mut Profile,
    control: AnalogControl,
) -> Option<&mut StickToMouseSideSettings> {
    match control {
        AnalogControl::LeftStick => Some(&mut profile.stick_to_mouse.left),
        AnalogControl::RightStick => Some(&mut profile.stick_to_mouse.right),
        _ => None,
    }
}

pub fn zones_mut(profile: &mut Profile, control: AnalogControl) -> &mut Vec<AnalogZone> {
    match control {
        AnalogControl::LeftStick => &mut profile.analog.left_stick.zones,
        AnalogControl::RightStick => &mut profile.analog.right_stick.zones,
        AnalogControl::LeftTrigger => &mut profile.analog.left_trigger.zones,
        AnalogControl::RightTrigger => &mut profile.analog.right_trigger.zones,
    }
}

fn chip<'a>(label: String, active: bool, msg: AnalogMessage) -> Element<'a, AnalogMessage> {
    button(text(label).size(13))
        .style(theme::chip_style(active))
        .padding([5, 12])
        .on_press(msg)
        .into()
}

/// Manual-entry number button for this page's messages.
fn nf<'a>(
    target: NumberTarget,
    display: String,
    edit: Option<&'a NumberEdit>,
) -> Element<'a, AnalogMessage> {
    number_field(
        target.clone(),
        display,
        edit,
        AnalogMessage::NumberEditStarted(target),
        AnalogMessage::NumberTextChanged,
        AnalogMessage::NumberSubmitted,
    )
}

/// Target picker for simple kinds (key/button/mouse) of a zone mapping.
fn zone_single_target_picker<'a>(
    zone_idx: usize,
    map_idx: usize,
    inner: ZoneMappingKind,
    code: &'a str,
    device_kind: &str,
) -> Element<'a, AnalogMessage> {
    match inner {
        ZoneMappingKind::Key => {
            let choices = key_choices(code);
            let current = choices.iter().find(|c| c.value == code).cloned();
            pick_list(choices, current, move |c| {
                AnalogMessage::ZoneMappingTargetChanged(zone_idx, map_idx, c.value)
            })
            .into()
        }
        ZoneMappingKind::Button => {
            let options = options_with_current(
                crate::pages::layout::button_names_for_kind(device_kind),
                code,
            );
            pick_list(options, Some(code.to_string()), move |v| {
                AnalogMessage::ZoneMappingTargetChanged(zone_idx, map_idx, v)
            })
            .into()
        }
        _ => {
            let choices = mouse_choices(code);
            let current = choices.iter().find(|c| c.value == code).cloned();
            row![
                icon::mouse(icon::MousePart::from_code(code), 26.0),
                pick_list(choices, current, move |c| {
                    AnalogMessage::ZoneMappingTargetChanged(zone_idx, map_idx, c.value)
                }),
            ]
            .spacing(6)
            .align_y(iced::Alignment::Center)
            .into()
        }
    }
}

/// One chord target of a zone: kind + target from a list + delete.
fn zone_chord_target_row<'a>(
    zone_idx: usize,
    map_idx: usize,
    target_idx: usize,
    target: &(ZoneMappingKind, String),
    device_kind: &str,
) -> Element<'a, AnalogMessage> {
    let (kind, code) = target;
    let kind_picker = pick_list(
        vec![
            ZoneMappingKind::Key,
            ZoneMappingKind::Button,
            ZoneMappingKind::Mouse,
        ],
        Some(*kind),
        move |k| AnalogMessage::ZoneChordTargetKindChanged(zone_idx, map_idx, target_idx, k),
    );
    let target_picker: Element<'a, AnalogMessage> = match kind {
        ZoneMappingKind::Key => {
            let choices = key_choices(code);
            let current = choices.iter().find(|c| c.value == *code).cloned();
            pick_list(choices, current, move |c| {
                AnalogMessage::ZoneChordTargetChanged(zone_idx, map_idx, target_idx, c.value)
            })
            .into()
        }
        ZoneMappingKind::Button => {
            let options = options_with_current(
                crate::pages::layout::button_names_for_kind(device_kind),
                code,
            );
            pick_list(options, Some(code.clone()), move |v| {
                AnalogMessage::ZoneChordTargetChanged(zone_idx, map_idx, target_idx, v)
            })
            .into()
        }
        _ => {
            let choices = mouse_choices(code);
            let current = choices.iter().find(|c| c.value == *code).cloned();
            row![
                icon::mouse(icon::MousePart::from_code(code), 26.0),
                pick_list(choices, current, move |c| {
                    AnalogMessage::ZoneChordTargetChanged(zone_idx, map_idx, target_idx, c.value)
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
            .on_press(AnalogMessage::ZoneDeleteChordTarget(
                zone_idx, map_idx, target_idx,
            )),
    ]
    .spacing(8)
    .align_y(iced::Alignment::Center)
    .wrap()
    .into()
}

/// One zone mapping: action kind (all button modes) + its target and
/// parameters + delete. Named actions (macro/layer/Radial/rumble) select
/// existing profile entities via lists.
#[allow(clippy::too_many_arguments)] // all zone row parameters in one helper
fn zone_mapping_row<'a>(
    zone_idx: usize,
    map_idx: usize,
    mapping: &'a str,
    profile: &'a Profile,
    device_kind: &str,
    control: AnalogControl,
    number_edit: Option<&'a NumberEdit>,
    rumble_lib: &'a [input_engine::rumble::RumblePattern],
) -> Element<'a, AnalogMessage> {
    let parsed = parse_zone_mapping_full(mapping);
    let kind = parsed.kind();
    let kind_picker = pick_list(ZoneMappingKind::ALL.to_vec(), Some(kind), move |k| {
        AnalogMessage::ZoneMappingKindChanged(zone_idx, map_idx, k)
    });
    let delete_btn = button(text(crate::i18n::tr("Удалить", "Delete")).size(12))
        .style(theme::danger_style_button)
        .padding([4, 10])
        .on_press(AnalogMessage::DeleteZoneMapping(zone_idx, map_idx));
    let inner_picker = |inner: ZoneMappingKind| {
        pick_list(
            vec![
                ZoneMappingKind::Key,
                ZoneMappingKind::Button,
                ZoneMappingKind::Mouse,
            ],
            Some(inner),
            move |k| AnalogMessage::ZoneMappingSubKindChanged(zone_idx, map_idx, k),
        )
    };
    match parsed {
        ParsedZoneMapping::Single { kind: inner, code } => row![
            kind_picker,
            zone_single_target_picker(zone_idx, map_idx, inner, code, device_kind),
            delete_btn,
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center)
        .wrap()
        .into(),
        ParsedZoneMapping::Turbo {
            rate_hz,
            inner,
            code,
        } => column![
            row![
                kind_picker,
                inner_picker(inner),
                zone_single_target_picker(zone_idx, map_idx, inner, code, device_kind),
                delete_btn,
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center)
            .wrap(),
            row![
                text(crate::tr_format!(
                    "Частота: {rate_hz} Гц",
                    "Rate: {rate_hz} Hz"
                ))
                .size(13),
                slider(1.0..=50.0, rate_hz as f32, move |v| {
                    AnalogMessage::ZoneTurboRateChanged(zone_idx, map_idx, v)
                })
                .style(theme::slider_style)
                .step(1.0_f32)
                .on_release(AnalogMessage::SliderReleased),
                nf(
                    NumberTarget::ZoneTurboRate(control, zone_idx, map_idx),
                    format!("{rate_hz}"),
                    number_edit,
                ),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center),
        ]
        .spacing(6)
        .into(),
        ParsedZoneMapping::Toggle { inner, code } => row![
            kind_picker,
            inner_picker(inner),
            zone_single_target_picker(zone_idx, map_idx, inner, code, device_kind),
            delete_btn,
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center)
        .wrap()
        .into(),
        ParsedZoneMapping::Chord(targets) => {
            let mut col = column![row![
                kind_picker,
                text(crate::i18n::tr(
                    "все цели нажаты, пока вход в зоне",
                    "all targets are held while the input is in the zone"
                ))
                .size(12),
                delete_btn,
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center)
            .wrap()]
            .spacing(6);
            for (ti, t) in targets.iter().enumerate() {
                col = col.push(zone_chord_target_row(zone_idx, map_idx, ti, t, device_kind));
            }
            let mut add = button(text(crate::i18n::tr("Добавить цель", "Add target")).size(12))
                .style(theme::secondary_style)
                .padding([4, 10]);
            if targets.len() < input_engine::profile::MAX_CHORD_TARGETS {
                add = add.on_press(AnalogMessage::ZoneAddChordTarget(zone_idx, map_idx));
            }
            col.push(add).into()
        }
        ParsedZoneMapping::Named { kind: nk, name } => {
            let (label, options) = match nk {
                ZoneMappingKind::Combo => (
                    crate::i18n::tr("Макрос", "Macro"),
                    options_with_current(
                        profile.combos.iter().map(|c| c.name.clone()).collect(),
                        name,
                    ),
                ),
                ZoneMappingKind::Shift => (
                    crate::i18n::tr("Слой", "Layer"),
                    options_with_current(
                        profile.layers.iter().map(|l| l.name.clone()).collect(),
                        name,
                    ),
                ),
                ZoneMappingKind::Rumble => {
                    // Library patterns + profile-local ones (like the button
                    // inspector's rumble overlay, which lists the library).
                    let mut names: Vec<String> =
                        rumble_lib.iter().map(|p| p.name.clone()).collect();
                    for p in &profile.rumble_patterns {
                        if !names.contains(&p.name) {
                            names.push(p.name.clone());
                        }
                    }
                    (
                        crate::i18n::tr("Паттерн", "Pattern"),
                        options_with_current(names, name),
                    )
                }
                _ => (
                    crate::i18n::tr("Radial-меню", "Radial menu"),
                    options_with_current(
                        profile
                            .radial_menus
                            .iter()
                            .map(|m| m.name.clone())
                            .collect(),
                        name,
                    ),
                ),
            };
            row![
                kind_picker,
                text(label).size(13),
                pick_list(options, Some(name.to_string()), move |v| {
                    AnalogMessage::ZoneMappingTargetChanged(zone_idx, map_idx, v)
                }),
                delete_btn,
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center)
            .wrap()
            .into()
        }
        ParsedZoneMapping::Gyro(gk) => row![
            kind_picker,
            text(match gk {
                ZoneMappingKind::GyroToggle => {
                    crate::i18n::tr(
                        "по входу в зону переключает главный выключатель gyro",
                        "toggles the main gyro switch when entering the zone",
                    )
                }
                ZoneMappingKind::GyroOn => crate::i18n::tr(
                    "по входу в зону включает gyro",
                    "enables gyro when entering the zone"
                ),
                _ => crate::i18n::tr(
                    "по входу в зону выключает gyro",
                    "disables gyro when entering the zone"
                ),
            })
            .size(12)
            .style(theme::muted_style),
            delete_btn,
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center)
        .wrap()
        .into(),
    }
}

/// Editor for a single analog input: essentials by default,
/// zones under "Advanced".
pub fn control_editor<'a>(
    profile: &'a Profile,
    control: AnalogControl,
    live: Option<&'a LiveState>,
    zones_open: bool,
    number_edit: Option<&'a NumberEdit>,
    device_kind: &str,
    rumble_lib: &'a [input_engine::rumble::RumblePattern],
) -> Element<'a, AnalogMessage> {
    let mut col = column![text(control.label()).size(16)].spacing(10);

    // Native (прямой) output: stick processing does not reach the game
    // (the physical stick passes through raw); zones still fire their
    // keyboard/mouse actions on top of the direct input.
    if profile.output_device == "native" {
        col = col.push(
            text(crate::i18n::tr("Прямой вывод: эти настройки не применяются к игре — физический стик идёт напрямую. Зоны по-прежнему дают клавиши/мышь поверх прямого ввода.", "Direct output: these settings do not apply to the game — the physical stick goes direct. Zones still provide keys/mouse on top of direct input."))
                .size(12)
                .style(theme::muted_style),
        );
    }

    // Live visualizer of the selected input only.
    match live {
        Some(live) => {
            if control.is_stick() {
                let (x, y, dz, odz) = match control {
                    AnalogControl::LeftStick => (
                        live.lx,
                        live.ly,
                        profile.analog.left_stick.deadzone,
                        profile.analog.left_stick.outer_deadzone,
                    ),
                    _ => (
                        live.rx,
                        live.ry,
                        profile.analog.right_stick.deadzone,
                        profile.analog.right_stick.outer_deadzone,
                    ),
                };
                let stick: Element<'a, String> = canvas::Canvas::new(StickView {
                    x,
                    y,
                    deadzone: dz,
                    outer_deadzone: odz,
                })
                .width(Length::Fixed(150.0))
                .height(Length::Fixed(150.0))
                .into();
                col = col.push(
                    row![
                        stick.map(|_| AnalogMessage::Ignore),
                        text(format!("({x}, {y})"))
                            .size(13)
                            .style(theme::muted_style),
                    ]
                    .spacing(12)
                    .align_y(iced::Alignment::Center),
                );
            } else {
                let v = match control {
                    AnalogControl::LeftTrigger => live.lt,
                    _ => live.rt,
                };
                col = col.push(
                    row![
                        text(format!("{v} / 255")).size(13),
                        progress_bar(0.0..=255.0, v as f32).width(Length::Fixed(200.0)),
                    ]
                    .spacing(8)
                    .align_y(iced::Alignment::Center),
                );
            }
        }
        None => {
            col = col.push(
                text(crate::i18n::tr(
                    "живое состояние недоступно — устройство не подключено",
                    "live state unavailable — device not connected",
                ))
                .size(12)
                .style(theme::muted_style),
            );
        }
    }

    // The Sticks and Triggers nav tabs are separate editors (user request
    // 2026-12-20): show only the two controls of the active family, so the
    // Triggers tab no longer duplicates the stick settings and vice versa.
    let mut controls_row = row![].spacing(6);
    for c in control.family() {
        controls_row = controls_row.push(chip(
            c.label().to_string(),
            control == c,
            AnalogMessage::SelectControl(c),
        ));
    }
    col = col.push(controls_row.wrap());

    let dz = deadzone_of(profile, control);
    let odz = outer_deadzone_of(profile, control);
    // Two-handle range slider (user request 2026-12-19): left handle —
    // inner deadzone, right handle — outer deadzone (full scale from it).
    let range: Element<'a, RangeEdit> = canvas::Canvas::new(RangeSlider {
        inner: dz,
        outer: odz,
    })
    .width(Length::Fill)
    .height(Length::Fixed(24.0))
    .into();
    col = col.push(
        row![
            text(crate::i18n::tr("Мёртвая зона", "Deadzone")).size(13),
            range.map(|e| match e {
                RangeEdit::InnerChanged(v) => AnalogMessage::DeadzoneChanged(v),
                RangeEdit::OuterChanged(v) => AnalogMessage::OuterDeadzoneChanged(v),
                RangeEdit::Released => AnalogMessage::SliderReleased,
            }),
            column![
                text(crate::i18n::tr("внутр.", "inner")).size(11).style(theme::muted_style),
                nf(
                    NumberTarget::Deadzone(control),
                    format!("{dz:.2}"),
                    number_edit,
                ),
            ]
            .spacing(2)
            .align_x(iced::Alignment::Center),
            column![
                text(crate::i18n::tr("наруж.", "outer")).size(11).style(theme::muted_style),
                nf(
                    NumberTarget::OuterDeadzone(control),
                    format!("{odz:.2}"),
                    number_edit,
                ),
            ]
            .spacing(2)
            .align_x(iced::Alignment::Center),
            help_tip(crate::i18n::tr("Левая точка — внутренняя зона (до неё вход = 0), правая — наружная (от неё — полный ход). Между точками ход растягивается линейно.", "The left point is the inner deadzone (input is 0 up to it), the right point is the outer deadzone (full travel from there). Between the points, travel is stretched linearly.")),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center),
    );
    // Stick filtering (user request 2026-12-19): jitter↔smooth, an analog
    // of the GameSir Nexus RC-filtering slider. Sticks only.
    if control.is_stick() {
        let filtering = filtering_of(profile, control);
        col = col.push(
            row![
                text(crate::i18n::tr("Фильтрация", "Filtering")).size(13),
                text("Jitter").size(11).style(theme::muted_style),
                slider(-1.0..=1.0, filtering, AnalogMessage::StickFilteringChanged)
                    .style(theme::slider_style)
                    .step(0.05_f32)
                    .on_release(AnalogMessage::SliderReleased),
                text("Smooth").size(11).style(theme::muted_style),
                nf(
                    NumberTarget::StickFiltering(control),
                    format!("{filtering:.2}"),
                    number_edit,
                ),
                help_tip(crate::i18n::tr("Jitter — сырой сигнал, резкие движения усиливаются (точнее, но шумнее); 0 — без обработки; Smooth — сглаживание дрожания ценой небольшой задержки. Аналог RC-фильтра GameSir Nexus; искусственный шум не добавляется.", "Jitter is the raw signal with sharp movements amplified (more precise, but noisier); 0 means no processing; Smooth reduces jitter at the cost of a small delay. Similar to the GameSir Nexus RC filter; no artificial noise is added.")),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center),
        );
    }
    let curve = curve_of(profile, control);
    let mut curve_row = row![text(crate::i18n::tr("Кривая", "Curve"))
        .size(13)
        .style(theme::muted_style)]
    .spacing(6)
    .align_y(iced::Alignment::Center);
    for preset in [
        CurvePreset::Linear,
        CurvePreset::Smooth,
        CurvePreset::Standard,
        CurvePreset::Sharp,
        CurvePreset::SCurve,
        CurvePreset::Staircase,
        CurvePreset::Custom,
    ] {
        curve_row = curve_row.push(chip(
            preset.label().to_string(),
            preset.is_active(curve),
            AnalogMessage::ApplyCurvePreset(preset),
        ));
    }
    curve_row = curve_row.push(help_tip(crate::i18n::tr("Кривые устройства (stick-curve) правятся через CLI по safety-модели; здесь — кривые профиля движка.", "Device curves (stick-curve) are edited through the CLI under the safety model; these are the engine profile curves.")));
    col = col.push(curve_row.wrap());
    if let Curve::Exponential { exponent } = curve {
        col = col.push(
            row![
                text(crate::tr_format!(
                    "Показатель: {exponent:.1}",
                    "Exponent: {exponent:.1}"
                ))
                .size(13),
                slider(0.5..=3.0, *exponent, AnalogMessage::ExponentChanged)
                    .style(theme::slider_style)
                    .step(0.1_f32)
                    .on_release(AnalogMessage::SliderReleased),
                nf(
                    NumberTarget::Exponent(control),
                    format!("{exponent:.1}"),
                    number_edit,
                ),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center),
        );
    }
    let editable = matches!(curve, Curve::Custom { .. });
    let curve_el: Element<'a, crate::widgets::curve_view::CurveEdit> =
        canvas::Canvas::new(CurveView {
            curve: curve.clone(),
            editable,
        })
        .width(Length::Fixed(280.0))
        .height(Length::Fixed(180.0))
        .into();
    let curve_el = curve_el.map(|e| match e {
        crate::widgets::curve_view::CurveEdit::PointMoved(i, y) => {
            AnalogMessage::CustomPointChanged(i, y)
        }
    });
    if editable {
        col = col.push(
            row![
                curve_el,
                help_tip(crate::i18n::tr("Тяните точки на графике вверх/вниз (концы закреплены). Кривая сэмплируется в 7 точек.", "Drag the points on the graph up or down (the ends are fixed). The curve is sampled into 7 points.")),
            ]
            .spacing(6)
            .align_y(iced::Alignment::Center),
        );
    } else {
        col = col.push(curve_el);
    }
    if control.is_stick() {
        let (inv_x, inv_y) = match control {
            AnalogControl::LeftStick => (
                profile.analog.left_stick.invert_x,
                profile.analog.left_stick.invert_y,
            ),
            _ => (
                profile.analog.right_stick.invert_x,
                profile.analog.right_stick.invert_y,
            ),
        };
        col = col.push(
            row![
                checkbox(crate::i18n::tr("Инверсия X", "Invert X"), inv_x)
                    .on_toggle(AnalogMessage::InvertX),
                checkbox(crate::i18n::tr("Инверсия Y", "Invert Y"), inv_y)
                    .on_toggle(AnalogMessage::InvertY),
            ]
            .spacing(8),
        );
    }

    // Stick→mouse for the selected stick (independent of the other stick):
    // it used to live in the "Gyro and mouse" panel as a single shared setting.
    if control.is_stick() {
        if let Some(sm) = stick_mouse_side(profile, control) {
            col = col.push(text(crate::i18n::tr("Стик в мышь", "Stick to mouse")).size(14));
            col = col.push(
                checkbox(
                    crate::i18n::tr("Стик в мышь включён", "Stick to mouse enabled"),
                    sm.enabled,
                )
                .on_toggle(AnalogMessage::StickMouseEnabled),
            );
            col = col.push(
                row![
                    checkbox(crate::i18n::tr("Инверсия X", "Invert X"), sm.invert_x)
                        .on_toggle(AnalogMessage::StickMouseInvertX),
                    checkbox(crate::i18n::tr("Инверсия Y", "Invert Y"), sm.invert_y)
                        .on_toggle(AnalogMessage::StickMouseInvertY),
                ]
                .spacing(8),
            );
            col = col.push(
                row![
                    text(crate::tr_format!(
                        "Чувствительность X: {:.0}",
                        "Sensitivity X: {:.0}",
                        sm.sensitivity_x
                    ))
                    .size(13),
                    slider(
                        0.0..=5000.0,
                        sm.sensitivity_x,
                        AnalogMessage::StickMouseSensitivityX
                    )
                    .style(theme::slider_style)
                    .step(50.0_f32)
                    .on_release(AnalogMessage::SliderReleased),
                    nf(
                        NumberTarget::StickMouseSensX(control),
                        format!("{:.0}", sm.sensitivity_x),
                        number_edit,
                    ),
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center),
            );
            col = col.push(
                row![
                    text(crate::tr_format!(
                        "Чувствительность Y: {:.0}",
                        "Sensitivity Y: {:.0}",
                        sm.sensitivity_y
                    ))
                    .size(13),
                    slider(
                        0.0..=5000.0,
                        sm.sensitivity_y,
                        AnalogMessage::StickMouseSensitivityY
                    )
                    .style(theme::slider_style)
                    .step(50.0_f32)
                    .on_release(AnalogMessage::SliderReleased),
                    nf(
                        NumberTarget::StickMouseSensY(control),
                        format!("{:.0}", sm.sensitivity_y),
                        number_edit,
                    ),
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center),
            );
            col = col.push(
                row![
                    text(crate::tr_format!(
                        "Мёртвая зона: {:.2}",
                        "Deadzone: {:.2}",
                        sm.deadzone
                    ))
                    .size(13),
                    slider(0.0..=0.9, sm.deadzone, AnalogMessage::StickMouseDeadzone)
                        .style(theme::slider_style)
                        .step(0.05_f32)
                        .on_release(AnalogMessage::SliderReleased),
                    nf(
                        NumberTarget::StickMouseDeadzone(control),
                        format!("{:.2}", sm.deadzone),
                        number_edit,
                    ),
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center),
            );
        }
    }

    // Zones — progressive disclosure.
    col = col.push(
        row![
            button(
                row![
                    text(crate::i18n::tr("Дополнительно: зоны", "Advanced: zones")).size(13),
                    icon::icon(
                        if zones_open {
                            Icon::ChevronDown
                        } else {
                            Icon::ChevronRight
                        },
                        12.0,
                        if zones_open { Tone::Accent } else { Tone::Text },
                    ),
                ]
                .spacing(6)
                .align_y(iced::Alignment::Center),
            )
            .style(theme::chip_style(zones_open))
            .padding([5, 12])
            .on_press(AnalogMessage::ToggleZones),
            help_tip(crate::i18n::tr("Зона срабатывает по величине входа: [min, max). До 3 маппингов — тип и цель выбираются списками, без ввода кодов вручную.", "A zone triggers by input magnitude: [min, max). Up to 3 mappings — type and target are chosen from lists, without entering codes manually.")),
        ]
        .spacing(6)
        .align_y(iced::Alignment::Center),
    );
    if zones_open {
        let mut zones_col = column![].spacing(8);
        for (idx, zone) in zones_of(profile, control).iter().enumerate() {
            zones_col = zones_col.push(
                row![
                    text(crate::tr_format!("Зона {}", "Zone {}", idx + 1)).size(13),
                    text_input(crate::i18n::tr("имя зоны", "zone name"), &zone.name)
                        .style(theme::text_input_style)
                        .on_input(move |s| AnalogMessage::ZoneNameChanged(idx, s))
                        .width(Length::Fixed(120.0)),
                    button(text(crate::i18n::tr("Удалить", "Delete")).size(12))
                        .style(theme::danger_style_button)
                        .padding([4, 10])
                        .on_press(AnalogMessage::DeleteZone(idx)),
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center),
            );
            zones_col = zones_col.push(
                row![
                    text(format!("min: {:.2}", zone.min)).size(13),
                    slider(0.0..=1.0, zone.min, move |v| AnalogMessage::ZoneMinChanged(
                        idx, v
                    ))
                    .style(theme::slider_style)
                    .step(0.05_f32)
                    .on_release(AnalogMessage::SliderReleased),
                    nf(
                        NumberTarget::ZoneMin(control, idx),
                        format!("{:.2}", zone.min),
                        number_edit,
                    ),
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center),
            );
            zones_col = zones_col.push(
                row![
                    text(format!("max: {:.2}", zone.max)).size(13),
                    slider(0.0..=1.0, zone.max, move |v| AnalogMessage::ZoneMaxChanged(
                        idx, v
                    ))
                    .style(theme::slider_style)
                    .step(0.05_f32)
                    .on_release(AnalogMessage::SliderReleased),
                    nf(
                        NumberTarget::ZoneMax(control, idx),
                        format!("{:.2}", zone.max),
                        number_edit,
                    ),
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center),
            );
            if control.is_stick() {
                let mut dir_row = row![text(crate::i18n::tr("Направление", "Direction")).size(13)]
                    .spacing(6)
                    .align_y(iced::Alignment::Center);
                for (dir, label) in [
                    (ZoneDirection::Any, crate::i18n::tr("любое", "any")),
                    (ZoneDirection::Up, crate::i18n::tr("вверх", "up")),
                    (ZoneDirection::Down, crate::i18n::tr("вниз", "down")),
                    (ZoneDirection::Left, crate::i18n::tr("влево", "left")),
                    (ZoneDirection::Right, crate::i18n::tr("вправо", "right")),
                ] {
                    dir_row = dir_row.push(chip(
                        label.to_string(),
                        zone.direction == dir,
                        AnalogMessage::ZoneDirectionChanged(idx, dir),
                    ));
                }
                zones_col = zones_col.push(dir_row);
            }
            zones_col = zones_col.push(
                row![
                    text(crate::i18n::tr("Маппинги", "Mappings")).size(13),
                    help_tip(crate::i18n::tr("Режимы как у кнопок: клавиша/кнопка/мышь и Комбо держатся, пока вход в зоне; Turbo повторяет цель с частотой; Toggle защёлкивает цель по входу в зону; Макрос и действия gyro срабатывают по входу; Shift активен в зоне; Radial открывается в зоне, сектор выбирается правым стиком и срабатывает при выходе из зоны; Вибрация играет паттерн по входу в зону и останавливается при выходе (удобно для аналоговых триггеров без цифрового фронта).", "Modes work as they do for buttons: key/button/mouse and Combo are held while the input is in the zone; Turbo repeats the target at a rate; Toggle latches the target when entering the zone; Macro and gyro actions fire on entry; Shift is active in the zone; Radial opens in the zone, the sector is chosen with the right stick and fires when leaving the zone; Rumble plays a pattern when entering the zone and stops when leaving it (useful for analog triggers without a digital edge).")),
                ]
                .spacing(6)
                .align_y(iced::Alignment::Center),
            );
            for (mi, mapping) in zone.mappings.iter().enumerate() {
                zones_col = zones_col.push(zone_mapping_row(
                    idx,
                    mi,
                    mapping,
                    profile,
                    device_kind,
                    control,
                    number_edit,
                    rumble_lib,
                ));
            }
            let mut add_mapping =
                button(text(crate::i18n::tr("Добавить маппинг", "Add mapping")).size(12))
                    .style(theme::secondary_style)
                    .padding([4, 10]);
            if zone.mappings.len() < input_engine::analog::MAX_ZONE_MAPPINGS {
                add_mapping = add_mapping.on_press(AnalogMessage::AddZoneMapping(idx));
            }
            zones_col = zones_col.push(add_mapping);
        }
        zones_col = zones_col.push(
            button(text(crate::i18n::tr("Добавить зону", "Add zone")).size(13))
                .style(theme::secondary_style)
                .padding([5, 12])
                .on_press(AnalogMessage::AddZone),
        );
        col = col.push(
            container(zones_col)
                .style(theme::card_style)
                .padding(10)
                .width(Length::Fill),
        );
    }
    col.into()
}

/// Advanced gyro block for the "Gyro and mouse" panel: target, activation,
/// flick stick, virtual gyro. Essentials (sensitivity, deadzone)
/// live in motion::view.
pub fn gyro_advanced<'a>(
    profile: &'a Profile,
    number_edit: Option<&'a NumberEdit>,
) -> Element<'a, AnalogMessage> {
    let gyro = &profile.gyro;
    let mut col = column![text(crate::i18n::tr(
        "Цель и активация gyro",
        "Gyro target and activation"
    ))
    .size(14)]
    .spacing(8);
    let mut target_row = row![text(crate::i18n::tr("Цель", "Target"))
        .size(13)
        .style(theme::muted_style)]
    .spacing(6)
    .align_y(iced::Alignment::Center);
    for (target, label) in [
        (GyroTarget::Mouse, crate::i18n::tr("мышь", "mouse")),
        (GyroTarget::Stick, crate::i18n::tr("стик", "stick")),
    ] {
        target_row = target_row.push(chip(
            label.to_string(),
            gyro.target == target,
            AnalogMessage::GyroTarget(target),
        ));
    }
    col = col.push(target_row);
    let mut mode_row = row![text(crate::i18n::tr("Режим", "Mode"))
        .size(13)
        .style(theme::muted_style)]
    .spacing(6)
    .align_y(iced::Alignment::Center);
    for (mode, label) in [
        (
            GyroActivationMode::Always,
            crate::i18n::tr("всегда", "always"),
        ),
        (
            GyroActivationMode::Hold,
            crate::i18n::tr("пока зажата", "while held"),
        ),
        (
            GyroActivationMode::Toggle,
            crate::i18n::tr("вкл/выкл нажатием", "toggle on press"),
        ),
    ] {
        mode_row = mode_row.push(chip(
            label.to_string(),
            gyro.activation_mode == mode,
            AnalogMessage::GyroActivationMode(mode),
        ));
    }
    mode_row = mode_row.push(help_tip(crate::i18n::tr("Встроенная мышь геймпада (Fn) и gyro→мышь нельзя включать вместе: курсор будет двигаться вдвойне. Отключите Fn-режим на геймпаде, когда gyro управляет мышью.", "The gamepad built-in mouse (Fn) and gyro→mouse must not be enabled together: the cursor will move twice as much. Turn off Fn mode on the gamepad when gyro controls the mouse.")));
    col = col.push(mode_row);
    col = col.push(
        row![
            text(crate::i18n::tr("Кнопка-активатор", "Activator button")).size(13),
            text_input(
                crate::i18n::tr(
                    "LT (пусто — gyro всегда активен)",
                    "LT (empty — gyro always active)"
                ),
                gyro.activation_button.as_deref().unwrap_or(""),
            )
            .style(theme::text_input_style)
            .on_input(AnalogMessage::GyroActivationChanged)
            .width(Length::Fixed(220.0)),
            checkbox(
                crate::i18n::tr("активен, пока НЕ нажата", "active while NOT pressed"),
                gyro.activation_invert
            )
            .on_toggle(AnalogMessage::GyroActivationInvert),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center)
        .wrap(),
    );
    col = col.push(
        row![
            text(crate::tr_format!(
                "Полное отклонение стика при: {:.0} °/с",
                "Full stick deflection at: {:.0} °/s",
                gyro.stick_full_scale_dps
            ))
            .size(13),
            slider(
                10.0..=2000.0,
                gyro.stick_full_scale_dps,
                AnalogMessage::GyroFullScaleChanged,
            )
            .style(theme::slider_style)
            .step(10.0_f32)
            .on_release(AnalogMessage::SliderReleased),
            nf(
                NumberTarget::GyroFullScale,
                format!("{:.0}", gyro.stick_full_scale_dps),
                number_edit,
            ),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center),
    );
    col = col.push(text("Flick stick").size(14));
    col = col.push(
        checkbox(
            crate::i18n::tr("Flick stick включён", "Flick stick enabled"),
            gyro.flick.enabled,
        )
        .on_toggle(AnalogMessage::FlickEnabled),
    );
    col = col.push(
        row![
            text(crate::tr_format!(
                "Порог: {:.0} °/с",
                "Threshold: {:.0} °/s",
                gyro.flick.threshold_dps
            ))
            .size(13),
            slider(
                10.0..=2000.0,
                gyro.flick.threshold_dps,
                AnalogMessage::FlickThresholdChanged,
            )
            .style(theme::slider_style)
            .step(10.0_f32)
            .on_release(AnalogMessage::SliderReleased),
            nf(
                NumberTarget::FlickThreshold,
                format!("{:.0}", gyro.flick.threshold_dps),
                number_edit,
            ),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center),
    );
    col = col.push(
        row![
            text(crate::tr_format!(
                "Длительность: {} мс",
                "Duration: {} ms",
                gyro.flick.duration_ms
            ))
            .size(13),
            slider(
                0.0..=1000.0,
                gyro.flick.duration_ms as f32,
                AnalogMessage::FlickDurationChanged,
            )
            .style(theme::slider_style)
            .step(10.0_f32)
            .on_release(AnalogMessage::SliderReleased),
            nf(
                NumberTarget::FlickDuration,
                format!("{}", gyro.flick.duration_ms),
                number_edit,
            ),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center),
    );
    col = col.push(
        row![
            text(crate::tr_format!(
                "Кулдаун: {} мс",
                "Cooldown: {} ms",
                gyro.flick.cooldown_ms
            ))
            .size(13),
            slider(
                0.0..=2000.0,
                gyro.flick.cooldown_ms as f32,
                AnalogMessage::FlickCooldownChanged,
            )
            .style(theme::slider_style)
            .step(50.0_f32)
            .on_release(AnalogMessage::SliderReleased),
            nf(
                NumberTarget::FlickCooldown,
                format!("{}", gyro.flick.cooldown_ms),
                number_edit,
            ),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center),
    );
    col = col.push(
        row![
            text(crate::tr_format!(
                "Величина: {:.2}",
                "Magnitude: {:.2}",
                gyro.flick.magnitude
            ))
            .size(13),
            slider(
                0.0..=1.0,
                gyro.flick.magnitude,
                AnalogMessage::FlickMagnitudeChanged
            )
            .style(theme::slider_style)
            .step(0.05_f32)
            .on_release(AnalogMessage::SliderReleased),
            nf(
                NumberTarget::FlickMagnitude,
                format!("{:.2}", gyro.flick.magnitude),
                number_edit,
            ),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center),
    );
    col = col.push(
        text(crate::i18n::tr(
            "Virtual gyro (стик в gyro для игр)",
            "Virtual gyro (stick to gyro for games)",
        ))
        .size(14),
    );
    col = col.push(
        checkbox(
            crate::i18n::tr("Virtual gyro включён", "Virtual gyro enabled"),
            gyro.virtual_gyro.enabled,
        )
        .on_toggle(AnalogMessage::VirtualEnabled),
    );
    let mut source_row = row![text(crate::i18n::tr("Источник", "Source"))
        .size(13)
        .style(theme::muted_style)]
    .spacing(6)
    .align_y(iced::Alignment::Center);
    for (source, label) in [
        (
            VirtualGyroSource::LeftStick,
            crate::i18n::tr("левый стик", "left stick"),
        ),
        (
            VirtualGyroSource::RightStick,
            crate::i18n::tr("правый стик", "right stick"),
        ),
    ] {
        source_row = source_row.push(chip(
            label.to_string(),
            gyro.virtual_gyro.source == source,
            AnalogMessage::VirtualSource(source),
        ));
    }
    col = col.push(source_row);
    col = col.push(
        row![
            text(crate::tr_format!(
                "Шкала: {:.0} °/с при полном отклонении",
                "Scale: {:.0} °/s at full deflection",
                gyro.virtual_gyro.scale_dps
            ))
            .size(13),
            slider(
                1.0..=2000.0,
                gyro.virtual_gyro.scale_dps,
                AnalogMessage::VirtualScaleChanged,
            )
            .style(theme::slider_style)
            .step(10.0_f32)
            .on_release(AnalogMessage::SliderReleased),
            nf(
                NumberTarget::VirtualScale,
                format!("{:.0}", gyro.virtual_gyro.scale_dps),
                number_edit,
            ),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center),
    );
    col = col.push(
        row![
            checkbox(
                crate::i18n::tr("Инверсия X", "Invert X"),
                gyro.virtual_gyro.invert_x
            )
            .on_toggle(AnalogMessage::VirtualInvertX),
            checkbox(
                crate::i18n::tr("Инверсия Y", "Invert Y"),
                gyro.virtual_gyro.invert_y
            )
            .on_toggle(AnalogMessage::VirtualInvertY),
        ]
        .spacing(8),
    );
    col.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn family_separates_stick_and_trigger_tabs() {
        // Sticks tab: only the two sticks, never a trigger (user request 2026-12-20).
        for c in [AnalogControl::LeftStick, AnalogControl::RightStick] {
            let fam = c.family();
            assert_eq!(fam, [AnalogControl::LeftStick, AnalogControl::RightStick]);
            assert!(fam.iter().all(|x| x.is_stick()));
            assert!(fam.contains(&c));
        }
        // Triggers tab: only the two triggers, never a stick.
        for c in [AnalogControl::LeftTrigger, AnalogControl::RightTrigger] {
            let fam = c.family();
            assert_eq!(
                fam,
                [AnalogControl::LeftTrigger, AnalogControl::RightTrigger]
            );
            assert!(fam.iter().all(|x| !x.is_stick()));
            assert!(fam.contains(&c));
        }
    }

    fn sample() -> Profile {
        let text = include_str!("../../../../profiles/advanced.toml");
        Profile::from_toml(text).unwrap()
    }

    #[test]
    fn mut_helpers_hit_selected_control() {
        let mut p = sample();
        *deadzone_mut(&mut p, AnalogControl::RightStick) = 0.2;
        assert_eq!(deadzone_of(&p, AnalogControl::RightStick), 0.2);
        assert_eq!(deadzone_of(&p, AnalogControl::LeftStick), 0.08);
        *curve_mut(&mut p, AnalogControl::LeftTrigger) = Curve::Exponential { exponent: 2.0 };
        assert!(matches!(
            curve_of(&p, AnalogControl::LeftTrigger),
            Curve::Exponential { .. }
        ));
        assert_eq!(zones_of(&p, AnalogControl::LeftStick).len(), 2);
        zones_mut(&mut p, AnalogControl::RightTrigger).push(AnalogZone {
            name: "half".into(),
            min: 0.5,
            max: 1.0,
            mappings: vec![],
            direction: input_engine::analog::ZoneDirection::Any,
        });
        assert_eq!(zones_of(&p, AnalogControl::RightTrigger).len(), 1);
        assert_eq!(zones_of(&p, AnalogControl::LeftTrigger).len(), 1);
        // Stick→mouse is independent per stick; triggers have no side.
        // (advanced.toml enables the right stick in the fixture — disable it explicitly)
        stick_mouse_side_mut(&mut p, AnalogControl::LeftStick)
            .unwrap()
            .enabled = true;
        stick_mouse_side_mut(&mut p, AnalogControl::RightStick)
            .unwrap()
            .enabled = false;
        assert!(
            stick_mouse_side(&p, AnalogControl::LeftStick)
                .unwrap()
                .enabled
        );
        assert!(
            !stick_mouse_side(&p, AnalogControl::RightStick)
                .unwrap()
                .enabled
        );
        assert!(stick_mouse_side(&p, AnalogControl::LeftTrigger).is_none());
        assert!(stick_mouse_side_mut(&mut p, AnalogControl::RightTrigger).is_none());
    }

    #[test]
    fn zone_mapping_parse_build_roundtrip() {
        for (m, kind, code) in [
            ("key:KEY_W", ZoneMappingKind::Key, "KEY_W"),
            ("button:A", ZoneMappingKind::Button, "A"),
            ("mouse:BTN_LEFT", ZoneMappingKind::Mouse, "BTN_LEFT"),
            ("mouse:BTN_WHEEL_UP", ZoneMappingKind::Mouse, "BTN_WHEEL_UP"),
        ] {
            let (k, c) = parse_zone_mapping(m);
            assert_eq!(k, kind);
            assert_eq!(c, code);
            assert_eq!(build_zone_mapping(k, c), m);
        }
        // An unknown format is not lost: it is shown as a key with the code.
        let (k, c) = parse_zone_mapping("weird");
        assert_eq!(k, ZoneMappingKind::Key);
        assert_eq!(c, "weird");
        assert_eq!(
            build_zone_mapping(ZoneMappingKind::Button, "LT"),
            "button:LT"
        );
    }

    #[test]
    fn zone_mapping_all_button_modes_parse_and_build() {
        // Turbo: rate and inner target.
        let p = parse_zone_mapping_full("turbo:10:mouse:BTN_WHEEL_UP");
        assert_eq!(p.kind(), ZoneMappingKind::Turbo);
        match p {
            ParsedZoneMapping::Turbo {
                rate_hz,
                inner,
                code,
            } => {
                assert_eq!(rate_hz, 10);
                assert_eq!(inner, ZoneMappingKind::Mouse);
                assert_eq!(code, "BTN_WHEEL_UP");
            }
            other => panic!("ожидался Turbo, получено {other:?}"),
        }
        assert_eq!(
            build_turbo_mapping(10, ZoneMappingKind::Mouse, "BTN_WHEEL_UP"),
            "turbo:10:mouse:BTN_WHEEL_UP"
        );
        // Toggle: inner target.
        assert_eq!(
            build_toggle_mapping(ZoneMappingKind::Key, "KEY_R"),
            "toggle:key:KEY_R"
        );
        match parse_zone_mapping_full("toggle:button:A") {
            ParsedZoneMapping::Toggle { inner, code } => {
                assert_eq!(inner, ZoneMappingKind::Button);
                assert_eq!(code, "A");
            }
            other => panic!("ожидался Toggle, получено {other:?}"),
        }
        // Chord: targets joined with '+'.
        let targets = chord_targets_of("chord:key:KEY_LEFTCTRL+button:A+mouse:BTN_LEFT");
        assert_eq!(
            targets,
            vec![
                (ZoneMappingKind::Key, "KEY_LEFTCTRL".to_string()),
                (ZoneMappingKind::Button, "A".to_string()),
                (ZoneMappingKind::Mouse, "BTN_LEFT".to_string()),
            ]
        );
        assert_eq!(
            build_chord_mapping(&targets),
            "chord:key:KEY_LEFTCTRL+button:A+mouse:BTN_LEFT"
        );
        assert_eq!(
            parse_zone_mapping_full("chord:key:KEY_A+key:KEY_B").kind(),
            ZoneMappingKind::Chord
        );
        // Named actions and gyro.
        for (m, kind, name) in [
            ("combo:reload", ZoneMappingKind::Combo, "reload"),
            ("shift:aim", ZoneMappingKind::Shift, "aim"),
            ("radial:menu1", ZoneMappingKind::Radial, "menu1"),
            ("rumble:recoil", ZoneMappingKind::Rumble, "recoil"),
        ] {
            match parse_zone_mapping_full(m) {
                ParsedZoneMapping::Named { kind: k, name: n } => {
                    assert_eq!(k, kind);
                    assert_eq!(n, name);
                }
                other => panic!("ожидалось Named для {m}, получено {other:?}"),
            }
            assert_eq!(build_zone_mapping(kind, name), m);
        }
        for (m, kind) in [
            ("gyro_toggle", ZoneMappingKind::GyroToggle),
            ("gyro_on", ZoneMappingKind::GyroOn),
            ("gyro_off", ZoneMappingKind::GyroOff),
        ] {
            assert_eq!(parse_zone_mapping_full(m).kind(), kind);
            assert_eq!(build_zone_mapping(kind, ""), m);
        }
        // The compatibility parse_zone_mapping returns the kind and the inner target's code.
        assert_eq!(
            parse_zone_mapping("turbo:5:button:B"),
            (ZoneMappingKind::Turbo, "B")
        );
        assert_eq!(
            parse_zone_mapping("toggle:key:KEY_R"),
            (ZoneMappingKind::Toggle, "KEY_R")
        );
    }

    #[test]
    fn curve_presets_build_valid_curves_and_custom_has_7_points() {
        for preset in [
            CurvePreset::Linear,
            CurvePreset::Smooth,
            CurvePreset::Standard,
            CurvePreset::Sharp,
            CurvePreset::SCurve,
            CurvePreset::Staircase,
        ] {
            let curve = preset.to_curve(&Curve::Linear);
            assert!(curve.is_valid(), "пресет {preset:?} невалиден");
            assert!(preset.is_active(&curve), "пресет {preset:?} не активен");
        }
        // "Custom" samples the current curve into 7 points.
        let custom = CurvePreset::Custom.to_curve(&Curve::Exponential { exponent: 2.0 });
        match &custom {
            Curve::Custom { points } => {
                assert_eq!(points.len(), 7);
                assert_eq!(points[0], (0.0, 0.0));
                assert_eq!(points[6].0, 1.0);
                assert!((points[6].1 - 1.0).abs() < 1e-6);
            }
            other => panic!("ожидалась кастомная кривая, получен {other:?}"),
        }
        assert!(CurvePreset::Custom.is_active(&custom));
    }
}
