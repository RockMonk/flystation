//! Маппинг: редактор аналогового входа (UI 2.0, этап 6c.3) —
//! живой визуализатор выбранного стика/триггера, deadzone, кривая
//! отклика, инверсии; зоны — под «Дополнительно» (прогрессивное
//! раскрытие). Расширенные настройки gyro (цель, активатор, flick,
//! virtual gyro) вынесены в gyro_advanced для панели «Gyro и мышь».
//! Все правки идут через ProfileDraft в app.rs.
//!
//! Кривые устройства (stick-curve в конфиге пада) здесь не правятся:
//! они пишутся по safety-модели фазы 5 через CLI `stick-curve`,
//! UI редактирует кривые профиля движка.

use crate::number_edit::{NumberEdit, NumberTarget};
use crate::pages::layout::{key_choices, mouse_choices, options_with_current};
use crate::theme;
use crate::widgets::curve_view::CurveView;
use crate::widgets::icon::{self, Icon, Tone};
use crate::widgets::number_field::number_field;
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
            Self::LeftStick => "Левый стик",
            Self::RightStick => "Правый стик",
            Self::LeftTrigger => "Левый триггер",
            Self::RightTrigger => "Правый триггер",
        }
    }

    pub fn is_stick(self) -> bool {
        matches!(self, Self::LeftStick | Self::RightStick)
    }
}

/// Пресеты кривой отклика. «Своя» — 7 точек с перетаскиванием на
/// графике (замечание пользователя 2026-12-06).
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
            Self::Linear => "Линейная",
            Self::Smooth => "Плавная",
            Self::Standard => "Стандарт",
            Self::Sharp => "Резкая",
            Self::SCurve => "S-кривая",
            Self::Staircase => "Ступень",
            Self::Custom => "Своя (7 точек)",
        }
    }

    /// Кривая пресета; «Своя» сэмплирует текущую кривую в 7 точек.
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

    /// Активен ли пресет для текущей кривой (для подсветки чипа).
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
    ApplyCurvePreset(CurvePreset),
    ExponentChanged(f32),
    /// Перетаскивание точки кастомной кривой на графике.
    CustomPointChanged(usize, f32),
    InvertX(bool),
    InvertY(bool),
    ZoneNameChanged(usize, String),
    ZoneMinChanged(usize, f32),
    ZoneMaxChanged(usize, f32),
    ZoneDirectionChanged(usize, ZoneDirection),
    /// Структурный редактор маппингов зоны: тип + цель из списка.
    ZoneMappingKindChanged(usize, usize, ZoneMappingKind),
    ZoneMappingTargetChanged(usize, usize, String),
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
    /// Ручной ввод числа (слайдеры): клик по числу открывает поле,
    /// Enter применяет.
    NumberEditStarted(NumberTarget),
    NumberTextChanged(String),
    NumberSubmitted,
}

/// Тип маппинга зоны: префикс строки движка (`key:`/`button:`/`mouse:`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZoneMappingKind {
    Key,
    Button,
    Mouse,
}

impl ZoneMappingKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Key => "Клавиша",
            Self::Button => "Кнопка пада",
            Self::Mouse => "Мышь",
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
}

impl std::fmt::Display for ZoneMappingKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

/// Разбор строки маппинга зоны; незнакомый формат показываем как
/// клавишу с исходным кодом (список сохраняет текущее значение).
pub fn parse_zone_mapping(m: &str) -> (ZoneMappingKind, &str) {
    if let Some(code) = m.strip_prefix("key:") {
        (ZoneMappingKind::Key, code)
    } else if let Some(code) = m.strip_prefix("button:") {
        (ZoneMappingKind::Button, code)
    } else if let Some(code) = m.strip_prefix("mouse:") {
        (ZoneMappingKind::Mouse, code)
    } else {
        (ZoneMappingKind::Key, m)
    }
}

