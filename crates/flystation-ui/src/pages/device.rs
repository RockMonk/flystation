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
    /// Точная настройка цвета ползунком канала R/G/B (0..255).
    RgbChanged(usize, f32),
    BrightnessChanged(f32),
    SpeedChanged(f32),
    ApplySteady,
    ApplyStreamlined,
    ApplyOff,
    /// Ручной ввод числа (яркость/скорость/каналы): клик по числу
    /// открывает поле, Enter применяет.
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

/// Быстрая палитра чистых цветов: (подпись, HEX). Прежде свотчи были
/// пастельными (FF3B30 и т.п.) — на светодиодах красный выглядел
/// розовым, оранжевый жёлтым, зелёный голубым (замечание 2026-12-06).
pub const SWATCHES: [(&str, &str); 9] = [
    ("Белый", "FFFFFF"),
    ("Красный", "FF0000"),
    ("Оранжевый", "FF8000"),
    ("Жёлтый", "FFFF00"),
    ("Зелёный", "00FF00"),
    ("Голубой", "00FFFF"),
    ("Синий", "0000FF"),
    ("Фиолетовый", "FF00FF"),
    ("Выкл", "000000"),
];

/// Шкала скорости streamlined → loop_time устройства. Минимум = бывшие
/// 50 (loop_time 50): ниже visually одинаково медленно. Шкала
/// логарифмическая — быстрые значения растянуты (больше шагов у верха);
/// 100 — предельный режим без задержки (loop_time 0). Промежуточных
/// целых значений между 99 и 100 у устройства нет.
pub fn speed_to_loop_time(v: f32) -> u8 {
    let v = v.clamp(0.0, 100.0);
    if v >= 100.0 {
        return 0;
    }
    let lt = 50.0_f32.powf((100.0 - v) / 100.0);
    lt.round().clamp(1.0, 50.0) as u8
}

