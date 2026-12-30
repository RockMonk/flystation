//! Human-readable summaries of device config blobs (LED / main config).
//!
//! Pure formatting over parsed configs; used by the state machine to
//! report read-back results and by tests for the LED speed scale.

use flydigi_proto::config::{config_name_v1, is_v1_config, parse_config, parse_config_v1};

/// Compare the written blob with the read-back: the common prefix must
/// match, and the tails beyond it must be zero.
pub fn config_blobs_match(written: &[u8], readback: &[u8]) -> bool {
    let n = written.len().min(readback.len());
    written[..n] == readback[..n]
        && written[n..].iter().all(|b| *b == 0)
        && readback[n..].iter().all(|b| *b == 0)
}

/// Basic LED brightness from UI percent (0..100) to the device byte:
/// the V1 Light scale spans the full byte range (SDK default 150).
pub(crate) fn basic_led_light(brightness_pct: u8) -> u8 {
    ((brightness_pct as u16 * 255) / 100) as u8
}

/// Streamlined speed for V1 (Vader 2 / 2 Pro) → Basic LED period.
/// The UI sends the composite scale `speed = 100 - lt`, where
/// lt = 50^((100-slider)/100) ∈ [0,50] (`speed_to_loop_time` on the UI
/// lighting page — it round-trips exactly for the V2 LED blob, whose
/// loop_time = 100 - speed). Recover lt and map it onto a SLOWER V1 period
/// range (owner feedback 2026-12-21): the old double-log composition gave
/// slider 0 → period 7 (too fast) and slider 100 → 0 (no delay). Now
/// lt=50 (slider 0) → 28 (≈4× slower than before) and lt=0 (slider 100) → 5
/// (significantly slower than the old no-delay 0), logarithmic in between.
/// The whole range stays inside the historical 0..50 byte span — no
/// unverified firmware territory. V2 (Vader 4 Pro) is NOT affected: it uses
/// `LedConfig::set_streamlined` with the unchanged loop_time scale.
pub(crate) fn led_speed_to_period(speed: u8) -> u8 {
    let lt = (100u8.saturating_sub(speed)).min(50) as f32;
    let period = 5.0_f32 * (28.0_f32 / 5.0).powf(lt / 50.0);
    period.round().clamp(1.0, 50.0) as u8
}

pub fn led_summary(cfg: &flydigi_proto::config::LedConfig, bytes: usize) -> String {
    let colors: Vec<String> = cfg
        .units
        .iter()
        .enumerate()
        .filter(|(_, u)| **u != [0, 0, 0])
        .take(12)
        .map(|(i, u)| format!("#{i}: {:02X}{:02X}{:02X}", u[0], u[1], u[2]))
        .collect();
    format!(
        "LED-конфиг устройства ({bytes} байт)\nверсия: {}.{}\nрежим (mode): {}\nяркость (light_scale): {}\nrgb_num: {}\nloop: {}..={}, время {}\nнечёрные юниты: {}",
        cfg.version[0],
        cfg.version[1],
        cfg.mode,
        cfg.light_scale,
        cfg.rgb_num,
        cfg.loop_start,
        cfg.loop_end,
        cfg.loop_time,
        if colors.is_empty() {
            "нет".to_string()
        } else {
            colors.join(", ")
        }
    )
}

/// Summary of the main config for any generation: V2 — `parse_config`,
/// V1 (Vader 2 / 2 Pro, version 0.1) — `parse_config_v1`. V1 has no
/// separate LED blob: the lighting is shown from the Basic LED section.
pub fn device_summary_any(blob: &[u8]) -> Result<String, String> {
    if is_v1_config(blob) {
        parse_config_v1(blob).map(|cfg| device_summary_v1(&cfg, blob.len()))
    } else {
        parse_config(blob).map(|cfg| device_summary(&cfg))
    }
}

pub fn device_summary_v1(cfg: &flydigi_proto::config::DeviceConfigV1, bytes: usize) -> String {
    let remapped: Vec<String> = cfg
        .keys
        .iter()
        .enumerate()
        .filter(|(_, t)| **t != 0xFF)
        .take(12)
        .map(|(i, t)| format!("{i}→{t}"))
        .collect();
    format!(
        "Основной конфиг устройства (поколение V1, {bytes} байт)\nверсия: {}.{}\nимя профиля: {}\nбазовый LED: режим {}, период {}, яркость {}, цвета {:02X?} и {:02X?}\nклавиш с ремапом: {}{}\nкривые стиков [zero,p0x,p0y,p1x,p1y]: левый {:?}; правый {:?}\nmotion устройства: тип {}, кнопка {}, метод {}, zero {}, чувствительность {}\nуровень мотора: {}\nхвост макросов: {} байт",
        cfg.version[0],
        cfg.version[1],
        config_name_v1(&cfg.name_raw),
        cfg.led.mode,
        cfg.led.period,
        cfg.led.light,
        cfg.led.color0,
        cfg.led.color1,
        remapped.len(),
        if remapped.is_empty() {
            String::new()
        } else {
            format!(" ({})", remapped.join(", "))
        },
        &cfg.joy[0..5],
        &cfg.joy[5..10],
        cfg.motion.map_type,
        cfg.motion.open_key_id,
        cfg.motion.open_map_method,
        cfg.motion.zero,
        cfg.motion.sensitivity,
        cfg.motor_level,
        cfg.macro_tail.len(),
    )
}

pub fn device_summary(cfg: &flydigi_proto::config::DeviceConfig) -> String {
    format!(
        "Основной конфиг устройства\nверсия: {}.{}\nдлина пакета: {}\nбазовый LED: режим {}, период {}, яркость {}, цвета {:02X?} и {:02X?}\nкривые: левый стик {:?}; правый стик {:?}; LT {:?}; RT {:?}\nmotion устройства: {:?}\nмоторы: {:?}\nхвост макросов: {} байт",
        cfg.version[0],
        cfg.version[1],
        cfg.package_length,
        cfg.led.mode,
        cfg.led.period,
        cfg.led.light,
        cfg.led.color0,
        cfg.led.color1,
        cfg.left_curve,
        cfg.right_curve,
        cfg.left_trigger_curve,
        cfg.right_trigger_curve,
        cfg.motion,
        cfg.motor,
        cfg.macro_tail.len()
    )
}
