//! Страница «Gyro и мышь»: прежний экран настроек движения, вынесенный
//! из main.rs без изменения логики и диапазонов.

use flystation_ipc::MotionSettings;
use iced::widget::{button, checkbox, column, row, text, text_input};
use iced::Element;

#[derive(Debug, Clone)]
pub enum MotionMessage {
    GyroEnabled(bool),
    GyroInvertX(bool),
    GyroInvertY(bool),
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
    Save,
    ResetVader4Pro,
}

pub fn view<'a>(
    m: &'a MotionSettings,
    mouse_sensitivity_text: &'a str,
    decay_text: &'a str,
) -> Element<'a, MotionMessage> {
    column![
        text("Gyro и мышь").size(20),
        text("Gyro").size(16),
        checkbox("Gyro включён", m.gyro.enabled).on_toggle(MotionMessage::GyroEnabled),
        checkbox("Инверсия X", m.gyro.invert_x).on_toggle(MotionMessage::GyroInvertX),
        checkbox("Инверсия Y", m.gyro.invert_y).on_toggle(MotionMessage::GyroInvertY),
        row![
            text(format!("Чувствительность X: {:.1}", m.gyro.sensitivity_x)),
            iced::widget::slider(
                0.0..=20.0,
                m.gyro.sensitivity_x,
                MotionMessage::GyroSensitivityX
            )
            .step(0.1_f32),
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
        ]
        .spacing(8),
        row![
            text(format!("Мёртвая зона: {:.1} °/с", m.gyro.deadzone_dps)),
            iced::widget::slider(0.0..=20.0, m.gyro.deadzone_dps, MotionMessage::GyroDeadzone)
                .step(0.5_f32),
        ]
        .spacing(8),
        row![
            text(format!("Сглаживание: {:.2}", m.gyro.smoothing)),
            iced::widget::slider(0.0..=0.95, m.gyro.smoothing, MotionMessage::GyroSmoothing)
                .step(0.05_f32),
        ]
        .spacing(8),
        text("Stick в мышь").size(16),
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
        ]
        .spacing(8),
        text("Мышь в стик").size(16),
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
            button("Сохранить").on_press(MotionMessage::Save),
            button("Сброс к Vader 4 Pro").on_press(MotionMessage::ResetVader4Pro),
        ]
        .spacing(8),
    ]
    .spacing(8)
    .into()
}