pub fn build_zone_mapping(kind: ZoneMappingKind, code: &str) -> String {
    format!("{}{code}", kind.prefix())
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

/// Число-кнопка ручного ввода для сообщений этой страницы.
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

/// Один маппинг зоны: тип + цель из списка (+ значок мыши) + удаление.
fn zone_mapping_row<'a>(
    zone_idx: usize,
    map_idx: usize,
    mapping: &'a str,
    device_kind: &str,
) -> Element<'a, AnalogMessage> {
    let (kind, code) = parse_zone_mapping(mapping);
    let kind_picker = pick_list(
        vec![
            ZoneMappingKind::Key,
            ZoneMappingKind::Button,
            ZoneMappingKind::Mouse,
        ],
        Some(kind),
        move |k| AnalogMessage::ZoneMappingKindChanged(zone_idx, map_idx, k),
    );
    let target_picker: Element<'a, AnalogMessage> = match kind {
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
        ZoneMappingKind::Mouse => {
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
    };
    row![
        kind_picker,
        target_picker,
        button(text("Удалить").size(12))
            .style(theme::danger_style_button)
            .padding([4, 10])
            .on_press(AnalogMessage::DeleteZoneMapping(zone_idx, map_idx)),
    ]
    .spacing(8)
    .align_y(iced::Alignment::Center)
    .wrap()
    .into()
}