/// HEX-строка из каналов RGB.
pub fn rgb_to_hex(rgb: [u8; 3]) -> String {
    format!("{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2])
}

/// Состояние страницы для `view`: одним параметром вместо восьми,
/// чтобы не ловить clippy `too_many_arguments`.
pub struct DeviceViewState<'a> {
    pub led_summary: Option<&'a str>,
    pub led_error: Option<&'a str>,
    pub device_summary: Option<&'a str>,
    pub device_error: Option<&'a str>,
    pub color_text: &'a str,
    pub led_rgb: [u8; 3],
    pub brightness: f32,
    pub speed: f32,
    pub busy: bool,
    /// Разрешена ли запись LED-конфига на устройство. Для моделей с
    /// непроверенной раскладкой конфига (Apex 4 / Vader 3 Pro) — false:
    /// кнопки «Применить» неактивны, доступно только чтение.
    pub led_writable: bool,
    /// Есть ли отдельный LED-блоб (229/231). У Vader 2/2 Pro его нет
    /// (пад на чтение LED-блоба не отвечает): кнопку чтения не показываем,
    /// состояние подсветки видно в карточке основного конфига.
    pub led_blob_supported: bool,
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
        led_rgb,
        brightness,
        speed,
        busy,
        led_writable,
        led_blob_supported,
        number_edit,
    } = state;

    // Карточка подсветки.
    let mut led = column![text("Подсветка").size(16)].spacing(10);
    match led_summary {
        Some(summary) => {
            led = led.push(text(format!("Текущий конфиг: {summary}")).size(13));
        }
        None => {
            let msg = if !led_blob_supported {
                "Отдельного LED-конфига у этой модели нет: состояние подсветки — в карточке основного конфига ниже."
                    .to_string()
            } else {
                led_error
                    .map(|e| format!("LED: {e}"))
                    .unwrap_or_else(|| "LED-конфиг ещё не прочитан".to_string())
            };
            led = led.push(text(msg).size(13).style(theme::muted_style));
        }
    }
    if led_blob_supported {
        led = led.push(
            button(text("Прочитать с устройства").size(13))
                .style(theme::secondary_style)
                .padding([5, 12])
                .on_press(DeviceMessage::RefreshLed),
        );
    }

    let mut swatches = row![].spacing(6);
    for (_, hex) in SWATCHES {
        swatches = swatches.push(swatch_button(hex));
    }
    led = led.push(
        row![
            text("Цвет").size(13).style(theme::muted_style),
            swatches,
            text_input("RRGGBB", color_text)
                .style(theme::text_input_style)
                .on_input(DeviceMessage::ColorChanged)
                .width(Length::Fixed(100.0)),
        ]
        .spacing(10)
        .align_y(iced::Alignment::Center)
        .wrap(),
    );
    // Точная настройка цвета по каналам R/G/B (0..255) с ручным вводом.
    for (ch, name) in [(0usize, "R"), (1, "G"), (2, "B")] {
        let val = led_rgb[ch] as f32;
        let target = match ch {
            0 => NumberTarget::LedR,
            1 => NumberTarget::LedG,
            _ => NumberTarget::LedB,
        };
        led = led.push(
            row![
                text(format!("{name}: {val:.0}")).size(13),
                slider(0.0..=255.0, val, move |v| DeviceMessage::RgbChanged(ch, v))
                    .style(theme::slider_style)
                    .step(1.0_f32),
                nf(target, format!("{val:.0}"), number_edit),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center),
        );
    }
    led = led.push(
        row![
            text(format!("Яркость: {brightness:.0}%")).size(13),
            slider(0.0..=100.0, brightness, DeviceMessage::BrightnessChanged)
                .style(theme::slider_style)
                .step(1.0_f32),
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
            slider(0.0..=100.0, speed, DeviceMessage::SpeedChanged)
                .style(theme::slider_style)
                .step(1.0_f32),
            nf(NumberTarget::LedSpeed, format!("{speed:.0}"), number_edit),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center),
    );
    led = led.push(
        text("Скорость: 0 — медленно (бывшие 50), 100 — предельно быстро (без задержки). Шкала нелинейная: у быстрых значений больше шагов.")
            .size(12)
            .style(theme::muted_style),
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
    if !busy && led_writable {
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
    } else if !led_writable {
        led = led.push(
            text("Запись подсветки отключена для этой модели: раскладка конфига не проверена на железе. Доступно только чтение с устройства.")
                .size(12)
                .style(theme::muted_style),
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

    #[test]
    fn swatches_are_pure_primaries() {
        assert_eq!(parse_hex_color("FF0000"), Ok([255, 0, 0]));
        assert!(SWATCHES.iter().any(|(_, h)| *h == "FF0000"));
        assert!(SWATCHES.iter().any(|(_, h)| *h == "00FF00"));
        assert!(SWATCHES.iter().any(|(_, h)| *h == "0000FF"));
    }

    #[test]
    fn speed_scale_min_is_old_50_and_monotonic() {
        // Минимум = бывшие 50 (loop_time 50), максимум = loop_time 0.
        assert_eq!(speed_to_loop_time(0.0), 50);
        assert_eq!(speed_to_loop_time(100.0), 0);
        let mut prev = 51u8;
        for v in 0..=100 {
            let lt = speed_to_loop_time(v as f32);
            assert!(lt <= prev, "шкала должна быть неубывающей по скорости");
            prev = lt;
        }
        // Быстрые значения растянуты: loop_time 1 занимает много шагов.
        let ones = (0..100)
            .filter(|v| speed_to_loop_time(*v as f32) == 1)
            .count();
        assert!(ones >= 8, "у верха должно быть больше шагов, got {ones}");
    }

    #[test]
    fn rgb_hex_roundtrip() {
        assert_eq!(rgb_to_hex([255, 128, 0]), "FF8000");
        assert_eq!(parse_hex_color(&rgb_to_hex([1, 2, 3])), Ok([1, 2, 3]));
    }
}
