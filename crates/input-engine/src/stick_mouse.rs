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

/// Настройки stick→mouse одного стика: свои чувствительность,
/// мёртвая зона и инверсии; независимы от второго стика.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StickToMouseSideSettings {
    #[serde(default)]
    pub enabled: bool,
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

const DEFAULT_STICK_MOUSE_SENSITIVITY: f32 = 1000.0;
const DEFAULT_STICK_MOUSE_DEADZONE: f32 = 0.15;

fn default_stick_mouse_sensitivity() -> f32 {
    DEFAULT_STICK_MOUSE_SENSITIVITY
}
fn default_stick_mouse_deadzone() -> f32 {
    DEFAULT_STICK_MOUSE_DEADZONE
}

impl Default for StickToMouseSideSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            sensitivity_x: default_stick_mouse_sensitivity(),
            sensitivity_y: default_stick_mouse_sensitivity(),
            deadzone: default_stick_mouse_deadzone(),
            invert_x: false,
            invert_y: false,
        }
    }
}

impl StickToMouseSideSettings {
    pub fn is_valid(&self) -> bool {
        (0.0..=10000.0).contains(&self.sensitivity_x)
            && (0.0..=10000.0).contains(&self.sensitivity_y)
            && (0.0..=0.9).contains(&self.deadzone)
    }
}

fn is_false(v: &bool) -> bool {
    !*v
}
fn is_default_sensitivity(v: &f32) -> bool {
    *v == DEFAULT_STICK_MOUSE_SENSITIVITY
}
fn is_default_stick_mouse_deadzone(v: &f32) -> bool {
    *v == DEFAULT_STICK_MOUSE_DEADZONE
}
fn is_default_source(s: &StickSide) -> bool {
    *s == StickSide::Right
}

/// Stick→mouse для обоих стиков независимо. Плоские поля
/// `enabled/source/sensitivity_*/deadzone/invert_*` — legacy-формат
/// одного глобального источника (профили до независимых настроек):
/// при загрузке `migrate_legacy` переносит их в сторону `source`
/// (если та ещё дефолтная) и очищает; в сериализованном профиле они
/// пропускаются. Новые профили пишут только `[stick_to_mouse.left]`
/// и `[stick_to_mouse.right]`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StickToMouseSettings {
    #[serde(default)]
    pub left: StickToMouseSideSettings,
    #[serde(default)]
    pub right: StickToMouseSideSettings,
    // Legacy-поля одного источника (только миграция, см. выше).
    #[serde(default, skip_serializing_if = "is_false")]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "is_default_source")]
    pub source: StickSide,
    #[serde(
        default = "default_stick_mouse_sensitivity",
        skip_serializing_if = "is_default_sensitivity"
    )]
    pub sensitivity_x: f32,
    #[serde(
        default = "default_stick_mouse_sensitivity",
        skip_serializing_if = "is_default_sensitivity"
    )]
    pub sensitivity_y: f32,
    #[serde(
        default = "default_stick_mouse_deadzone",
        skip_serializing_if = "is_default_stick_mouse_deadzone"
    )]
    pub deadzone: f32,
    #[serde(default, skip_serializing_if = "is_false")]
    pub invert_x: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub invert_y: bool,
}

