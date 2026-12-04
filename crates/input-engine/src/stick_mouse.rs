//! Stick→mouse и mouse→stick. Реализация — Фаза 4.
//!
//! Чистые конвертеры без I/O. Stick→mouse: отклонение стика даёт
//! скорость курсора (counts/сек при полном отклонении) с накоплением
//! подпиксельного остатка, как в gyro→mouse. Mouse→stick: дельты
//! мыши сдвигают виртуальную позицию стика, без новых дельт позиция
//! линейно возвращается к центру за `decay_ms`. Время кадра (`dt_ms`)
//! передаётся явно — тесты детерминированы.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum StickSide {
    Left,
    #[default]
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StickToMouseSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub source: StickSide,
    /// Скорость курсора при полном отклонении, counts/сек.
    #[serde(default = "default_stick_mouse_sensitivity")]
    pub sensitivity_x: f32,
    #[serde(default = "default_stick_mouse_sensitivity")]
    pub sensitivity_y: f32,
    /// Радиальная мёртвая зона 0.0..=0.9.
    #[serde(default = "default_stick_mouse_deadzone")]
    pub deadzone: f32,
    #[serde(default)]
    pub invert_x: bool,
    #[serde(default)]
    pub invert_y: bool,
}

fn default_stick_mouse_sensitivity() -> f32 {
    1000.0
}
fn default_stick_mouse_deadzone() -> f32 {
    0.15
}

impl Default for StickToMouseSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            source: StickSide::Right,
            sensitivity_x: default_stick_mouse_sensitivity(),
            sensitivity_y: default_stick_mouse_sensitivity(),
            deadzone: default_stick_mouse_deadzone(),
            invert_x: false,
            invert_y: false,
        }
    }
}

impl StickToMouseSettings {
    pub fn is_valid(&self) -> bool {
        (0.0..=10000.0).contains(&self.sensitivity_x)
            && (0.0..=10000.0).contains(&self.sensitivity_y)
            && (0.0..=0.9).contains(&self.deadzone)
    }
}

#[derive(Debug, Default)]
pub struct StickToMouseProcessor {
    remainder_x: f32,
    remainder_y: f32,
}

impl StickToMouseProcessor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn process(
        &mut self,
        settings: &StickToMouseSettings,
        lx: i16,
        ly: i16,
        rx: i16,
        ry: i16,
        dt_ms: f32,
    ) -> (i32, i32) {
        if !settings.enabled {
            self.remainder_x = 0.0;
            self.remainder_y = 0.0;
            return (0, 0);
        }
        let (sx, sy) = match settings.source {
            StickSide::Left => (lx, ly),
            StickSide::Right => (rx, ry),
        };
        let mut x = sx as f32 / 32768.0;
        let mut y = sy as f32 / 32768.0;
        let mag = (x * x + y * y).sqrt();
        let dz = settings.deadzone.clamp(0.0, 0.9);
        if mag <= dz || mag <= 1e-6 {
            self.remainder_x = 0.0;
            self.remainder_y = 0.0;
            return (0, 0);
        }
        let scaled = (mag - dz) / (1.0 - dz);
        let k = scaled / mag;
        x *= k;
        y *= k;
        if settings.invert_x {
            x = -x;
        }
        if settings.invert_y {
            y = -y;
        }
        let dt_s = dt_ms.clamp(0.0, 100.0) / 1000.0;
        let counts_x = x * settings.sensitivity_x * dt_s + self.remainder_x;
        let counts_y = y * settings.sensitivity_y * dt_s + self.remainder_y;
        let dx = counts_x.trunc() as i32;
        let dy = counts_y.trunc() as i32;
        self.remainder_x = counts_x - dx as f32;
        self.remainder_y = counts_y - dy as f32;
        (dx, dy)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MouseToStickSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub target: StickSide,
    /// Сдвиг позиции стика на один count мыши, доля полного отклонения.
    #[serde(default = "default_mouse_stick_sensitivity")]
    pub sensitivity: f32,
    /// Время линейного возврата к центру без дельт, мс; 0 — без возврата.
    #[serde(default = "default_mouse_stick_decay")]
    pub decay_ms: u64,
    #[serde(default)]
    pub invert_x: bool,
    #[serde(default)]
    pub invert_y: bool,
}

fn default_mouse_stick_sensitivity() -> f32 {
    0.005
}
fn default_mouse_stick_decay() -> u64 {
    300
}

impl Default for MouseToStickSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            target: StickSide::Right,
            sensitivity: default_mouse_stick_sensitivity(),
            decay_ms: default_mouse_stick_decay(),
            invert_x: false,
            invert_y: false,
        }
    }
}

impl MouseToStickSettings {
    pub fn is_valid(&self) -> bool {
        (0.0001..=0.1).contains(&self.sensitivity) && self.decay_ms <= 10000
    }
}

fn move_toward_zero(value: f32, step: f32) -> f32 {
    if value > 0.0 {
        (value - step).max(0.0)
    } else if value < 0.0 {
        (value + step).min(0.0)
    } else {
        0.0
    }
}

