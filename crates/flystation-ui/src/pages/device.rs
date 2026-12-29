//! "Device" section (UI 2.0, stage 6c.4): lighting as a first-class
//! citizen — palette, HEX, brightness, speed, modes; writes follow
//! the phase 5 safety model in the daemon session (backup → write →
//! read-back → rollback on mismatch). The UI does not open the device
//! itself. The main config is read-only.

use crate::number_edit::{NumberEdit, NumberTarget};
use crate::theme;
use crate::widgets::help_tip::help_tip;
use crate::widgets::number_field::number_field;
use iced::widget::{button, column, container, row, slider, text, text_input};
use iced::{Background, Border, Color, Element, Length};

#[derive(Debug, Clone)]
pub enum DeviceMessage {
    RefreshLed,
    RefreshDevice,
    ColorChanged(String),
    /// Fine color tuning via an R/G/B channel slider (0..255).
    RgbChanged(usize, f32),
    BrightnessChanged(f32),
    SpeedChanged(f32),
    ApplySteady,
    ApplyStreamlined,
    ApplyOff,
    /// Manual number entry (brightness/speed/channels): clicking the number
    /// opens a field, Enter applies.
    NumberEditStarted(NumberTarget),
    NumberTextChanged(String),
    NumberSubmitted,
}

/// Manual-entry number button for this page's messages.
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

/// Parses an RRGGBB or #RRGGBB color from the input field.
pub fn parse_hex_color(s: &str) -> Result<[u8; 3], String> {
    let h = s.strip_prefix('#').unwrap_or(s);
    if h.len() != 6 {
        return Err(crate::i18n::tr(
            "ожидается цвет RRGGBB или #RRGGBB",
            "expected an RRGGBB or #RRGGBB color",
        )
        .to_string());
    }
    let v = u32::from_str_radix(h, 16)
        .map_err(|_| crate::tr_format!("некорректный hex-цвет: {s}", "invalid hex color: {s}"))?;
    Ok([
        ((v >> 16) & 0xFF) as u8,
        ((v >> 8) & 0xFF) as u8,
        (v & 0xFF) as u8,
    ])
}

/// Quick palette of pure colors: (label, HEX). The swatches used to be
/// pastel (FF3B30 etc.) — on the LEDs red looked pink, orange looked
/// yellow, green looked cyan (feedback 2026-12-06).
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

/// Streamlined speed scale → device loop_time. Minimum = the old
/// 50 (loop_time 50): below that it is visually equally slow. The scale
/// is logarithmic — fast values are stretched (more steps near the top);
/// 100 is the no-delay limit mode (loop_time 0). The device has no
/// intermediate integer values between 99 and 100. This is the V2
/// (Vader 4 Pro) LED-blob scale; for V1 (Vader 2/2 Pro) the daemon remaps
/// the composite speed onto a slower Basic-LED period range (28..5,
/// owner feedback 2026-12-21: the old effective range 7..0 was too fast).
pub fn speed_to_loop_time(v: f32) -> u8 {
    let v = v.clamp(0.0, 100.0);
    if v >= 100.0 {
        return 0;
    }
    let lt = 50.0_f32.powf((100.0 - v) / 100.0);
    lt.round().clamp(1.0, 50.0) as u8
}

