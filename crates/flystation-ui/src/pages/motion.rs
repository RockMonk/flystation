//! Панель «Gyro и мышь» в маппинге (UI 2.0): essentials движения —
//! gyro и mouse→stick. Stick→мышь живёт в редакторе стика
//! (панель «Аналог»), для каждого стика отдельно. Логика прежняя;
//! применение идёт через глобальную кнопку «Применить» (черновик).
//! Числа у слайдеров можно вбить вручную (клик по числу → Enter).

use crate::number_edit::{NumberEdit, NumberTarget};
use crate::theme;
use crate::widgets::number_field::number_field;
use flystation_ipc::MotionSettings;
use iced::widget::{button, checkbox, column, row, text, text_input};
use iced::Element;
use input_engine::gyro::GyroTarget;

#[derive(Debug, Clone)]
pub enum MotionMessage {
    GyroEnabled(bool),
    /// Цель gyro: мышь (gyro→mouse) или виртуальный стик. Раньше
    /// жила только в advanced-блоке профиля — в essentials её не было
    /// видно, и gyro→mouse было не найти.
    GyroTarget(GyroTarget),
    GyroInvertX(bool),
    GyroInvertY(bool),
    GyroInvertZ(bool),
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
    /// Отпускание слайдера: коммит transient-серии одним шагом undo.
    SliderReleased,
    /// Ручной ввод числа (слайдеры): клик по числу открывает поле,
    /// Enter применяет.
    NumberEditStarted(NumberTarget),
    NumberTextChanged(String),
    NumberSubmitted,
}

/// Число-кнопка ручного ввода для сообщений этой страницы.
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

/// Чип выбора цели gyro (мышь/стик) в essentials.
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

pub fn view<'a>(
    m: &'a MotionSettings,
    mouse_sensitivity_text: &'a str,
    decay_text: &'a str,
    number_edit: Option<&'a NumberEdit>,
) -> Element<'a, MotionMessage> {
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