#[derive(Debug, Default)]
pub struct MouseToStickProcessor {
    pos_x: f32,
    pos_y: f32,
}

impl MouseToStickProcessor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Применить дельту мыши за кадр и вернуть позицию стика.
    /// Ось без дельты возвращается к центру со скоростью полного
    /// отклонения за `decay_ms`. `dt_ms` — дробный dt кадра в мс.
    pub fn process(
        &mut self,
        settings: &MouseToStickSettings,
        dx: i32,
        dy: i32,
        dt_ms: f32,
    ) -> (i16, i16) {
        if !settings.enabled {
            self.pos_x = 0.0;
            self.pos_y = 0.0;
            return (0, 0);
        }
        let mut mx = dx as f32 * settings.sensitivity;
        let mut my = dy as f32 * settings.sensitivity;
        if settings.invert_x {
            mx = -mx;
        }
        if settings.invert_y {
            my = -my;
        }
        self.pos_x = (self.pos_x + mx).clamp(-1.0, 1.0);
        self.pos_y = (self.pos_y + my).clamp(-1.0, 1.0);
        if settings.decay_ms > 0 {
            let step = dt_ms / (settings.decay_ms as f32);
            if dx == 0 {
                self.pos_x = move_toward_zero(self.pos_x, step);
            }
            if dy == 0 {
                self.pos_y = move_toward_zero(self.pos_y, step);
            }
        }
        (
            (self.pos_x * 32767.0).round() as i16,
            (self.pos_y * 32767.0).round() as i16,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stick_mouse_on() -> StickToMouseSettings {
        StickToMouseSettings {
            enabled: true,
            deadzone: 0.0,
            ..StickToMouseSettings::default()
        }
    }

    #[test]
    fn stick_full_deflection_gives_full_speed() {
        let s = stick_mouse_on();
        let mut p = StickToMouseProcessor::new();
        // Полное отклонение 32767/32768 даёт 15.999 counts за кадр:
        // первый кадр 15, остаток 0.999 копится и даёт 16 на втором.
        assert_eq!(p.process(&s, 0, 0, 32767, 0, 16.0), (15, 0));
        assert_eq!(p.process(&s, 0, 0, 32767, 0, 16.0), (16, 0));
        p.reset();
        assert_eq!(p.process(&s, 0, 0, 0, 32767, 16.0), (0, 15));
    }

    #[test]
    fn stick_deadzone_and_remainder() {
        let mut s = stick_mouse_on();
        s.deadzone = 0.5;
        let mut p = StickToMouseProcessor::new();
        assert_eq!(p.process(&s, 0, 0, 10000, 0, 16.0), (0, 0));
        let s2 = stick_mouse_on();
        // Половинное отклонение: 0.5 * 1000 * 0.001 = 0.5 counts/кадр,
        // целое смещение — каждый второй кадр.
        let mut total = 0;
        for _ in 0..4 {
            total += p.process(&s2, 0, 0, 16384, 0, 1.0).0;
        }
        assert_eq!(total, 2);
    }

    #[test]
    fn mouse_delta_moves_and_clamps_stick() {
        let s = MouseToStickSettings {
            enabled: true,
            decay_ms: 0,
            ..MouseToStickSettings::default()
        };
        let mut p = MouseToStickProcessor::new();
        // 100 counts * 0.005 = 0.5 отклонения.
        assert_eq!(p.process(&s, 100, 0, 16.0), (16384, 0));
        assert_eq!(p.process(&s, 1000, 0, 16.0), (32767, 0));
    }

    #[test]
    fn mouse_stick_decays_to_center_without_deltas() {
        let s = MouseToStickSettings {
            enabled: true,
            decay_ms: 160,
            ..MouseToStickSettings::default()
        };
        let mut p = MouseToStickProcessor::new();
        assert_eq!(p.process(&s, 100, 0, 16.0), (16384, 0));
        // Шаг возврата за 16 мс: 16/160 = 0.1; 0.5 -> 0.4 -> 0.3.
        assert_eq!(p.process(&s, 0, 0, 16.0), (13107, 0));
        assert_eq!(p.process(&s, 0, 0, 16.0), (9830, 0));
        for _ in 0..3 {
            p.process(&s, 0, 0, 16.0);
        }
        assert_eq!(p.process(&s, 0, 0, 16.0), (0, 0));
    }

    #[test]
    fn disabled_converters_give_zero() {
        let sm = StickToMouseSettings::default();
        let mut p = StickToMouseProcessor::new();
        assert_eq!(p.process(&sm, 0, 0, 32767, 32767, 16.0), (0, 0));
        let ms = MouseToStickSettings::default();
        let mut p = MouseToStickProcessor::new();
        assert_eq!(p.process(&ms, 500, 500, 16.0), (0, 0));
    }

    #[test]
    fn settings_validation() {
        assert!(stick_mouse_on().is_valid());
        let mut bad = stick_mouse_on();
        bad.deadzone = 1.5;
        assert!(!bad.is_valid());
        assert!(MouseToStickSettings::default().is_valid());
        let bad = MouseToStickSettings {
            sensitivity: 0.0,
            ..Default::default()
        };
        assert!(!bad.is_valid());
    }
}
