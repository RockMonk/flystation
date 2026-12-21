//! "Gyro and mouse" panel in mapping (UI 2.0): motion essentials —
//! gyro and mouse→stick. Stick→mouse lives in the stick editor
//! (the "Analog" panel), per stick. The logic is unchanged;
//! applying goes through the global "Apply" button (draft).
//! Numbers next to sliders can be typed manually (click the number → Enter).

use crate::number_edit::{NumberEdit, NumberTarget};
use crate::theme;
use crate::widgets::number_field::number_field;
use flystation_ipc::MotionSettings;
use iced::widget::{button, checkbox, column, row, text, text_input};
use iced::Element;
use input_engine::gyro::{GyroStickMerge, GyroTarget};
use input_engine::stick_mouse::StickSide;

#[derive(Debug, Clone)]
pub enum MotionMessage {
    GyroEnabled(bool),
    /// Gyro target: mouse (gyro→mouse) or virtual stick. It used to
    /// live only in the profile's advanced block — it was not visible
    /// in essentials, so gyro→mouse was hard to find.
    GyroTarget(GyroTarget),
    GyroInvertX(bool),
    GyroInvertY(bool),
    GyroInvertZ(bool),
    /// Gyro→stick target stick (left/right); flick stick follows it.
    GyroStickSide(StickSide),
    /// Gyro→stick merge mode: replace the stick or add on top of it.
    GyroStickMerge(GyroStickMerge),
    /// dt-based jitter↔smooth filter of the gyro→stick deflection.
    GyroStickFilter(f32),
    /// Deflection-space deadzone of gyro→stick (micro-motion trim).
    GyroStickDeadzone(f32),
    /// Response-curve exponent of gyro→stick (<1 boosts small moves).
    GyroStickCurve(f32),
    /// Small-movement precision: full-chain fine-motion boost (0..1, 2026-12-21).
    GyroStickPrecision(f32),
    /// Game-channel compensation: the game's stick deadzone (additive offset).
    GyroGameDeadzone(f32),
    /// Game-channel compensation: the game's stick response-curve exponent.
    GyroGameCurve(f32),
    /// Compensation preset: set game deadzone + curve together (deadzone, curve).
    GyroGamePreset(f32, f32),
    GyroSensitivityX(f32),
    GyroSensitivityY(f32),
    GyroDeadzone(f32),
    GyroSmoothing(f32),
    MouseStickEnabled(bool),
    MouseStickInvertX(bool),
    MouseStickInvertY(bool),
    MouseStickSensitivity(String),
    MouseStickDecay(String),
    ResetVader4Pro,
    /// Slider release: commit the transient series as one undo step.
    SliderReleased,
    /// Manual number entry (sliders): clicking the number opens a field,
    /// Enter applies.
    NumberEditStarted(NumberTarget),
    NumberTextChanged(String),
    NumberSubmitted,
}

/// Manual-entry number button for this page's messages.
fn nf<'a>(
    target: NumberTarget,
    display: String,
    edit: Option<&'a NumberEdit>,
) -> Element<'a, MotionMessage> {
    number_field(
        target.clone(),
        display,
        edit,
        MotionMessage::NumberEditStarted(target),
        MotionMessage::NumberTextChanged,
        MotionMessage::NumberSubmitted,
    )
}

/// Gyro target selection chip (mouse/stick) in essentials.
fn target_chip<'a>(
    label: &'static str,
    active: bool,
    target: GyroTarget,
) -> Element<'a, MotionMessage> {
    button(text(label).size(13))
        .style(theme::chip_style(active))
        .padding([5, 12])
        .on_press(MotionMessage::GyroTarget(target))
        .into()
}

/// Generic chip for the gyro→stick side/merge selectors.
fn stick_chip<'a>(
    label: &'static str,
    active: bool,
    msg: MotionMessage,
) -> Element<'a, MotionMessage> {
    button(text(label).size(13))
        .style(theme::chip_style(active))
        .padding([5, 12])
        .on_press(msg)
        .into()
}