/// Редактор одного аналогового входа: essentials по умолчанию,
/// зоны — под «Дополнительно».
pub fn control_editor<'a>(
    profile: &'a Profile,
    control: AnalogControl,
    live: Option<&'a LiveState>,
    zones_open: bool,
    number_edit: Option<&'a NumberEdit>,
    device_kind: &str,
) -> Element<'a, AnalogMessage> {
    let mut col = column![text(control.label()).size(16)].spacing(10);

    // Живой визуализатор только выбранного входа.
    match live {
        Some(live) => {
            if control.is_stick() {
                let (x, y, dz) = match control {
                    AnalogControl::LeftStick => {
                        (live.lx, live.ly, profile.analog.left_stick.deadzone)
                    }
                    _ => (live.rx, live.ry, profile.analog.right_stick.deadzone),
                };
                let stick: Element<'a, String> =
                    canvas::Canvas::new(StickView { x, y, deadzone: dz })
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
                text("живое состояние недоступно — устройство не подключено")
                    .size(12)
                    .style(theme::muted_style),
            );
        }
    }

    let mut controls_row = row![].spacing(6);
    for c in [
        AnalogControl::LeftStick,
        AnalogControl::RightStick,
        AnalogControl::LeftTrigger,
        AnalogControl::RightTrigger,
    ] {
        controls_row = controls_row.push(chip(
            c.label().to_string(),
            control == c,
            AnalogMessage::SelectControl(c),
        ));
    }
    col = col.push(controls_row.wrap());

    let dz = deadzone_of(profile, control);
    col = col.push(
        row![
            text(format!("Мёртвая зона: {dz:.2}")).size(13),
            slider(0.0..=0.9, dz, AnalogMessage::DeadzoneChanged).step(0.01_f32),
            nf(
                NumberTarget::Deadzone(control),
                format!("{dz:.2}"),
                number_edit,
            ),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center),
    );
    let curve = curve_of(profile, control);
    let mut curve_row = row![text("Кривая").size(13).style(theme::muted_style)]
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
    col = col.push(curve_row.wrap());
    if let Curve::Exponential { exponent } = curve {
        col = col.push(
            row![
                text(format!("Показатель: {exponent:.1}")).size(13),
                slider(0.5..=3.0, *exponent, AnalogMessage::ExponentChanged).step(0.1_f32),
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
    col = col.push(curve_el.map(|e| match e {
        crate::widgets::curve_view::CurveEdit::PointMoved(i, y) => {
            AnalogMessage::CustomPointChanged(i, y)
        }
    }));
    if editable {
        col = col.push(
            text("Тяните точки на графике вверх/вниз (концы закреплены). Кривая сэмплируется в 7 точек.")
                .size(12)
                .style(theme::muted_style),
        );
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
                checkbox("Инверсия X", inv_x).on_toggle(AnalogMessage::InvertX),
                checkbox("Инверсия Y", inv_y).on_toggle(AnalogMessage::InvertY),
            ]
            .spacing(8),
        );
    }

    // Зоны — прогрессивное раскрытие.
    col = col.push(
        button(
            row![
                text("Дополнительно: зоны").size(13),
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
    );
    if zones_open {
        let mut zones_col = column![text(
            "Зона срабатывает по величине входа: [min, max). До 3 маппингов — \
             тип и цель выбираются списками, без ввода кодов вручную."
        )
        .size(12)
        .style(theme::muted_style)]
        .spacing(8);
        for (idx, zone) in zones_of(profile, control).iter().enumerate() {
            zones_col = zones_col.push(
                row![
                    text(format!("Зона {}", idx + 1)).size(13),
                    text_input("имя зоны", &zone.name)
                        .on_input(move |s| AnalogMessage::ZoneNameChanged(idx, s))
                        .width(Length::Fixed(120.0)),
                    button(text("Удалить").size(12))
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
                    .step(0.05_f32),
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
                    .step(0.05_f32),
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
                let mut dir_row = row![text("Направление").size(13)]
                    .spacing(6)
                    .align_y(iced::Alignment::Center);
                for (dir, label) in [
                    (ZoneDirection::Any, "любое"),
                    (ZoneDirection::Up, "вверх"),
                    (ZoneDirection::Down, "вниз"),
                    (ZoneDirection::Left, "влево"),
                    (ZoneDirection::Right, "вправо"),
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
                text("Повтор по времени — только через Turbo-назначение маппинга зоны: Turbo включает и выключает цель с заданной частотой, пока стик удерживается в зоне.")
                    .size(12)
                    .style(theme::muted_style),
            );
            zones_col = zones_col.push(text("Маппинги").size(13));
            for (mi, mapping) in zone.mappings.iter().enumerate() {
                zones_col = zones_col.push(zone_mapping_row(idx, mi, mapping, device_kind));
            }
            let mut add_mapping = button(text("Добавить маппинг").size(12))
                .style(theme::secondary_style)
                .padding([4, 10]);
            if zone.mappings.len() < input_engine::analog::MAX_ZONE_MAPPINGS {
                add_mapping = add_mapping.on_press(AnalogMessage::AddZoneMapping(idx));
            }
            zones_col = zones_col.push(add_mapping);
        }
        zones_col = zones_col.push(
            button(text("Добавить зону").size(13))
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
    col = col.push(
        text("Кривые устройства (stick-curve) правятся через CLI по safety-модели; здесь — кривые профиля движка.")
            .size(12)
            .style(theme::muted_style),
    );
    col.into()
}

/// Расширенный блок gyro для панели «Gyro и мышь»: цель, активация,
/// flick stick, virtual gyro. Essentials (чувствительность, deadzone)
/// живут в motion::view.
pub fn gyro_advanced<'a>(
    profile: &'a Profile,
    number_edit: Option<&'a NumberEdit>,
) -> Element<'a, AnalogMessage> {
    let gyro = &profile.gyro;
    let mut col = column![text("Цель и активация gyro").size(14)].spacing(8);
    let mut target_row = row![text("Цель").size(13).style(theme::muted_style)]
        .spacing(6)
        .align_y(iced::Alignment::Center);
    for (target, label) in [(GyroTarget::Mouse, "мышь"), (GyroTarget::Stick, "стик")] {
        target_row = target_row.push(chip(
            label.to_string(),
            gyro.target == target,
            AnalogMessage::GyroTarget(target),
        ));
    }
    col = col.push(target_row);
    let mut mode_row = row![text("Режим").size(13).style(theme::muted_style)]
        .spacing(6)
        .align_y(iced::Alignment::Center);
    for (mode, label) in [
        (GyroActivationMode::Always, "всегда"),
        (GyroActivationMode::Hold, "пока зажата"),
        (GyroActivationMode::Toggle, "вкл/выкл нажатием"),
    ] {
        mode_row = mode_row.push(chip(
            label.to_string(),
            gyro.activation_mode == mode,
            AnalogMessage::GyroActivationMode(mode),
        ));
    }
    col = col.push(mode_row);
    col = col.push(
        text("Встроенная мышь геймпада (Fn) и gyro→мышь нельзя включать вместе: курсор будет двигаться вдвойне. Отключите Fn-режим на геймпаде, когда gyro управляет мышью.")
            .size(12)
            .style(theme::muted_style),
    );
    col = col.push(
        row![
            text("Кнопка-активатор").size(13),
            text_input(
                "LT (пусто — gyro всегда активен)",
                gyro.activation_button.as_deref().unwrap_or(""),
            )
            .on_input(AnalogMessage::GyroActivationChanged)
            .width(Length::Fixed(220.0)),
            checkbox("активен, пока НЕ нажата", gyro.activation_invert)
                .on_toggle(AnalogMessage::GyroActivationInvert),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center)
        .wrap(),
    );
    col = col.push(
        row![
            text(format!(
                "Полное отклонение стика при: {:.0} °/с",
                gyro.stick_full_scale_dps
            ))
            .size(13),
            slider(
                10.0..=2000.0,
                gyro.stick_full_scale_dps,
                AnalogMessage::GyroFullScaleChanged,
            )
            .step(10.0_f32),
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
        checkbox("Flick stick включён", gyro.flick.enabled).on_toggle(AnalogMessage::FlickEnabled),
    );
    col = col.push(
        row![
            text(format!("Порог: {:.0} °/с", gyro.flick.threshold_dps)).size(13),
            slider(
                10.0..=2000.0,
                gyro.flick.threshold_dps,
                AnalogMessage::FlickThresholdChanged,
            )
            .step(10.0_f32),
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
            text(format!("Длительность: {} мс", gyro.flick.duration_ms)).size(13),
            slider(
                0.0..=1000.0,
                gyro.flick.duration_ms as f32,
                AnalogMessage::FlickDurationChanged,
            )
            .step(10.0_f32),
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
            text(format!("Кулдаун: {} мс", gyro.flick.cooldown_ms)).size(13),
            slider(
                0.0..=2000.0,
                gyro.flick.cooldown_ms as f32,
                AnalogMessage::FlickCooldownChanged,
            )
            .step(50.0_f32),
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
            text(format!("Величина: {:.2}", gyro.flick.magnitude)).size(13),
            slider(
                0.0..=1.0,
                gyro.flick.magnitude,
                AnalogMessage::FlickMagnitudeChanged
            )
            .step(0.05_f32),
            nf(
                NumberTarget::FlickMagnitude,
                format!("{:.2}", gyro.flick.magnitude),
                number_edit,
            ),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center),
    );
    col = col.push(text("Virtual gyro (стик в gyro для игр)").size(14));
    col = col.push(
        checkbox("Virtual gyro включён", gyro.virtual_gyro.enabled)
            .on_toggle(AnalogMessage::VirtualEnabled),
    );
    let mut source_row = row![text("Источник").size(13).style(theme::muted_style)]
        .spacing(6)
        .align_y(iced::Alignment::Center);
    for (source, label) in [
        (VirtualGyroSource::LeftStick, "левый стик"),
        (VirtualGyroSource::RightStick, "правый стик"),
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
            text(format!(
                "Шкала: {:.0} °/с при полном отклонении",
                gyro.virtual_gyro.scale_dps
            ))
            .size(13),
            slider(
                1.0..=2000.0,
                gyro.virtual_gyro.scale_dps,
                AnalogMessage::VirtualScaleChanged,
            )
            .step(10.0_f32),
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
            checkbox("Инверсия X", gyro.virtual_gyro.invert_x)
                .on_toggle(AnalogMessage::VirtualInvertX),
            checkbox("Инверсия Y", gyro.virtual_gyro.invert_y)
                .on_toggle(AnalogMessage::VirtualInvertY),
        ]
        .spacing(8),
    );
    col.into()
}

#[cfg(test)]
mod tests {
    use super::*;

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
        // Незнакомый формат не теряется: показывается как клавиша с кодом.
        let (k, c) = parse_zone_mapping("weird");
        assert_eq!(k, ZoneMappingKind::Key);
        assert_eq!(c, "weird");
        assert_eq!(
            build_zone_mapping(ZoneMappingKind::Button, "LT"),
            "button:LT"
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
        // «Своя» сэмплирует текущую кривую в 7 точек.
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
