//! "Gyro and mouse" panel in mapping (UI 2.0): motion essentials —
//! gyro and mouse→stick. Stick→mouse lives in the stick editor
//! (the "Analog" panel), per stick. The logic is unchanged;
//! applying goes through the global "Apply" button (draft).
//! Numbers next to sliders can be typed manually (click the number → Enter).

use crate::number_edit::{NumberEdit, NumberTarget};
use crate::theme;
use crate::widgets::help_tip::help_tip;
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
                text(crate::i18n::tr("Стик gyro", "Gyro stick")).size(13).style(theme::muted_style),
                stick_chip(
                    crate::i18n::tr("левый", "left"),
                    m.gyro.stick_side == StickSide::Left,
                    MotionMessage::GyroStickSide(StickSide::Left),
                ),
                stick_chip(
                    crate::i18n::tr("правый", "right"),
                    m.gyro.stick_side == StickSide::Right,
                    MotionMessage::GyroStickSide(StickSide::Right),
                ),
                text(crate::i18n::tr("Слияние", "Merge")).size(13).style(theme::muted_style),
                stick_chip(
                    crate::i18n::tr("заменить", "replace"),
                    m.gyro.stick_merge == GyroStickMerge::Replace,
                    MotionMessage::GyroStickMerge(GyroStickMerge::Replace),
                ),
                stick_chip(
                    crate::i18n::tr("добавить", "add"),
                    m.gyro.stick_merge == GyroStickMerge::Add,
                    MotionMessage::GyroStickMerge(GyroStickMerge::Add),
                ),
            ]
            .spacing(8),
            row![
                text(crate::tr_format!(
                    "Фильтр стика (jitter↔smooth): {:.2}", "Stick filter (jitter↔smooth): {:.2}",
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
                text(crate::tr_format!("Зона отклонения стика: {:.2}", "Stick deflection deadzone: {:.2}", m.gyro.stick_deadzone)),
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
                text(crate::tr_format!("Кривая отклика стика: {:.1}", "Stick response curve: {:.1}", m.gyro.stick_curve)),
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
                text(crate::tr_format!(
                    "Точность мелких движений: {:.2}", "Fine movement precision: {:.2}",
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
                text(crate::tr_format!("Мёртвая зона игры: {:.2}", "Game deadzone: {:.2}", m.gyro.game_deadzone)),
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
                text(crate::tr_format!("Кривая игры: {:.1}", "Game curve: {:.1}", m.gyro.game_curve)),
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
                text(crate::i18n::tr("Компенсация игры", "Game compensation")).size(13).style(theme::muted_style),
                stick_chip(
                    crate::i18n::tr("выкл", "off"),
                    preset_active(0.0, 1.0),
                    MotionMessage::GyroGamePreset(0.0, 1.0),
                ),
                stick_chip(
                    crate::i18n::tr("консольная", "console"),
                    preset_active(0.15, 2.0),
                    MotionMessage::GyroGamePreset(0.15, 2.0),
                ),
                stick_chip(
                    crate::i18n::tr("линейная", "linear"),
                    preset_active(0.05, 1.0),
                    MotionMessage::GyroGamePreset(0.05, 1.0),
                ),
                help_tip(crate::i18n::tr("«Точность мелких движений» (0–1) действует по всей цепочке и заметна во всём диапазоне: входная мёртвая зона гироскопа снижается до 90% и смягчается в плавный вход, мелкие отклонения стика дополнительно усиливаются до 4× (крупные движения не затрагиваются), зона отклонения стика тоже снижается. Сенсор квантует ~2.2 °/с, а зона по умолчанию 3 °/с съедает самый мелкий шаг — на 1.0 он проходит почти полностью. Цена высоких значений — больший шум покоя (усредняется сглаживанием/фильтром). Для самого тонкого прицела снижайте «Мёртвую зону gyro» вместе с этим. Компенсация гасит мёртвую зону и кривую стика В ИГРЕ, чтобы мелкое движение гироскопа не терялось. «консольная» ≈ зона 0.15 / кривая 2, «линейная» ≈ зона 0.05 / кривая 1. Зону отклонения стика выше держите 0, иначе они конфликтуют. Сглаживание 0 — raw/минимальная задержка. «Добавить» — гироскоп поверх физического стика; flick stick идёт в тот же стик. Полное отклонение ( °/с) — в расширенных настройках аналогов.", "“Fine movement precision” (0–1) affects the whole chain across the full range: the gyro input deadzone is reduced by up to 90% and softened into a gradual onset, small stick deflections get up to 4× extra gain (large movements are unaffected), and the stick deflection deadzone is reduced too. The sensor quantizes at ~2.2 °/s, while the default 3 °/s deadzone swallows the smallest step — at 1.0 it passes almost completely. Higher values cost more resting noise (averaged by smoothing/filtering). For the finest aiming, lower “Gyro deadzone” along with this. Compensation cancels the stick deadzone and curve IN THE GAME so small gyro movement is not lost. “console” ≈ deadzone 0.15 / curve 2, “linear” ≈ deadzone 0.05 / curve 1. Keep the stick deflection deadzone above at 0, otherwise they conflict. Smoothing 0 means raw/minimal latency. “add” puts gyro on top of the physical stick; flick stick goes to the same stick. Full deflection (°/s) is in the advanced analog settings.")),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center),
        ]
        .spacing(8)
        .into()
    } else {
        column![].spacing(8).into()
    };
    column![
        text("Gyro").size(14),
        checkbox(
            crate::i18n::tr("Gyro включён", "Gyro enabled"),
            m.gyro.enabled
        )
        .on_toggle(MotionMessage::GyroEnabled),
        row![
            text(crate::i18n::tr("Цель gyro", "Gyro target"))
                .size(13)
                .style(theme::muted_style),
            target_chip(
                crate::i18n::tr("мышь", "mouse"),
                m.gyro.target == GyroTarget::Mouse,
                GyroTarget::Mouse
            ),
            target_chip(
                crate::i18n::tr("стик", "stick"),
                m.gyro.target == GyroTarget::Stick,
                GyroTarget::Stick
            ),
        ]
        .spacing(8),
        checkbox(crate::i18n::tr("Инверсия X", "Invert X"), m.gyro.invert_x)
            .on_toggle(MotionMessage::GyroInvertX),
        checkbox(crate::i18n::tr("Инверсия Y", "Invert Y"), m.gyro.invert_y)
            .on_toggle(MotionMessage::GyroInvertY),
        checkbox(crate::i18n::tr("Инверсия Z", "Invert Z"), m.gyro.invert_z)
            .on_toggle(MotionMessage::GyroInvertZ),
        row![
            text(crate::tr_format!(
                "Чувствительность X: {:.1}",
                "Sensitivity X: {:.1}",
                m.gyro.sensitivity_x
            )),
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
            text(crate::tr_format!(
                "Чувствительность Y: {:.1}",
                "Sensitivity Y: {:.1}",
                m.gyro.sensitivity_y
            )),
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
            text(crate::tr_format!(
                "Мёртвая зона: {:.1} °/с",
                "Deadzone: {:.1} °/s",
                m.gyro.deadzone_dps
            )),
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
            text(crate::tr_format!(
                "Сглаживание: {:.2}",
                "Smoothing: {:.2}",
                m.gyro.smoothing
            )),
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
        text(crate::i18n::tr("Мышь в стик", "Mouse to stick")).size(14),
        checkbox(
            crate::i18n::tr("Мышь в стик включён", "Mouse to stick enabled"),
            m.mouse_to_stick.enabled
        )
        .on_toggle(MotionMessage::MouseStickEnabled),
        checkbox(
            crate::i18n::tr("Инверсия X", "Invert X"),
            m.mouse_to_stick.invert_x
        )
        .on_toggle(MotionMessage::MouseStickInvertX),
        checkbox(
            crate::i18n::tr("Инверсия Y", "Invert Y"),
            m.mouse_to_stick.invert_y
        )
        .on_toggle(MotionMessage::MouseStickInvertY),
        row![
            text(crate::i18n::tr("Чувствительность:", "Sensitivity:")),
            text_input("0.005", mouse_sensitivity_text)
                .style(theme::text_input_style)
                .on_input(MotionMessage::MouseStickSensitivity),
        ]
        .spacing(8),
        row![
            text(crate::i18n::tr(
                "Возврат к центру, мс:",
                "Return to center, ms:"
            )),
            text_input("300", decay_text)
                .style(theme::text_input_style)
                .on_input(MotionMessage::MouseStickDecay),
        ]
        .spacing(8),
    ]
    .spacing(8)
    .into()
}
