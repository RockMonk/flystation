//! Панель «Gyro и мышь» в маппинге (UI 2.0): essentials движения —
//! gyro, stick→mouse, mouse→stick. Логика и диапазоны прежние;
//! применение идёт через глобальную кнопку «Применить» (черновик).
//! Числа у слайдеров можно вбить вручную (клик по числу → Enter).

use crate::number_edit::{NumberEdit, NumberTarget};
use crate::theme;
use crate::widgets::number_field::number_field;
use flystation_ipc::MotionSettings;
use iced::widget::{button, checkbox, column, row, text, text_input};
use iced::Element;

#[derive(Debug, Clone)]
pub enum MotionMessage {
    GyroEnabled(bool),
    GyroInvertX(bool),
    GyroInvertY(bool),
    GyroInvertZ(bool),
    GyroSensitivityX(f32),
    GyroSensitivityY(f32),
    GyroDeadzone(f32),
    GyroSmoothing(f32),
    StickMouseEnabled(bool),
    StickMouseInvertX(bool),
    StickMouseInvertY(bool),
    StickMouseSensitivityX(f32),
    StickMouseSensitivityY(f32),
    StickMouseDeadzone(f32),
    MouseStickEnabled(bool),
    MouseStickInvertX(bool),
    MouseStickInvertY(bool),
    MouseStickSensitivity(String),
    MouseStickDecay(String),
    ResetVader4Pro,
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

pub fn view<'a>(
    m: &'a MotionSettings,
    mouse_sensitivity_text: &'a str,
    decay_text: &'a str,
    number_edit: Option<&'a NumberEdit>,
) -> Element<'a, MotionMessage> {
    column![
        text("Gyro").size(14),
        checkbox("Gyro включён", m.gyro.enabled).on_toggle(MotionMessage::GyroEnabled),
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
            .step(0.1_f32),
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
            .step(0.1_f32),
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
                .step(0.5_f32),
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
                .step(0.05_f32),
            nf(
                NumberTarget::GyroSmoothing,
                format!("{:.2}", m.gyro.smoothing),
                number_edit,
            ),
        ]
        .spacing(8),
        text("Stick в мышь").size(14),
        checkbox("Stick в мышь включён", m.stick_to_mouse.enabled)
            .on_toggle(MotionMessage::StickMouseEnabled),
        checkbox("Инверсия X", m.stick_to_mouse.invert_x)
            .on_toggle(MotionMessage::StickMouseInvertX),
        checkbox("Инверсия Y", m.stick_to_mouse.invert_y)
            .on_toggle(MotionMessage::StickMouseInvertY),
        row![
            text(format!(
                "Чувствительность X: {:.0}",
                m.stick_to_mouse.sensitivity_x
            )),
            iced::widget::slider(
                0.0..=5000.0,
                m.stick_to_mouse.sensitivity_x,
                MotionMessage::StickMouseSensitivityX
            )
            .step(50.0_f32),
            nf(
                NumberTarget::StickMouseSensX,
                format!("{:.0}", m.stick_to_mouse.sensitivity_x),
                number_edit,
            ),
        ]
        .spacing(8),
        row![
            text(format!(
                "Чувствительность Y: {:.0}",
                m.stick_to_mouse.sensitivity_y
            )),
            iced::widget::slider(
                0.0..=5000.0,
                m.stick_to_mouse.sensitivity_y,
                MotionMessage::StickMouseSensitivityY
            )
            .step(50.0_f32),
            nf(
                NumberTarget::StickMouseSensY,
                format!("{:.0}", m.stick_to_mouse.sensitivity_y),
                number_edit,
            ),
        ]
        .spacing(8),
        row![
            text(format!("Мёртвая зона: {:.2}", m.stick_to_mouse.deadzone)),
            iced::widget::slider(
                0.0..=0.9,
                m.stick_to_mouse.deadzone,
                MotionMessage::StickMouseDeadzone
            )
            .step(0.05_f32),
            nf(
                NumberTarget::StickMouseDeadzone,
                format!("{:.2}", m.stick_to_mouse.deadzone),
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
                .on_input(MotionMessage::MouseStickSensitivity),
        ]
        .spacing(8),
        row![
            text("Возврат к центру, мс:"),
            text_input("300", decay_text).on_input(MotionMessage::MouseStickDecay),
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