/// HEX string from RGB channels.
pub fn rgb_to_hex(rgb: [u8; 3]) -> String {
    format!("{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2])
}

/// Page state for `view`: a single parameter instead of eight,
/// to avoid clippy `too_many_arguments`.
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
    /// Whether writing the LED config to the device is allowed. For models
    /// with an unverified config layout (Apex 4 / Vader 3 Pro) it is false:
    /// the "Apply" buttons are inactive, only reading is available.
    pub led_writable: bool,
    /// Whether there is a separate LED blob (229/231). Vader 2/2 Pro lacks it
    /// (the pad does not respond to LED blob reads): the read button is hidden,
    /// the lighting state is visible in the main config card.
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

    // Lighting card.
    let mut led = column![].spacing(10);
    match led_summary {
        Some(summary) => {
            led = led.push(
                text(crate::tr_format!(
                    "Текущий конфиг: {summary}",
                    "Current config: {summary}"
                ))
                .size(13),
            );
        }
        None => {
            let msg = if !led_blob_supported {
                crate::i18n::tr("Отдельного LED-конфига у этой модели нет: состояние подсветки — в карточке основного конфига ниже.", "This model has no separate LED config: lighting state is in the main config card below.")
                    .to_string()
            } else {
                led_error.map(|e| format!("LED: {e}")).unwrap_or_else(|| {
                    crate::i18n::tr(
                        "LED-конфиг ещё не прочитан",
                        "LED config has not been read yet",
                    )
                    .to_string()
                })
            };
            led = led.push(text(msg).size(13).style(theme::muted_style));
        }
    }
    if led_blob_supported {
        led = led.push(
            button(
                text(crate::i18n::tr(
                    "Прочитать с устройства",
                    "Read from device",
                ))
                .size(13),
            )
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
            text(crate::i18n::tr("Цвет", "Color"))
                .size(13)
                .style(theme::muted_style),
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
    // Fine color tuning per R/G/B channel (0..255) with manual entry.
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
            text(crate::tr_format!(
                "Яркость: {brightness:.0}%",
                "Brightness: {brightness:.0}%"
            ))
            .size(13),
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
            text(crate::tr_format!("Скорость (streamlined): {speed:.0}", "Speed (streamlined): {speed:.0}")).size(13),
            slider(0.0..=100.0, speed, DeviceMessage::SpeedChanged)
                .style(theme::slider_style)
                .step(1.0_f32),
            nf(NumberTarget::LedSpeed, format!("{speed:.0}"), number_edit),
            help_tip(crate::i18n::tr("Скорость: 0 — медленно (бывшие 50), 100 — предельно быстро (без задержки). Шкала нелинейная: у быстрых значений больше шагов.", "Speed: 0 is slow (formerly 50), 100 is as fast as possible (no delay). The scale is nonlinear: fast values have more steps.")),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center),
    );

    let mut steady = button(
        text(crate::i18n::tr(
            "Применить: статичный цвет",
            "Apply: static color",
        ))
        .size(13),
    )
    .style(theme::primary_style)
    .padding([6, 14]);
    let mut streamlined = button(
        text(crate::i18n::tr(
            "Применить: streamlined",
            "Apply: streamlined",
        ))
        .size(13),
    )
    .style(theme::secondary_style)
    .padding([6, 14]);
    let mut off = button(text(crate::i18n::tr("Выключить", "Turn off")).size(13))
        .style(theme::secondary_style)
        .padding([6, 14]);
    if !busy && led_writable {
        steady = steady.on_press(DeviceMessage::ApplySteady);
        streamlined = streamlined.on_press(DeviceMessage::ApplyStreamlined);
        off = off.on_press(DeviceMessage::ApplyOff);
    }
    let mut actions = row![steady, streamlined, off]
        .spacing(8)
        .align_y(iced::Alignment::Center);
    if led_writable {
        actions = actions.push(help_tip(crate::i18n::tr("Запись безопасна: сервис снимает бэкап, проверяет read-back и откатывает при несовпадении.", "The write is safe: the service takes a backup, verifies read-back, and rolls back on mismatch.")));
    }
    led = led.push(actions.wrap());
    if busy {
        led = led.push(
            text(crate::i18n::tr(
                "Запись на устройство: бэкап → запись → read-back… ввод не прерывается",
                "Writing to the device: backup → write → read-back… input is not interrupted",
            ))
            .size(13)
            .style(theme::accent_style),
        );
    } else if !led_writable {
        led = led.push(
            text(crate::i18n::tr("Запись подсветки отключена для этой модели: раскладка конфига не проверена на железе. Доступно только чтение с устройства.", "Lighting writes are disabled for this model: the config layout has not been verified on hardware. Only reading from the device is available."))
                .size(12)
                .style(theme::muted_style),
        );
    }

    // Main config card (read-only).
    let mut cfg =
        column![text(crate::i18n::tr("Конфиг устройства", "Device config")).size(16)].spacing(10);
    match device_summary {
        Some(summary) => cfg = cfg.push(text(summary.to_string()).size(13)),
        None => {
            let msg = device_error
                .map(|e| crate::tr_format!("Конфиг: {e}", "Config: {e}"))
                .unwrap_or_else(|| {
                    crate::i18n::tr("Конфиг ещё не прочитан", "Config has not been read yet")
                        .to_string()
                });
            cfg = cfg.push(text(msg).size(13).style(theme::muted_style));
        }
    }
    cfg = cfg.push(
        row![
            button(text(crate::i18n::tr("Прочитать конфиг", "Read config")).size(13))
                .style(theme::secondary_style)
                .padding([5, 12])
                .on_press(DeviceMessage::RefreshDevice),
            help_tip(crate::i18n::tr("Кривые устройства (stick-curve), backup/restore блобов и откат — через CLI flystation-cli по safety-модели: GUI не пишет основной конфиг, чтобы случайная правка не повредила макросы и калибровки.", "Device curves (stick-curve), blob backup/restore, and rollback are available through the flystation-cli CLI under the safety model: the GUI does not write the main config, so an accidental edit cannot damage macros and calibrations.")),
        ]
        .spacing(6)
        .align_y(iced::Alignment::Center),
    );

    let mut content = column![container(led)
        .style(theme::card_style)
        .padding(16)
        .width(Length::Fill)]
    .spacing(12);

    content = content.push(
        container(cfg)
            .style(theme::card_style)
            .padding(16)
            .width(Length::Fill),
    );
    content.into()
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
        // Minimum = the old 50 (loop_time 50), maximum = loop_time 0.
        assert_eq!(speed_to_loop_time(0.0), 50);
        assert_eq!(speed_to_loop_time(100.0), 0);
        let mut prev = 51u8;
        for v in 0..=100 {
            let lt = speed_to_loop_time(v as f32);
            assert!(lt <= prev, "шкала должна быть неубывающей по скорости");
            prev = lt;
        }
        // Fast values are stretched: loop_time 1 spans many steps.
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
