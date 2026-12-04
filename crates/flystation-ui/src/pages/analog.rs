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

use crate::theme;
use crate::widgets::curve_view::CurveView;
use crate::widgets::stick_view::StickView;
use flystation_ipc::LiveState;
use iced::widget::{
    button, canvas, checkbox, column, container, progress_bar, row, slider, text, text_input,
};
use iced::{Element, Length};
use input_engine::analog::{AnalogZone, Curve};
use input_engine::gyro::{GyroTarget, VirtualGyroSource};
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CurveKindChoice {
    Linear,
    Exponential,
    Custom,
}

impl CurveKindChoice {
    pub fn label(self) -> &'static str {
        match self {
            Self::Linear => "Линейная",
            Self::Exponential => "Степенная",
            Self::Custom => "Своя (3 точки)",
        }
    }

    pub fn from_curve(curve: &Curve) -> Self {
        match curve {
            Curve::Linear => Self::Linear,
            Curve::Exponential { .. } => Self::Exponential,
            Curve::Custom { .. } => Self::Custom,
        }
    }
}

#[derive(Debug, Clone)]
pub enum AnalogMessage {
    Ignore,
    SelectControl(AnalogControl),
    DeadzoneChanged(f32),
    SetCurveKind(CurveKindChoice),
    ExponentChanged(f32),
    CustomMidChanged(f32),
    InvertX(bool),
    InvertY(bool),
    ZoneNameChanged(usize, String),
    ZoneMinChanged(usize, f32),
    ZoneMaxChanged(usize, f32),
    ZoneMappingsChanged(usize, String),
    AddZone,
    DeleteZone(usize),
    ToggleZones,
    GyroTarget(GyroTarget),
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

/// Редактор одного аналогового входа: essentials по умолчанию,
/// зоны — под «Дополнительно».
pub fn control_editor<'a>(
    profile: &'a Profile,
    control: AnalogControl,
    live: Option<&'a LiveState>,
    zones_open: bool,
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
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center),
    );
    let curve = curve_of(profile, control);
    let kind = CurveKindChoice::from_curve(curve);
    let mut curve_row = row![text("Кривая").size(13).style(theme::muted_style)]
        .spacing(6)
        .align_y(iced::Alignment::Center);
    for k in [
        CurveKindChoice::Linear,
        CurveKindChoice::Exponential,
        CurveKindChoice::Custom,
    ] {
        curve_row = curve_row.push(chip(
            k.label().to_string(),
            kind == k,
            AnalogMessage::SetCurveKind(k),
        ));
    }
    col = col.push(curve_row.wrap());
    if let Curve::Exponential { exponent } = curve {
        col = col.push(
            row![
                text(format!("Показатель: {exponent:.1}")).size(13),
                slider(0.5..=3.0, *exponent, AnalogMessage::ExponentChanged).step(0.1_f32),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center),
        );
    }
    if let Curve::Custom { points } = curve {
        let mid = points.get(1).map(|p| p.1).unwrap_or(0.5);
        col = col.push(
            row![
                text(format!("Средняя точка (0.5: {mid:.2})")).size(13),
                slider(0.0..=1.0, mid, AnalogMessage::CustomMidChanged).step(0.05_f32),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center),
        );
    }
    let curve_el: Element<'a, String> = canvas::Canvas::new(CurveView {
        curve: curve.clone(),
    })
    .width(Length::Fixed(280.0))
    .height(Length::Fixed(180.0))
    .into();
    col = col.push(curve_el.map(|_| AnalogMessage::Ignore));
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
            text(if zones_open {
                "Дополнительно: зоны ▾"
            } else {
                "Дополнительно: зоны ▸"
            })
            .size(13),
        )
        .style(theme::chip_style(zones_open))
        .padding([5, 12])
        .on_press(AnalogMessage::ToggleZones),
    );
    if zones_open {
        let mut zones_col = column![
            text("Зона срабатывает по величине входа: [min, max); до 3 маппингов: key:KEY_…, button:…, mouse:BTN_…")
                .size(12)
                .style(theme::muted_style),
        ]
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
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center),
            );
            zones_col = zones_col.push(
                row![
                    text("Маппинги").size(13),
                    text_input(
                        "key:KEY_W, button:A, mouse:BTN_LEFT",
                        &zone.mappings.join(", ")
                    )
                    .on_input(move |s| AnalogMessage::ZoneMappingsChanged(idx, s)),
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center),
            );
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
pub fn gyro_advanced<'a>(profile: &'a Profile) -> Element<'a, AnalogMessage> {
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
        assert_eq!(
            CurveKindChoice::from_curve(curve_of(&p, AnalogControl::LeftTrigger)),
            CurveKindChoice::Exponential
        );
        assert_eq!(zones_of(&p, AnalogControl::LeftStick).len(), 2);
        zones_mut(&mut p, AnalogControl::RightTrigger).push(AnalogZone {
            name: "half".into(),
            min: 0.5,
            max: 1.0,
            mappings: vec![],
        });
        assert_eq!(zones_of(&p, AnalogControl::RightTrigger).len(), 1);
        assert_eq!(zones_of(&p, AnalogControl::LeftTrigger).len(), 1);
    }
}