impl Default for StickToMouseSettings {
    fn default() -> Self {
        Self {
            left: StickToMouseSideSettings::default(),
            right: StickToMouseSideSettings::default(),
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
    pub fn side(&self, side: StickSide) -> &StickToMouseSideSettings {
        match side {
            StickSide::Left => &self.left,
            StickSide::Right => &self.right,
        }
    }

    pub fn side_mut(&mut self, side: StickSide) -> &mut StickToMouseSideSettings {
        match side {
            StickSide::Left => &mut self.left,
            StickSide::Right => &mut self.right,
        }
    }

    pub fn is_valid(&self) -> bool {
        // Legacy-поля тоже проверяем: профиль, собранный кодом в
        // старом формате до миграции, не должен проходить с битой зоной.
        self.left.is_valid()
            && self.right.is_valid()
            && (0.0..=10000.0).contains(&self.sensitivity_x)
            && (0.0..=10000.0).contains(&self.sensitivity_y)
            && (0.0..=0.9).contains(&self.deadzone)
    }

    /// Перенести legacy-настройки одного источника в его сторону
    /// (только если сторона ещё полностью дефолтная — вложенные
    /// настройки выигрывают), затем очистить legacy до дефолтов.
    /// Идемпотентно.
    pub fn migrate_legacy(&mut self) {
        let legacy = StickToMouseSideSettings {
            enabled: self.enabled,
            sensitivity_x: self.sensitivity_x,
            sensitivity_y: self.sensitivity_y,
            deadzone: self.deadzone,
            invert_x: self.invert_x,
            invert_y: self.invert_y,
        };
        let target = self.side_mut(self.source);
        if *target == StickToMouseSideSettings::default() {
            *target = legacy;
        }
        self.enabled = false;
        self.source = StickSide::Right;
        self.sensitivity_x = default_stick_mouse_sensitivity();
        self.sensitivity_y = default_stick_mouse_sensitivity();
        self.deadzone = default_stick_mouse_deadzone();
        self.invert_x = false;
        self.invert_y = false;
    }
}

#[derive(Debug, Default)]
pub struct StickToMouseProcessor {
    remainder: [(f32, f32); 2],
}

impl StickToMouseProcessor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Вклады обоих стиков суммируются (выключенный стик даёт ноль
    /// и сбрасывает свой остаток, как раньше общий конвертер).
    pub fn process(
        &mut self,
        settings: &StickToMouseSettings,
        lx: i16,
        ly: i16,
        rx: i16,
        ry: i16,
        dt_ms: f32,
    ) -> (i32, i32) {
        let left = process_side(&settings.left, lx, ly, dt_ms, &mut self.remainder[0]);
        let right = process_side(&settings.right, rx, ry, dt_ms, &mut self.remainder[1]);
        (
            left.0.saturating_add(right.0),
            left.1.saturating_add(right.1),
        )
    }
}

fn process_side(
    settings: &StickToMouseSideSettings,
    sx: i16,
    sy: i16,
    dt_ms: f32,
    remainder: &mut (f32, f32),
) -> (i32, i32) {
    if !settings.enabled {
        *remainder = (0.0, 0.0);
        return (0, 0);
    }
    let mut x = sx as f32 / 32768.0;
    let mut y = sy as f32 / 32768.0;
    let mag = (x * x + y * y).sqrt();
    let dz = settings.deadzone.clamp(0.0, 0.9);
    if mag <= dz || mag <= 1e-6 {
        *remainder = (0.0, 0.0);
        return (0, 0);
    }
    // Аудит 2026-12-10: на диагонали mag до √2, scaled без клампа
    // давал скорость выше одиночной оси при большой deadzone.
    let scaled = ((mag - dz) / (1.0 - dz)).clamp(0.0, 1.0);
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
    let counts_x = x * settings.sensitivity_x * dt_s + remainder.0;
    let counts_y = y * settings.sensitivity_y * dt_s + remainder.1;
    // Не-finite counts не отравляют remainder (см. gyro).
    if !counts_x.is_finite() || !counts_y.is_finite() {
        return (0, 0);
    }
    let dx = counts_x.trunc() as i32;
    let dy = counts_y.trunc() as i32;
    remainder.0 = counts_x - dx as f32;
    remainder.1 = counts_y - dy as f32;
    (dx, dy)
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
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
            // Аудит 2026-12-10: dt не клампился — отрицательный dt уводил
            // позицию от центра вместо возврата.
            let step = dt_ms.clamp(0.0, 100.0) / (settings.decay_ms as f32);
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
        let mut s = StickToMouseSettings::default();
        s.right.enabled = true;
        s.right.deadzone = 0.0;
        s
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
        s.right.deadzone = 0.5;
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
    fn stick_deadzone_diagonal_is_clamped_to_single_axis_speed() {
        // Аудит 2026-12-10: при dz=0.9 диагональ (mag √2) без клампа scaled
        // давала (58,58) counts против (15,0) на одной оси.
        let mut s = stick_mouse_on();
        s.deadzone = 0.9;
        let mut p = StickToMouseProcessor::new();
        let (dx, dy) = p.process(&s, 0, 0, 32767, 32767, 16.0);
        assert!(dx.abs() <= 16 && dy.abs() <= 16, "got ({dx}, {dy})");
    }

    #[test]
    fn mouse_stick_negative_dt_does_not_move_away_from_center() {
        // Аудит 2026-12-10: отрицательный dt разворачивал decay.
        let s = MouseToStickSettings {
            enabled: true,
            decay_ms: 300,
            ..MouseToStickSettings::default()
        };
        let mut p = MouseToStickProcessor::new();
        assert_eq!(p.process(&s, 100, 0, 16.0), (16384, 0));
        let (x, _) = p.process(&s, 0, 0, -16.0);
        assert!((0..=16384).contains(&x), "got {x}");
    }

    #[test]
    fn both_sticks_sum_independent_contributions() {
        let mut s = stick_mouse_on();
        s.left.enabled = true;
        s.left.deadzone = 0.0;
        let mut p = StickToMouseProcessor::new();
        // Оба стика на максимум вправо: 15 + 15 counts за первый кадр.
        assert_eq!(p.process(&s, 32767, 0, 32767, 0, 16.0), (30, 0));
        // Выключенный левый стик не вносит вклада и не копит остаток.
        s.left.enabled = false;
        assert_eq!(p.process(&s, 32767, 0, 32767, 0, 16.0), (16, 0));
    }

    #[test]
    fn legacy_migration_moves_flat_fields_to_source_side() {
        let mut s = StickToMouseSettings {
            enabled: true,
            source: StickSide::Left,
            sensitivity_x: 2000.0,
            sensitivity_y: 500.0,
            deadzone: 0.2,
            invert_y: true,
            ..StickToMouseSettings::default()
        };
        s.migrate_legacy();
        assert!(s.left.enabled);
        assert_eq!(s.left.sensitivity_x, 2000.0);
        assert_eq!(s.left.sensitivity_y, 500.0);
        assert_eq!(s.left.deadzone, 0.2);
        assert!(s.left.invert_y);
        assert_eq!(s.right, StickToMouseSideSettings::default());
        // Legacy очищен до дефолтов; повторная миграция идемпотентна.
        assert!(!s.enabled);
        assert_eq!(s.source, StickSide::Right);
        let once = s;
        s.migrate_legacy();
        assert_eq!(s, once);
        // Вложенные настройки выигрывают над legacy того же стика.
        let mut s = StickToMouseSettings {
            enabled: true,
            source: StickSide::Right,
            sensitivity_x: 3000.0,
            ..StickToMouseSettings::default()
        };
        s.right.sensitivity_x = 700.0;
        s.migrate_legacy();
        assert_eq!(s.right.sensitivity_x, 700.0);
        assert!(!s.right.enabled);
    }

    #[test]
    fn settings_validation() {
        assert!(stick_mouse_on().is_valid());
        let mut bad = stick_mouse_on();
        bad.right.deadzone = 1.5;
        assert!(!bad.is_valid());
        assert!(MouseToStickSettings::default().is_valid());
        let bad = MouseToStickSettings {
            sensitivity: 0.0,
            ..Default::default()
        };
        assert!(!bad.is_valid());
    }
}
