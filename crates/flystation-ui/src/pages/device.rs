//! Страница «Подсветка и устройство» (этап 6.5): LED-конфиг и
//! основной конфиг устройства читаются через демона (он — единственный
//! владелец HID), запись LED идёт по safety-модели фазы 5 в сессии
//! демона: бэкап → запись → read-back → откат при несовпадении.
//! UI сам устройство не открывает.

use iced::widget::{button, column, row, slider, text, text_input};
use iced::Element;

#[derive(Debug, Clone)]
pub enum DeviceMessage {
    RefreshLed,
    RefreshDevice,
    ColorChanged(String),
    BrightnessChanged(f32),
    SpeedChanged(f32),
    ApplySteady,
    ApplyStreamlined,
}

/// Разбор цвета RRGGBB или #RRGGBB из поля ввода.
pub fn parse_hex_color(s: &str) -> Result<[u8; 3], String> {
    let h = s.strip_prefix('#').unwrap_or(s);
    if h.len() != 6 {
        return Err("ожидается цвет RRGGBB или #RRGGBB".to_string());
    }
    let v = u32::from_str_radix(h, 16).map_err(|_| format!("некорректный hex-цвет: {s}"))?;
    Ok([
        ((v >> 16) & 0xFF) as u8,
        ((v >> 8) & 0xFF) as u8,
        (v & 0xFF) as u8,
    ])
}

/// Состояние страницы для `view`: одним параметром вместо восьми,
/// чтобы не ловить clippy `too_many_arguments`.
pub struct DeviceViewState<'a> {
    pub led_summary: Option<&'a str>,
    pub led_error: Option<&'a str>,
    pub device_summary: Option<&'a str>,
    pub device_error: Option<&'a str>,
    pub color_text: &'a str,
    pub brightness: f32,
    pub speed: f32,
    pub busy: bool,
}

pub fn view<'a>(state: DeviceViewState<'a>) -> Element<'a, DeviceMessage> {
    let DeviceViewState {
        led_summary,
        led_error,
        device_summary,
        device_error,
        color_text,
        brightness,
        speed,
        busy,
    } = state;
    let mut col = column![
        text("Подсветка и устройство").size(20),
        text("LED-конфиг устройства").size(16),
    ]
    .spacing(8);
    if let Some(summary) = led_summary {
        col = col.push(text(summary.to_string()));
    } else if let Some(e) = led_error {
        col = col.push(text(format!("LED: {e}")));
    } else {
        col = col.push(text("LED-конфиг ещё не прочитан."));
    }
    col = col.push(button("Обновить LED").on_press(DeviceMessage::RefreshLed));
    col = col.push(text("Steady — один цвет").size(16));
    col = col.push(
        row![
            text("Цвет RRGGBB:"),
            text_input("FF0000", color_text).on_input(DeviceMessage::ColorChanged),
        ]
        .spacing(8),
    );
    for (label, hex) in [
        ("Красный", "FF0000"),
        ("Зелёный", "00FF00"),
        ("Синий", "0000FF"),
        ("Белый", "FFFFFF"),
        ("Выкл", "000000"),
    ] {
        col = col.push(button(label).on_press(DeviceMessage::ColorChanged(hex.to_string())));
    }
    col = col.push(
        row![
            text(format!("Яркость: {:.0}", brightness)),
            slider(0.0..=100.0, brightness, DeviceMessage::BrightnessChanged).step(1.0_f32),
        ]
        .spacing(8),
    );
    let mut steady_btn = button("Применить steady (с бэкапом и read-back)");
    if !busy {
        steady_btn = steady_btn.on_press(DeviceMessage::ApplySteady);
    }
    col = col.push(steady_btn);
    col = col.push(text("Streamlined").size(16));
    col = col.push(
        row![
            text(format!("Скорость: {:.0}", speed)),
            slider(0.0..=100.0, speed, DeviceMessage::SpeedChanged).step(1.0_f32),
        ]
        .spacing(8),
    );
    let mut streamlined_btn = button("Применить streamlined (с бэкапом и read-back)");
    if !busy {
        streamlined_btn = streamlined_btn.on_press(DeviceMessage::ApplyStreamlined);
    }
    col = col.push(streamlined_btn);
    if busy {
        col = col.push(text("Операция с устройством выполняется, подождите…"));
    }
    col = col.push(text("Основной конфиг устройства (только чтение)").size(16));
    if let Some(summary) = device_summary {
        col = col.push(text(summary.to_string()));
    } else if let Some(e) = device_error {
        col = col.push(text(format!("Конфиг: {e}")));
    } else {
        col = col.push(text("Конфиг ещё не прочитан."));
    }
    col = col.push(button("Обновить конфиг").on_press(DeviceMessage::RefreshDevice));
    col = col.push(text(
        "Кривые устройства (stick-curve), backup/restore блобов и откат выполняются через CLI flystation-cli по safety-модели фазы 5: GUI не пишет основной конфиг, чтобы случайная правка не повредила макросы и калибровки устройства.",
    ));
    col.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_color_parses_with_and_without_hash() {
        assert_eq!(parse_hex_color("FF8000"), Ok([255, 128, 0]));
        assert_eq!(parse_hex_color("#00ff10"), Ok([0, 255, 16]));
        assert!(parse_hex_color("FFF").is_err());
        assert!(parse_hex_color("GGGGGG").is_err());
    }
}