pub fn view<'a>(
    m: &'a MotionSettings,
    mouse_sensitivity_text: &'a str,
    decay_text: &'a str,
    number_edit: Option<&'a NumberEdit>,
) -> Element<'a, MotionMessage> {
    // Gyro→stick fine-tuning block (user request 2026-12-20): shown only
    // when the gyro target is the stick. Side + merge mode + dt-based
    // jitter↔smooth filter + deflection deadzone + response curve.
    let stick_block: Element<'a, MotionMessage> = if m.gyro.target == GyroTarget::Stick {
        let preset_active = |dz: f32, p: f32| {
            (m.gyro.game_deadzone - dz).abs() < 0.005 && (m.gyro.game_curve - p).abs() < 0.05
        };
        column![
            row![
                text("Стик gyro").size(13).style(theme::muted_style),
                stick_chip(
                    "левый",
                    m.gyro.stick_side == StickSide::Left,
                    MotionMessage::GyroStickSide(StickSide::Left),
                ),
                stick_chip(
                    "правый",
                    m.gyro.stick_side == StickSide::Right,
                    MotionMessage::GyroStickSide(StickSide::Right),
                ),
                text("Слияние").size(13).style(theme::muted_style),
                stick_chip(
                    "заменить",
                    m.gyro.stick_merge == GyroStickMerge::Replace,
                    MotionMessage::GyroStickMerge(GyroStickMerge::Replace),
                ),
                stick_chip(
                    "добавить",
                    m.gyro.stick_merge == GyroStickMerge::Add,
                    MotionMessage::GyroStickMerge(GyroStickMerge::Add),
                ),
            ]
            .spacing(8),
            row![
                text(format!(
                    "Фильтр стика (jitter↔smooth): {:.2}",
                    m.gyro.stick_filter
                )),
                iced::widget::slider(
                    -1.0..=1.0,
                    m.gyro.stick_filter,
                    MotionMessage::GyroStickFilter
                )
                .style(theme::slider_style)
                .step(0.05_f32)
                .on_release(MotionMessage::SliderReleased),
                nf(
                    NumberTarget::GyroStickFilter,
                    format!("{:.2}", m.gyro.stick_filter),
                    number_edit,
                ),
            ]
            .spacing(8),
            row![
                text(format!("Зона отклонения стика: {:.2}", m.gyro.stick_deadzone)),
                iced::widget::slider(
                    0.0..=0.3,
                    m.gyro.stick_deadzone,
                    MotionMessage::GyroStickDeadzone
                )
                .style(theme::slider_style)
                .step(0.01_f32)
                .on_release(MotionMessage::SliderReleased),
                nf(
                    NumberTarget::GyroStickDeadzone,
                    format!("{:.2}", m.gyro.stick_deadzone),
                    number_edit,
                ),
            ]
            .spacing(8),
            row![
                text(format!("Кривая отклика стика: {:.1}", m.gyro.stick_curve)),
                iced::widget::slider(
                    0.3..=3.0,
                    m.gyro.stick_curve,
                    MotionMessage::GyroStickCurve
                )
                .style(theme::slider_style)
                .step(0.1_f32)
                .on_release(MotionMessage::SliderReleased),
                nf(
                    NumberTarget::GyroStickCurve,
                    format!("{:.1}", m.gyro.stick_curve),
                    number_edit,
                ),
            ]
            .spacing(8),
            row![
                text(format!(
                    "Точность мелких движений: {:.2}",
                    m.gyro.stick_precision
                )),
                iced::widget::slider(
                    0.0..=1.0,
                    m.gyro.stick_precision,
                    MotionMessage::GyroStickPrecision
                )
                .style(theme::slider_style)
                .step(0.05_f32)
                .on_release(MotionMessage::SliderReleased),
                nf(
                    NumberTarget::GyroStickPrecision,
                    format!("{:.2}", m.gyro.stick_precision),
                    number_edit,
                ),
            ]
            .spacing(8),
            row![
                text(format!("Мёртвая зона игры: {:.2}", m.gyro.game_deadzone)),
                iced::widget::slider(
                    0.0..=0.5,
                    m.gyro.game_deadzone,
                    MotionMessage::GyroGameDeadzone
                )
                .style(theme::slider_style)
                .step(0.01_f32)
                .on_release(MotionMessage::SliderReleased),
                nf(
                    NumberTarget::GyroGameDeadzone,
                    format!("{:.2}", m.gyro.game_deadzone),
                    number_edit,
                ),
            ]
            .spacing(8),
            row![
                text(format!("Кривая игры: {:.1}", m.gyro.game_curve)),
                iced::widget::slider(
                    1.0..=3.0,
                    m.gyro.game_curve,
                    MotionMessage::GyroGameCurve
                )
                .style(theme::slider_style)
                .step(0.1_f32)
                .on_release(MotionMessage::SliderReleased),
                nf(
                    NumberTarget::GyroGameCurve,
                    format!("{:.1}", m.gyro.game_curve),
                    number_edit,
                ),
            ]
            .spacing(8),
            row![
                text("Компенсация игры").size(13).style(theme::muted_style),
                stick_chip(
                    "выкл",
                    preset_active(0.0, 1.0),
                    MotionMessage::GyroGamePreset(0.0, 1.0),
                ),
                stick_chip(
                    "консольная",
                    preset_active(0.15, 2.0),
                    MotionMessage::GyroGamePreset(0.15, 2.0),
                ),
                stick_chip(
                    "линейная",
                    preset_active(0.05, 1.0),
                    MotionMessage::GyroGamePreset(0.05, 1.0),
                ),
            ]
            .spacing(8),
            text("«Точность мелких движений» (0–1) действует по всей цепочке и заметна во всём диапазоне: входная мёртвая зона гироскопа снижается до 90% и смягчается в плавный вход, мелкие отклонения стика дополнительно усиливаются до 4× (крупные движения не затрагиваются), зона отклонения стика тоже снижается. Сенсор квантует ~2.2 °/с, а зона по умолчанию 3 °/с съедает самый мелкий шаг — на 1.0 он проходит почти полностью. Цена высоких значений — больший шум покоя (усредняется сглаживанием/фильтром). Для самого тонкого прицела снижайте «Мёртвую зону gyro» вместе с этим.")
                .size(12)
                .style(theme::muted_style),
            text("Компенсация гасит мёртвую зону и кривую стика В ИГРЕ, чтобы мелкое движение гироскопа не терялось. «консольная» ≈ зона 0.15 / кривая 2, «линейная» ≈ зона 0.05 / кривая 1. Зону отклонения стика выше держите 0, иначе они конфликтуют. Сглаживание 0 — raw/минимальная задержка.")
                .size(12)
                .style(theme::muted_style),
            text("«Добавить» — гироскоп поверх физического стика; flick stick идёт в тот же стик. Полное отклонение ( °/с) — в расширенных настройках аналогов.")
                .size(12)
                .style(theme::muted_style),
        ]
        .spacing(8)
        .into()
    } else {
        column![].spacing(8).into()
    };
    column![
        text("Gyro").size(14),
        checkbox("Gyro включён", m.gyro.enabled).on_toggle(MotionMessage::GyroEnabled),
        row![
            text("Цель gyro").size(13).style(theme::muted_style),
            target_chip(
                "мышь",
                m.gyro.target == GyroTarget::Mouse,
                GyroTarget::Mouse
            ),
            target_chip(
                "стик",
                m.gyro.target == GyroTarget::Stick,
                GyroTarget::Stick
            ),
        ]
        .spacing(8),
        checkbox("Инверсия X", m.gyro.invert_x).on_toggle(MotionMessage::GyroInvertX),
        checkbox("Инверсия Y", m.gyro.invert_y).on_toggle(MotionMessage::GyroInvertY),
        checkbox("Инверсия Z", m.gyro.invert_z).on_toggle(MotionMessage::GyroInvertZ),
        row![
            text(format!("Чувствительность X: {:.1}", m.gyro.sensitivity_x)),
            iced::widget::slider(
                0.0..=20.0,
                m.gyro.sensitivity_x,
                MotionMessage::GyroSensitivityX
            )
            .style(theme::slider_style)
            .step(0.1_f32)
            .on_release(MotionMessage::SliderReleased),
            nf(
                NumberTarget::GyroSensX,
                format!("{:.1}", m.gyro.sensitivity_x),
                number_edit,
            ),
        ]
        .spacing(8),
        row![
            text(format!("Чувствительность Y: {:.1}", m.gyro.sensitivity_y)),
            iced::widget::slider(
                0.0..=20.0,
                m.gyro.sensitivity_y,
                MotionMessage::GyroSensitivityY
            )
            .style(theme::slider_style)
            .step(0.1_f32)
            .on_release(MotionMessage::SliderReleased),
            nf(
                NumberTarget::GyroSensY,
                format!("{:.1}", m.gyro.sensitivity_y),
                number_edit,
            ),
        ]
        .spacing(8),
        row![
            text(format!("Мёртвая зона: {:.1} °/с", m.gyro.deadzone_dps)),
            iced::widget::slider(0.0..=20.0, m.gyro.deadzone_dps, MotionMessage::GyroDeadzone)
                .style(theme::slider_style)
                .step(0.5_f32)
                .on_release(MotionMessage::SliderReleased),
            nf(
                NumberTarget::GyroDeadzone,
                format!("{:.1}", m.gyro.deadzone_dps),
                number_edit,
            ),
        ]
        .spacing(8),
        row![
            text(format!("Сглаживание: {:.2}", m.gyro.smoothing)),
            iced::widget::slider(0.0..=0.95, m.gyro.smoothing, MotionMessage::GyroSmoothing)
                .style(theme::slider_style)
                .step(0.05_f32)
                .on_release(MotionMessage::SliderReleased),
            nf(
                NumberTarget::GyroSmoothing,
                format!("{:.2}", m.gyro.smoothing),
                number_edit,
            ),
        ]
        .spacing(8),
        stick_block,
        text("Мышь в стик").size(14),
        checkbox("Мышь в стик включён", m.mouse_to_stick.enabled)
            .on_toggle(MotionMessage::MouseStickEnabled),
        checkbox("Инверсия X", m.mouse_to_stick.invert_x)
            .on_toggle(MotionMessage::MouseStickInvertX),
        checkbox("Инверсия Y", m.mouse_to_stick.invert_y)
            .on_toggle(MotionMessage::MouseStickInvertY),
        row![
            text("Чувствительность:"),
            text_input("0.005", mouse_sensitivity_text)
                .style(theme::text_input_style)
                .on_input(MotionMessage::MouseStickSensitivity),
        ]
        .spacing(8),
        row![
            text("Возврат к центру, мс:"),
            text_input("300", decay_text)
                .style(theme::text_input_style)
                .on_input(MotionMessage::MouseStickDecay),
        ]
        .spacing(8),
        row![
            button(text("Сброс к Vader 4 Pro").size(13))
                .style(theme::secondary_style)
                .padding([5, 12])
                .on_press(MotionMessage::ResetVader4Pro),
            text("Применение — кнопкой «Применить» в шапке")
                .size(12)
                .style(theme::muted_style),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center)
        .wrap(),
    ]
    .spacing(8)
    .into()
}
