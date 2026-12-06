//! Раздел «Устройство» (UI 2.0, этап 6c.4): подсветка первым
//! классом — палитра, HEX, яркость, скорость, режимы; запись идёт
//! по safety-модели фазы 5 в сессии демона (бэкап → запись →
//! read-back → откат при несовпадении). UI сам устройство не
//! открывает. Основной конфиг — только чтение.

use crate::number_edit::{NumberEdit, NumberTarget};
use crate::theme;
use crate::widgets::number_field::number_field;
use iced::widget::{button, column, container, row, slider, text, text_input};
use iced::{Background, Border, Color, Element, Length};

#[derive(Debug, Clone)]
pub enum DeviceMessage {
    RefreshLed,
    RefreshDevice,
    ColorChanged(String),
    BrightnessChanged(f32),
    SpeedChanged(f32),
    ApplySteady,
    ApplyStreamlined,
    ApplyOff,
    /// Ручной ввод числа (яркость/скорость): клик по числу открывает
    /// поле, Enter применяет.
    NumberEditStarted(NumberTarget),
    NumberTextChanged(String),
    NumberSubmitted,
}

/// Число-кнопка ручного ввода для сообщений этой страницы.
fn nf<'a>(
    target: NumberTarget,
    display: String,
    edit: Option<&'a NumberEdit>,
) -> Element<'a, DeviceMessage> {
    number_field(
        target.clone(),
        display,
        edit,
        DeviceMessage::NumberEditStarted(target),
        DeviceMessage::NumberTextChanged,
        DeviceMessage::NumberSubmitted,
    )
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

/// Быстрая палитра: (подпись, HEX).
pub const SWATCHES: [(&str, &str); 9] = [
    ("Белый", "FFFFFF"),
    ("Красный", "FF3B30"),
    ("Оранжевый", "FF9500"),
    ("Жёлтый", "FFD60A"),
    ("Зелёный", "34C759"),
    ("Голубой", "32ADE6"),
    ("Синий", "0A84FF"),
    ("Фиолетовый", "BF5AF2"),
    ("Выкл", "000000"),
];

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
    pub number_edit: Option<&'a NumberEdit>,
}

fn swatch_button<'a>(hex: &'static str) -> Element<'a, DeviceMessage> {
    let rgb = parse_hex_color(hex).unwrap_or([0, 0, 0]);
    let color = Color::from_rgb(
        rgb[0] as f32 / 255.0,
        rgb[1] as f32 / 255.0,
        rgb[2] as f32 / 255.0,
    );
    button(text(""))
        .width(Length::Fixed(28.0))
        .height(Length::Fixed(28.0))
        .style(move |_theme, status| {
            let border = if status == iced::widget::button::Status::Hovered {
                Color::WHITE
            } else {
                Color::from_rgba(0.5, 0.5, 0.5, 0.6)
            };
            iced::widget::button::Style {
                background: Some(Background::Color(color)),
                border: Border {
                    color: border,
                    width: 1.5,
                    radius: 14.0.into(),
                },
                ..iced::widget::button::Style::default()
            }
        })
        .on_press(DeviceMessage::ColorChanged(hex.to_string()))
        .into()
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
        number_edit,
    } = state;

    // Карточка подсветки.
    let mut led = column![text("Подсветка").size(16)].spacing(10);
    match led_summary {
        Some(summary) => {
            led = led.push(text(format!("Текущий конфиг: {summary}")).size(13));
        }
        None => {
            let msg = led_error
                .map(|e| format!("LED: {e}"))
                .unwrap_or_else(|| "LED-конфиг ещё не прочитан".to_string());
            led = led.push(text(msg).size(13).style(theme::muted_style));
        }
    }
    led = led.push(
        button(text("Прочитать с устройства").size(13))
            .style(theme::secondary_style)
            .padding([5, 12])
            .on_press(DeviceMessage::RefreshLed),
    );

    let mut swatches = row![].spacing(6);
    for (_, hex) in SWATCHES {
        swatches = swatches.push(swatch_button(hex));
    }
    led = led.push(
        row![
            text("Цвет").size(13).style(theme::muted_style),
            swatches,
            text_input("RRGGBB", color_text)
                .on_input(DeviceMessage::ColorChanged)
                .width(Length::Fixed(100.0)),
        ]
        .spacing(10)
        .align_y(iced::Alignment::Center)
        .wrap(),
    );
    led = led.push(
        row![
            text(format!("Яркость: {brightness:.0}%")).size(13),
            slider(0.0..=100.0, brightness, DeviceMessage::BrightnessChanged).step(1.0_f32),
            nf(
                NumberTarget::LedBrightness,
                format!("{brightness:.0}"),
                number_edit,
            ),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center),
    );
    led = led.push(
        row![
            text(format!("Скорость (streamlined): {speed:.0}")).size(13),
            slider(0.0..=100.0, speed, DeviceMessage::SpeedChanged).step(1.0_f32),
            nf(NumberTarget::LedSpeed, format!("{speed:.0}"), number_edit),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center),
    );

    let mut steady = button(text("Применить: статичный цвет").size(13))
        .style(theme::primary_style)
        .padding([6, 14]);
    let mut streamlined = button(text("Применить: streamlined").size(13))
        .style(theme::secondary_style)
        .padding([6, 14]);
    let mut off = button(text("Выключить").size(13))
        .style(theme::secondary_style)
        .padding([6, 14]);
    if !busy {
        steady = steady.on_press(DeviceMessage::ApplySteady);
        streamlined = streamlined.on_press(DeviceMessage::ApplyStreamlined);
        off = off.on_press(DeviceMessage::ApplyOff);
    }
    led = led.push(row![steady, streamlined, off].spacing(8).wrap());
    if busy {
        led = led.push(
            text("Запись на устройство: бэкап → запись → read-back… ввод не прерывается")
                .size(13)
                .style(theme::accent_style),
        );
    } else {
        led = led.push(
            text("Запись безопасна: сервис снимает бэкап, проверяет read-back и откатывает при несовпадении.")
                .size(12)
                .style(theme::muted_style),
        );
    }

    // Карточка основного конфига (только чтение).
    let mut cfg = column![text("Конфиг устройства").size(16)].spacing(10);
    match device_summary {
        Some(summary) => cfg = cfg.push(text(summary.to_string()).size(13)),
        None => {
            let msg = device_error
                .map(|e| format!("Конфиг: {e}"))
                .unwrap_or_else(|| "Конфиг ещё не прочитан".to_string());
            cfg = cfg.push(text(msg).size(13).style(theme::muted_style));
        }
    }
    cfg = cfg.push(
        button(text("Прочитать конфиг").size(13))
            .style(theme::secondary_style)
            .padding([5, 12])
            .on_press(DeviceMessage::RefreshDevice),
    );
    cfg = cfg.push(
        text("Кривые устройства (stick-curve), backup/restore блобов и откат — через CLI flystation-cli по safety-модели: GUI не пишет основной конфиг, чтобы случайная правка не повредила макросы и калибровки.")
            .size(12)
            .style(theme::muted_style),
    );

    column![
        container(led)
            .style(theme::card_style)
            .padding(16)
            .width(Length::Fill),
        container(cfg)
            .style(theme::card_style)
            .padding(16)
            .width(Length::Fill),
    ]
    .spacing(12)
    .into()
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

    #[test]
    fn all_swatches_are_valid_hex() {
        for (_, hex) in SWATCHES {
            assert!(parse_hex_color(hex).is_ok(), "swatch {hex}");
        }
    }
}
