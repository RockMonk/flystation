//! Analog conversions: deadzones, response curves, stick/trigger zones.
//!
//! Pure logic without OS or I/O. All functions work with normalized
//! values: sticks -1.0..=1.0 (radial), triggers 0.0..=1.0.
//! Hot path (1000 Hz): no allocations, arithmetic only.

use serde::{Deserialize, Serialize};

/// Response curve. Applied to the magnitude after the deadzone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Curve {
    /// Linear: output equals input.
    #[default]
    Linear,
    /// Power curve: `|x|^exponent` with the sign preserved.
    /// exponent > 1 — less sensitive near the center, exponent < 1 — the opposite.
    Exponential { exponent: f32 },
    /// Piecewise-linear by (input, output) points, both coordinates 0.0..=1.0.
    /// Points must be sorted by input; the first is (0, 0), the last is (1, 1).
    Custom { points: Vec<(f32, f32)> },
}

impl Curve {
    /// Apply to an unsigned value 0.0..=1.0. Result is in 0.0..=1.0.
    pub fn apply_unsigned(&self, x: f32) -> f32 {
        let x = x.clamp(0.0, 1.0);
        match self {
            Self::Linear => x,
            Self::Exponential { exponent } => {
                let e = exponent.clamp(0.1, 5.0);
                x.powf(e)
            }
            Self::Custom { points } => {
                if points.is_empty() {
                    return x;
                }
                if x <= points[0].0 {
                    return points[0].1.clamp(0.0, 1.0);
                }
                for w in points.windows(2) {
                    let (x0, y0) = w[0];
                    let (x1, y1) = w[1];
                    if x <= x1 {
                        if x1 <= x0 {
                            return y1.clamp(0.0, 1.0);
                        }
                        let t = (x - x0) / (x1 - x0);
                        return (y0 + t * (y1 - y0)).clamp(0.0, 1.0);
                    }
                }
                points[points.len() - 1].1.clamp(0.0, 1.0)
            }
        }
    }

    /// Apply to a signed value -1.0..=1.0 with the sign preserved.
    pub fn apply_signed(&self, x: f32) -> f32 {
        let x = x.clamp(-1.0, 1.0);
        self.apply_unsigned(x.abs()) * x.signum()
    }

    /// Validate custom curve points: sorted, in range, from (0,0) to (1,1).
    pub fn is_valid(&self) -> bool {
        match self {
            Self::Linear => true,
            Self::Exponential { exponent } => exponent.is_finite() && *exponent > 0.0,
            Self::Custom { points } => {
                if points.len() < 2 {
                    return false;
                }
                let mut prev = -1.0f32;
                for (x, y) in points {
                    if !x.is_finite() || !y.is_finite() {
                        return false;
                    }
                    if !(0.0..=1.0).contains(x) || !(0.0..=1.0).contains(y) {
                        return false;
                    }
                    if *x < prev {
                        return false;
                    }
                    prev = *x;
                }
                points[0].0 == 0.0
                    && points[0].1 == 0.0
                    && points[points.len() - 1].0 == 1.0
                    && points[points.len() - 1].1 == 1.0
            }
        }
    }
}

/// Deadzone for a signed value -1.0..=1.0: values inside the zone become 0,
/// the remainder is linearly stretched to 0.0..=1.0.
pub fn apply_deadzone(value: f32, deadzone: f32) -> f32 {
    apply_deadzone_ranged(value, deadzone, 1.0)
}

/// Inner + outer deadzone for a signed value -1.0..=1.0 (user request
/// 2026-12-19): |v| <= inner → 0; |v| >= outer → full scale (±1);
/// in between — linearly stretched to 0.0..=1.0. The outer zone is
/// clamped to (inner, 1.0]; outer = 1.0 is the legacy inner-only behavior.
pub fn apply_deadzone_ranged(value: f32, inner: f32, outer: f32) -> f32 {
    let inner = inner.clamp(0.0, 0.9);
    let outer = outer.clamp(inner + 0.01, 1.0);
    let a = value.abs();
    if a <= inner {
        0.0
    } else if a >= outer {
        value.signum()
    } else {
        ((a - inner) / (outer - inner)).clamp(0.0, 1.0) * value.signum()
    }
}

/// Maximum mappings per zone (Phase 4, reWASD Advanced).
pub const MAX_ZONE_MAPPINGS: usize = 3;

/// Stick/trigger zone: a magnitude range 0.0..=1.0 and its mappings.
/// A mapping is an engine string (see `parse_zone_action`): holding a target
/// (`key:`/`button:`/`mouse:`), all button actions in string form
/// (`turbo:…`, `toggle:…`, `chord:…`, `combo:…`, `shift:…`, `radial:…`,
/// `gyro_toggle`/`gyro_on`/`gyro_off`) — just like on buttons, only
/// the source is stick deflection/trigger pressure instead of a press.
/// Stick deflection direction for the zone: Any — any direction (as before, magnitude only).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ZoneDirection {
    #[default]
    Any,
    Up,
    Down,
    Left,
    Right,
}

/// Zone mapping target: kind (`key`/`button`/`mouse`) and its code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ZoneTarget<'a> {
    pub kind: &'a str,
    pub code: &'a str,
}

/// Parse a target with the `key:`/`button:`/`mouse:` prefix; None —
/// an unknown prefix.
pub fn parse_zone_target(m: &str) -> Option<ZoneTarget<'_>> {
    m.strip_prefix("key:")
        .map(|code| ZoneTarget { kind: "key", code })
        .or_else(|| {
            m.strip_prefix("button:").map(|code| ZoneTarget {
                kind: "button",
                code,
            })
        })
        .or_else(|| {
            m.strip_prefix("mouse:").map(|code| ZoneTarget {
                kind: "mouse",
                code,
            })
        })
}

/// Whether the zone target is valid (a known code of the chosen kind).
pub fn zone_target_valid(t: ZoneTarget<'_>) -> bool {
    match t.kind {
        "key" => vdev::is_supported_key(t.code),
        "button" => crate::engine::parse_button(t.code).is_some(),
        "mouse" => vdev::is_supported_mouse_button(t.code),
        _ => false,
    }
}

/// Parsed zone mapping: all `profile::Action` button actions in the
/// string form of zones. Formats:
/// - hold: `key:KEY_W`, `button:A`, `mouse:BTN_LEFT`;
/// - `turbo:<rate_hz 1..=50>:<target>` — repeat the target at a rate;
/// - `toggle:<target>` — latch the target on zone entry;
/// - `chord:<target>+<target>+…` — hold 2–4 targets simultaneously;
/// - `combo:<name>` — macro on zone entry;
/// - `shift:<layer>` — layer active while in the zone;
/// - `radial:<menu>` — menu open in the zone, action fires on exit;
/// - `gyro_toggle` / `gyro_on` / `gyro_off` — the gyro master switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZoneAction<'a> {
    Hold(ZoneTarget<'a>),
    Turbo {
        rate_hz: u32,
        target: ZoneTarget<'a>,
    },
    Toggle {
        target: ZoneTarget<'a>,
    },
    /// Raw part after `chord:`: targets separated by `+` (target codes contain no `+`).
    Chord(&'a str),
    Combo(&'a str),
    Shift(&'a str),
    Radial(&'a str),
    /// Rumble pattern bound to the zone (owner request 2026-12-21): plays on
    /// zone entry, stops on zone exit (a finite pattern may end earlier).
    /// The pattern must exist in `Profile.rumble_patterns` (validated).
    Rumble(&'a str),
    GyroToggle,
    GyroOn,
    GyroOff,
}

/// Parse a zone mapping string; an unknown format yields None
/// (the engine silently skips such a mapping, validation rejects it).
pub fn parse_zone_action(m: &str) -> Option<ZoneAction<'_>> {
    match m {
        "gyro_toggle" => return Some(ZoneAction::GyroToggle),
        "gyro_on" => return Some(ZoneAction::GyroOn),
        "gyro_off" => return Some(ZoneAction::GyroOff),
        _ => {}
    }
    if let Some(rest) = m.strip_prefix("turbo:") {
        let (rate_s, inner) = rest.split_once(':')?;
        let rate_hz: u32 = rate_s.parse().ok()?;
        return Some(ZoneAction::Turbo {
            rate_hz,
            target: parse_zone_target(inner)?,
        });
    }
    if let Some(rest) = m.strip_prefix("toggle:") {
        return Some(ZoneAction::Toggle {
            target: parse_zone_target(rest)?,
        });
    }
    if let Some(rest) = m.strip_prefix("chord:") {
        return Some(ZoneAction::Chord(rest));
    }
    if let Some(rest) = m.strip_prefix("combo:") {
        return Some(ZoneAction::Combo(rest));
    }
    if let Some(rest) = m.strip_prefix("shift:") {
        return Some(ZoneAction::Shift(rest));
    }
    if let Some(rest) = m.strip_prefix("radial:") {
        return Some(ZoneAction::Radial(rest));
    }
    if let Some(rest) = m.strip_prefix("rumble:") {
        return Some(ZoneAction::Rumble(rest));
    }
    parse_zone_target(m).map(ZoneAction::Hold)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnalogZone {
    pub name: String,
    pub min: f32,
    pub max: f32,
    #[serde(default)]
    pub mappings: Vec<String>,
    /// Stick direction; ignored for triggers.
    #[serde(default)]
    pub direction: ZoneDirection,
}

/// Hysteresis of the active zone boundaries (audit 2026-12-13, P2-1): the zone
/// is held until the magnitude leaves the boundaries widened by this
/// amount (2% of travel). Jitter at the boundary no longer produces a stream
/// of press/release at the frame rate.
pub const ZONE_HYSTERESIS: f32 = 0.02;

impl AnalogZone {
    pub fn contains(&self, magnitude: f32) -> bool {
        (magnitude >= self.min && magnitude < self.max)
            || (self.max >= 1.0 && magnitude >= self.min && magnitude <= 1.0)
    }

    fn direction_matches(&self, x: f32, y: f32) -> bool {
        match self.direction {
            ZoneDirection::Any => true,
            ZoneDirection::Up => y < -0.2 && y.abs() >= x.abs(),
            ZoneDirection::Down => y > 0.2 && y.abs() >= x.abs(),
            ZoneDirection::Left => x < -0.2 && x.abs() >= y.abs(),
            ZoneDirection::Right => x > 0.2 && x.abs() >= y.abs(),
        }
    }

    /// Check with direction taken into account: x/y are the normalized stick
    /// deflection -1.0..=1.0 (up is y < 0, as in evdev). For triggers the
    /// direction is always Any, so a call with (0, 0) also passes.
    pub fn contains_directional(&self, magnitude: f32, x: f32, y: f32) -> bool {
        self.contains(magnitude) && self.direction_matches(x, y)
    }

    /// Holding an already-active zone: boundaries widened by hyst (entry uses
    /// the regular contains/contains_directional, exit uses these).
    pub fn contains_hyst(&self, magnitude: f32, hyst: f32) -> bool {
        let min = (self.min - hyst).max(0.0);
        let max = self.max + hyst;
        (magnitude >= min && magnitude < max)
            || (max >= 1.0 && magnitude >= min && magnitude <= 1.0)
    }

    /// Holding an active directional zone: hysteresis on the magnitude,
    /// the direction must match (a direction change is an exit).
    pub fn contains_directional_hyst(&self, magnitude: f32, x: f32, y: f32, hyst: f32) -> bool {
        self.contains_hyst(magnitude, hyst) && self.direction_matches(x, y)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("пустое имя зоны".into());
        }
        if !(0.0..=1.0).contains(&self.min)
            || !(0.0..=1.0).contains(&self.max)
            || self.min >= self.max
        {
            return Err(format!(
                "неверный диапазон зоны {}: {}..{}",
                self.name, self.min, self.max
            ));
        }
        if self.mappings.len() > MAX_ZONE_MAPPINGS {
            return Err(format!(
                "зона {}: больше {} маппингов",
                self.name, MAX_ZONE_MAPPINGS
            ));
        }
        for m in &self.mappings {
            let valid = match parse_zone_action(m) {
                Some(ZoneAction::Hold(t)) | Some(ZoneAction::Toggle { target: t }) => {
                    zone_target_valid(t)
                }
                Some(ZoneAction::Turbo { rate_hz, target }) => {
                    (1..=50).contains(&rate_hz) && zone_target_valid(target)
                }
                Some(ZoneAction::Chord(payload)) => {
                    let targets: Vec<&str> = payload.split('+').collect();
                    (2..=crate::profile::MAX_CHORD_TARGETS).contains(&targets.len())
                        && targets
                            .iter()
                            .all(|t| parse_zone_target(t).is_some_and(zone_target_valid))
                }
                Some(ZoneAction::Combo(name))
                | Some(ZoneAction::Shift(name))
                | Some(ZoneAction::Radial(name))
                | Some(ZoneAction::Rumble(name)) => !name.trim().is_empty(),
                Some(ZoneAction::GyroToggle | ZoneAction::GyroOn | ZoneAction::GyroOff) => true,
                None => false,
            };
            if !valid {
                return Err(format!("неверный маппинг зоны {}: {m}", self.name));
            }
        }
        Ok(())
    }
}

/// Validate a list of zones. `trigger` — trigger zones: direction is not
/// supported for them by the engine (a single axis), so it is rejected
/// by validation rather than silently ignored (audit 2026-12-13, P2-3).
pub fn validate_zones(zones: &[AnalogZone], trigger: bool) -> Result<(), String> {
    let mut names = std::collections::HashSet::new();
    for z in zones {
        z.validate()?;
        if trigger && z.direction != ZoneDirection::Any {
            return Err(format!(
                "зона {}: направление задаётся только для стиков",
                z.name
            ));
        }
        if !names.insert(z.name.as_str()) {
            return Err(format!("зона повторяется: {}", z.name));
        }
    }
    Ok(())
}

/// Settings for one stick.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StickSettings {
    /// Radial inner deadzone, 0.0..=0.9. Default is 0.08.
    #[serde(default = "default_stick_deadzone")]
    pub deadzone: f32,
    /// Radial outer deadzone, (deadzone, 1.0]: deflections at/above it are
    /// full scale (user request 2026-12-19). Default 1.0 — no outer zone.
    #[serde(
        default = "default_outer_deadzone",
        skip_serializing_if = "is_default_outer_deadzone"
    )]
    pub outer_deadzone: f32,
    /// Stick signal filtering, -1.0..=1.0 (user request 2026-12-19, an
    /// analog of the GameSir Nexus "RC filtering" jitter↔smooth slider):
    /// 0 — raw passthrough; >0 — low-pass smoothing (EMA, time constant up
    /// to 150 ms) that suppresses sensor noise/tremor at the cost of a
    /// small lag; <0 — velocity emphasis ("jitter" end): changes are
    /// amplified up to 2x for a snappier, rawer feel. No artificial noise
    /// is injected (the GameSir dither variant became an aim-assist exploit
    /// and was removed by the vendor — we deliberately do not replicate it).
    #[serde(default, skip_serializing_if = "is_default_filtering")]
    pub filtering: f32,
    #[serde(default)]
    pub curve: Curve,
    #[serde(default)]
    pub invert_x: bool,
    #[serde(default)]
    pub invert_y: bool,
    /// Zones by the stick's radial magnitude (Phase 4).
    #[serde(default)]
    pub zones: Vec<AnalogZone>,
}

fn default_stick_deadzone() -> f32 {
    0.08
}

fn default_outer_deadzone() -> f32 {
    1.0
}

fn is_default_outer_deadzone(v: &f32) -> bool {
    *v == 1.0
}

fn is_default_filtering(v: &f32) -> bool {
    *v == 0.0
}

impl Default for StickSettings {
    fn default() -> Self {
        Self {
            deadzone: default_stick_deadzone(),
            outer_deadzone: default_outer_deadzone(),
            filtering: 0.0,
            curve: Curve::Linear,
            invert_x: false,
            invert_y: false,
            zones: Vec::new(),
        }
    }
}

impl StickSettings {
    /// Process a pair of stick axes (i16). Radial inner+outer deadzone +
    /// curve on the magnitude, direction preserved. Inversions are applied
    /// afterwards.
    pub fn process(&self, x: i16, y: i16) -> (i16, i16) {
        process_stick_ranged(
            x,
            y,
            self.deadzone,
            self.outer_deadzone,
            &self.curve,
            self.invert_x,
            self.invert_y,
        )
    }
}

/// Settings for one trigger.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TriggerSettings {
    #[serde(default = "default_trigger_deadzone")]
    pub deadzone: f32,
    /// Outer deadzone, (deadzone, 1.0]: press depth at/above it is full
    /// scale (user request 2026-12-19). Default 1.0 — no outer zone.
    #[serde(
        default = "default_outer_deadzone",
        skip_serializing_if = "is_default_outer_deadzone"
    )]
    pub outer_deadzone: f32,
    #[serde(default)]
    pub curve: Curve,
    /// Zones by trigger press depth 0.0..=1.0 (Phase 4).
    #[serde(default)]
    pub zones: Vec<AnalogZone>,
}

fn default_trigger_deadzone() -> f32 {
    0.02
}

impl Default for TriggerSettings {
    fn default() -> Self {
        Self {
            deadzone: default_trigger_deadzone(),
            outer_deadzone: default_outer_deadzone(),
            curve: Curve::Linear,
            zones: Vec::new(),
        }
    }
}

impl TriggerSettings {
    pub fn process(&self, value: u8) -> u8 {
        process_trigger_ranged(value, self.deadzone, self.outer_deadzone, &self.curve)
    }
}

/// Radial stick processing: inner deadzone on the magnitude, then the curve.
/// Input/output are i16 (-32768..=32767), direction preserved.
/// Legacy inner-only form — outer = 1.0.
pub fn process_stick(
    x: i16,
    y: i16,
    deadzone: f32,
    curve: &Curve,
    invert_x: bool,
    invert_y: bool,
) -> (i16, i16) {
    process_stick_ranged(x, y, deadzone, 1.0, curve, invert_x, invert_y)
}

/// Radial stick processing with inner AND outer deadzone (user request
/// 2026-12-19): magnitude <= inner → 0; >= outer → full scale; in between —
/// linearly stretched, then the curve. Direction preserved, radius clamped.
pub fn process_stick_ranged(
    x: i16,
    y: i16,
    inner: f32,
    outer: f32,
    curve: &Curve,
    invert_x: bool,
    invert_y: bool,
) -> (i16, i16) {
    let fx = x as f32 / 32768.0;
    let fy = y as f32 / 32768.0;
    let mag = (fx * fx + fy * fy).sqrt();
    if mag <= 1e-6 {
        return (0, 0);
    }
    let inner = inner.clamp(0.0, 0.9);
    let outer = outer.clamp(inner + 0.01, 1.0);
    if mag <= inner {
        return (0, 0);
    }
    let scaled = if mag >= outer {
        1.0
    } else {
        (mag - inner) / (outer - inner)
    };
    let curved = curve.apply_unsigned(scaled);
    let scale = curved / mag;
    let mut ox = fx * scale;
    let mut oy = fy * scale;
    if invert_x {
        ox = -ox;
    }
    if invert_y {
        oy = -oy;
    }
    // The 32768 scale preserves full single-axis deflection (32767 -> 32767),
    // but the diagonal then gives a magnitude of ~32768 — clamp the radius to 32767.
    let mut ox_i = (ox * 32768.0).round().clamp(-32768.0, 32767.0) as i16;
    let mut oy_i = (oy * 32768.0).round().clamp(-32768.0, 32767.0) as i16;
    let mag_i = (ox_i as f32).hypot(oy_i as f32);
    if mag_i > 32767.0 {
        let k = 32767.0 / mag_i;
        ox_i = (ox_i as f32 * k).round() as i16;
        oy_i = (oy_i as f32 * k).round() as i16;
    }
    (ox_i, oy_i)
}

/// Trigger processing: inner deadzone + curve. Input/output are u8 (0..=255).
/// Legacy inner-only form — outer = 1.0.
pub fn process_trigger(value: u8, deadzone: f32, curve: &Curve) -> u8 {
    process_trigger_ranged(value, deadzone, 1.0, curve)
}

/// Trigger processing with inner AND outer deadzone (user request
/// 2026-12-19): depth <= inner → 0; >= outer → 255; in between — linearly
/// stretched, then the curve.
pub fn process_trigger_ranged(value: u8, inner: f32, outer: f32, curve: &Curve) -> u8 {
    let v = value as f32 / 255.0;
    let after_dz = apply_deadzone_ranged(v, inner, outer);
    // apply_deadzone_ranged on 0..=1 yields unsigned 0..=1, the curve is unsigned.
    let curved = curve.apply_unsigned(after_dz);
    (curved * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Maximum time constant of the smooth low-pass at filtering = 1.0 (ms).
/// 150 ms is a strong but usable smoothing for aiming; the alpha is
/// dt-based, so the feel is independent of the device report rate.
pub const FILTER_TAU_MAX_MS: f32 = 150.0;

/// Per-stick filter state (user request 2026-12-19, GameSir Nexus-style
/// jitter↔smooth filtering). Pure logic; the engine owns one per stick
/// and resets them on profile switch like the other processors.
#[derive(Debug, Clone, Default)]
pub struct StickFilter {
    prev_raw_x: f32,
    prev_raw_y: f32,
    prev_smooth_x: f32,
    prev_smooth_y: f32,
    primed: bool,
}

impl StickFilter {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Filter normalized axes (-1.0..=1.0). `filtering`: >0 — EMA low-pass
    /// (smooth): out = prev + alpha*(raw - prev), alpha = 1 - exp(-dt/tau),
    /// tau = filtering * FILTER_TAU_MAX_MS; <0 — velocity emphasis (jitter):
    /// out = raw + k*(raw - prev_raw), k = -filtering (a stable FIR
    /// high-boost — changes are amplified, constant input stays exact);
    /// 0 — passthrough. The first frame primes the state with the raw value.
    pub fn apply(&mut self, x: f32, y: f32, filtering: f32, dt_ms: f32) -> (f32, f32) {
        let x = x.clamp(-1.0, 1.0);
        let y = y.clamp(-1.0, 1.0);
        let f = filtering.clamp(-1.0, 1.0);
        if !self.primed {
            self.primed = true;
            self.prev_raw_x = x;
            self.prev_raw_y = y;
            self.prev_smooth_x = x;
            self.prev_smooth_y = y;
            return (x, y);
        }
        let (ox, oy) = if f > 0.0 {
            let tau = f * FILTER_TAU_MAX_MS;
            let alpha = if dt_ms > 0.0 {
                1.0 - (-dt_ms / tau).exp()
            } else {
                0.0
            };
            (
                self.prev_smooth_x + alpha * (x - self.prev_smooth_x),
                self.prev_smooth_y + alpha * (y - self.prev_smooth_y),
            )
        } else if f < 0.0 {
            let k = -f;
            (x + k * (x - self.prev_raw_x), y + k * (y - self.prev_raw_y))
        } else {
            (x, y)
        };
        let ox = ox.clamp(-1.0, 1.0);
        let oy = oy.clamp(-1.0, 1.0);
        self.prev_raw_x = x;
        self.prev_raw_y = y;
        // The smooth state tracks the raw value while smoothing is off, so
        // re-enabling it continues from the current position (no jump).
        self.prev_smooth_x = if f > 0.0 { ox } else { x };
        self.prev_smooth_y = if f > 0.0 { oy } else { y };
        (ox, oy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn deadzone_rescales_remainder() {
        assert_eq!(apply_deadzone(0.1, 0.2), 0.0);
        assert_eq!(apply_deadzone(-0.1, 0.2), 0.0);
        assert_eq!(apply_deadzone(0.2, 0.2), 0.0);
        assert!((apply_deadzone(0.6, 0.2) - 0.5).abs() < 1e-6);
        assert!((apply_deadzone(-0.6, 0.2) + 0.5).abs() < 1e-6);
        assert_eq!(apply_deadzone(1.0, 0.2), 1.0);
        assert_eq!(apply_deadzone(0.5, 0.0), 0.5);
    }

    #[test]
    fn ranged_deadzone_inner_outer_and_full_scale() {
        // Inside the inner zone — zero; at/above the outer — full scale.
        assert_eq!(apply_deadzone_ranged(0.1, 0.2, 0.6), 0.0);
        assert_eq!(apply_deadzone_ranged(-0.2, 0.2, 0.6), 0.0);
        assert_eq!(apply_deadzone_ranged(0.6, 0.2, 0.6), 1.0);
        assert_eq!(apply_deadzone_ranged(-0.9, 0.2, 0.6), -1.0);
        // Between: linear stretch inner..outer -> 0..1.
        assert!((apply_deadzone_ranged(0.4, 0.2, 0.6) - 0.5).abs() < 1e-6);
        assert!((apply_deadzone_ranged(-0.3, 0.2, 0.6) + 0.25).abs() < 1e-6);
        // outer = 1.0 is exactly the legacy inner-only behavior.
        for v in [-1.0, -0.5, -0.1, 0.0, 0.1, 0.5, 1.0] {
            assert_eq!(apply_deadzone_ranged(v, 0.2, 1.0), apply_deadzone(v, 0.2));
        }
        // Defensive clamp: outer <= inner is lifted to inner + 0.01.
        assert_eq!(apply_deadzone_ranged(0.5, 0.2, 0.1), 1.0);
    }

    #[test]
    fn stick_ranged_reaches_full_scale_at_outer() {
        // inner 0.2, outer 0.6: a deflection above 0.6 is already full scale
        // (0.65 * 32768 truncates to an i16 slightly below 0.65, still >= 0.6).
        let x = (0.65 * 32768.0) as i16;
        let (ox, oy) = process_stick_ranged(x, 0, 0.2, 0.6, &Curve::Linear, false, false);
        assert_eq!((ox, oy), (32767, 0));
        // Halfway between inner and outer -> half scale.
        let mid = (0.4 * 32768.0) as i16;
        let (ox, _) = process_stick_ranged(mid, 0, 0.2, 0.6, &Curve::Linear, false, false);
        assert!((ox as f32 - 16384.0).abs() < 2.0, "{ox}");
        // Inside inner -> zero; direction and inversions preserved.
        let small = (0.1 * 32768.0) as i16;
        assert_eq!(
            process_stick_ranged(small, 0, 0.2, 0.6, &Curve::Linear, false, false),
            (0, 0)
        );
        let (ox, oy) = process_stick_ranged(0, x, 0.2, 0.6, &Curve::Linear, true, false);
        assert_eq!((ox, oy), (0, 32767));
        // Legacy wrapper unchanged.
        assert_eq!(
            process_stick(32767, 0, 0.0, &Curve::Linear, false, false),
            (32767, 0)
        );
    }

    #[test]
    fn trigger_ranged_reaches_full_scale_at_outer() {
        // inner 0.1, outer 0.5: depth 0.5 (~128) is already 255.
        assert_eq!(process_trigger_ranged(128, 0.1, 0.5, &Curve::Linear), 255);
        assert_eq!(process_trigger_ranged(255, 0.1, 0.5, &Curve::Linear), 255);
        // Inside inner -> 0; halfway -> ~128.
        assert_eq!(process_trigger_ranged(20, 0.1, 0.5, &Curve::Linear), 0);
        let mid = process_trigger_ranged(77, 0.1, 0.5, &Curve::Linear); // ~0.3
        assert!((mid as i32 - 128).abs() <= 2, "{mid}");
        // outer = 1.0 equals the legacy form.
        for v in [0u8, 10, 128, 200, 255] {
            assert_eq!(
                process_trigger_ranged(v, 0.1, 1.0, &Curve::Linear),
                process_trigger(v, 0.1, &Curve::Linear)
            );
        }
    }

    #[test]
    fn outer_deadzone_serde_default_and_roundtrip() {
        // Old profiles without outer_deadzone parse with the 1.0 default.
        let s: StickSettings = toml::from_str("deadzone = 0.1\n").unwrap();
        assert_eq!(s.outer_deadzone, 1.0);
        let t: TriggerSettings = toml::from_str("").unwrap();
        assert_eq!(t.outer_deadzone, 1.0);
        // The default is not serialized (profiles stay clean).
        let text = toml::to_string(&StickSettings::default()).unwrap();
        assert!(!text.contains("outer_deadzone"), "{text}");
        // A custom outer roundtrips.
        let s = StickSettings {
            outer_deadzone: 0.7,
            deadzone: 0.2,
            ..Default::default()
        };
        let back: StickSettings = toml::from_str(&toml::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
        let t = TriggerSettings {
            outer_deadzone: 0.6,
            deadzone: 0.1,
            ..Default::default()
        };
        let back: TriggerSettings = toml::from_str(&toml::to_string(&t).unwrap()).unwrap();
        assert_eq!(back, t);
        // Settings::process uses the outer zone (0.75 is above outer 0.7).
        let x = (0.75 * 32768.0) as i16;
        assert_eq!(s.process(x, 0), (32767, 0));
        assert_eq!(t.process(153), 255); // 0.6 >= outer 0.6
                                         // Filtering defaults to 0, is skipped when default, and roundtrips.
        let s0: StickSettings = toml::from_str("").unwrap();
        assert_eq!(s0.filtering, 0.0);
        assert!(!toml::to_string(&StickSettings::default())
            .unwrap()
            .contains("filtering"));
        let sf = StickSettings {
            filtering: -0.5,
            ..Default::default()
        };
        let back: StickSettings = toml::from_str(&toml::to_string(&sf).unwrap()).unwrap();
        assert_eq!(back, sf);
    }

    #[test]
    fn zone_contains_and_validation() {
        let z = AnalogZone {
            name: "walk".into(),
            min: 0.3,
            max: 0.8,
            mappings: vec!["key:KEY_W".into()],
            direction: ZoneDirection::Any,
        };
        assert!(z.validate().is_ok());
        assert!(z.contains(0.3));
        assert!(z.contains(0.79));
        assert!(!z.contains(0.8));
        assert!(!z.contains(0.2));
        let full = AnalogZone {
            name: "full".into(),
            min: 0.8,
            max: 1.0,
            mappings: vec![],
            direction: ZoneDirection::Any,
        };
        assert!(full.contains(1.0));
        let mut bad = z.clone();
        bad.mappings = vec!["key:KEY_W".into(); 4];
        assert!(bad.validate().is_err());
        let mut bad2 = z.clone();
        bad2.mappings = vec!["nope".into()];
        assert!(bad2.validate().is_err());
        let mut bad3 = z.clone();
        bad3.min = 0.9;
        assert!(bad3.validate().is_err());
    }

    #[test]
    fn zone_actions_parse_and_validate_all_button_modes() {
        // All button actions are available to zones in string form.
        for good in [
            "key:KEY_W",
            "button:A",
            "mouse:BTN_WHEEL_UP",
            "turbo:10:mouse:BTN_WHEEL_UP",
            "turbo:50:key:KEY_R",
            "toggle:button:A",
            "toggle:key:KEY_R",
            "toggle:mouse:BTN_LEFT",
            "chord:key:KEY_LEFTCTRL+key:KEY_C",
            "chord:key:KEY_A+button:B+mouse:BTN_LEFT+button:X",
            "combo:reload",
            "shift:aim",
            "radial:menu1",
            "rumble:recoil",
            "gyro_toggle",
            "gyro_on",
            "gyro_off",
        ] {
            let z = AnalogZone {
                name: "z".into(),
                min: 0.2,
                max: 0.8,
                mappings: vec![good.into()],
                direction: ZoneDirection::Any,
            };
            assert!(z.validate().is_ok(), "{good} должно быть валидно");
            assert!(parse_zone_action(good).is_some(), "{good} не разобрался");
        }
        for bad in [
            "toggle:nope",
            "toggle:key:KEY_NOPE",
            "turbo:0:key:KEY_A",
            "turbo:51:key:KEY_A",
            "turbo:10:nope:KEY_A",
            "chord:key:KEY_A",
            "chord:key:KEY_A+key:KEY_B+key:KEY_C+key:KEY_D+key:KEY_E",
            "chord:key:KEY_A+nope",
            "combo:",
            "shift:  ",
            "radial:",
            "rumble:",
            "rumble:   ",
            "gyro_togle",
            "nope",
        ] {
            let z = AnalogZone {
                name: "z".into(),
                min: 0.2,
                max: 0.8,
                mappings: vec![bad.into()],
                direction: ZoneDirection::Any,
            };
            assert!(z.validate().is_err(), "{bad} должно отклоняться");
        }
        // Parsing Turbo preserves the rate and the inner prefixed target.
        assert_eq!(
            parse_zone_action("turbo:10:mouse:BTN_WHEEL_UP"),
            Some(ZoneAction::Turbo {
                rate_hz: 10,
                target: ZoneTarget {
                    kind: "mouse",
                    code: "BTN_WHEEL_UP"
                }
            })
        );
        assert_eq!(
            parse_zone_action("toggle:button:LT"),
            Some(ZoneAction::Toggle {
                target: ZoneTarget {
                    kind: "button",
                    code: "LT"
                }
            })
        );
    }

    #[test]
    fn curve_linear_and_exponential() {
        assert_eq!(Curve::Linear.apply_signed(0.5), 0.5);
        assert_eq!(Curve::Linear.apply_signed(-0.5), -0.5);
        let exp = Curve::Exponential { exponent: 2.0 };
        assert!((exp.apply_signed(0.5) - 0.25).abs() < 1e-6);
        assert!((exp.apply_signed(-0.5) + 0.25).abs() < 1e-6);
        assert_eq!(exp.apply_signed(1.0), 1.0);
        assert_eq!(exp.apply_signed(0.0), 0.0);
    }

    #[test]
    fn curve_custom_interpolates() {
        let c = Curve::Custom {
            points: vec![(0.0, 0.0), (0.5, 0.25), (1.0, 1.0)],
        };
        assert!(c.is_valid());
        assert!((c.apply_unsigned(0.25) - 0.125).abs() < 1e-6);
        assert!((c.apply_unsigned(0.75) - 0.625).abs() < 1e-6);
        assert!(!Curve::Custom {
            points: vec![(0.0, 0.0)]
        }
        .is_valid());
        assert!(!Curve::Custom {
            points: vec![(0.0, 0.0), (0.4, 0.5), (0.3, 0.6), (1.0, 1.0)]
        }
        .is_valid());
    }

    #[test]
    fn stick_deadzone_and_direction() {
        assert_eq!(
            process_stick(1000, 0, 0.2, &Curve::Linear, false, false),
            (0, 0)
        );
        let (x, y) = process_stick(32767, 0, 0.0, &Curve::Linear, false, false);
        assert_eq!((x, y), (32767, 0));
        let (x, y) = process_stick(0, 32767, 0.0, &Curve::Linear, false, true);
        assert_eq!((x, y), (0, -32767));
        // The diagonal preserves direction: |x| == |y|.
        let (x, y) = process_stick(20000, 20000, 0.0, &Curve::Linear, false, false);
        assert_eq!(x, y);
        assert!(x > 0);
    }

    #[test]
    fn trigger_deadzone_and_curve() {
        assert_eq!(process_trigger(10, 0.1, &Curve::Linear), 0);
        assert_eq!(process_trigger(255, 0.0, &Curve::Linear), 255);
        assert_eq!(process_trigger(0, 0.0, &Curve::Linear), 0);
        let exp = Curve::Exponential { exponent: 2.0 };
        // 128/255 ~ 0.5 -> 0.25 -> ~64.
        assert_eq!(process_trigger(128, 0.0, &exp), 64);
    }

    #[test]
    fn stick_filter_passthrough_and_prime() {
        let mut f = StickFilter::default();
        assert_eq!(f.apply(0.5, -0.5, 0.0, 10.0), (0.5, -0.5));
        assert_eq!(f.apply(-0.2, 0.1, 0.0, 10.0), (-0.2, 0.1));
        // The first frame primes the state with the raw value even when
        // smoothing is on (no jump from an assumed zero).
        let mut f = StickFilter::default();
        assert_eq!(f.apply(0.5, 0.0, 1.0, 10.0), (0.5, 0.0));
    }

    #[test]
    fn stick_filter_smooth_lags_then_converges() {
        let mut f = StickFilter::default();
        f.apply(0.0, 0.0, 1.0, 10.0); // prime at zero
        let (mut x, _) = f.apply(1.0, 0.0, 1.0, 10.0);
        assert!(x > 0.0 && x < 1.0, "{x}"); // lag: not full scale yet
        let mut prev = x;
        for _ in 0..300 {
            x = f.apply(1.0, 0.0, 1.0, 10.0).0;
            assert!(x >= prev - 1e-6, "monotonic approach: {x} < {prev}");
            prev = x;
        }
        assert!((x - 1.0).abs() < 1e-3, "{x}");
        // Zero dt freezes the smooth output (no time passed).
        let frozen = f.apply(0.0, 0.0, 1.0, 0.0).0;
        assert!((frozen - x).abs() < 1e-6);
    }

    #[test]
    fn stick_filter_smooth_is_report_rate_independent() {
        // Same total time (100 ms), different frame granularity: the
        // dt-based alpha composes exactly, so the results match.
        let mut a = StickFilter::default();
        a.apply(0.0, 0.0, 0.5, 1.0);
        let mut xa = 0.0;
        for _ in 0..100 {
            xa = a.apply(1.0, 0.0, 0.5, 1.0).0;
        }
        let mut b = StickFilter::default();
        b.apply(0.0, 0.0, 0.5, 10.0);
        let mut xb = 0.0;
        for _ in 0..10 {
            xb = b.apply(1.0, 0.0, 0.5, 10.0).0;
        }
        assert!((xa - xb).abs() < 1e-3, "{xa} vs {xb}");
    }

    #[test]
    fn stick_filter_jitter_boosts_changes_not_constants() {
        let mut f = StickFilter::default();
        f.apply(0.0, 0.0, -1.0, 10.0); // prime at zero
                                       // k = 1: a 0.4 step is doubled for one frame (velocity emphasis).
        let (x, _) = f.apply(0.4, 0.0, -1.0, 10.0);
        assert!((x - 0.8).abs() < 1e-6, "{x}");
        // A constant input settles back to the exact raw value.
        let (x2, _) = f.apply(0.4, 0.0, -1.0, 10.0);
        assert!((x2 - 0.4).abs() < 1e-6, "{x2}");
        // The boost is clamped to the normalized range.
        let (x3, _) = f.apply(1.0, 0.0, -1.0, 10.0);
        assert!(x3 <= 1.0);
        // Half strength: k = 0.5.
        let mut g = StickFilter::default();
        g.apply(0.0, 0.0, -0.5, 10.0);
        let (xg, _) = g.apply(0.4, 0.0, -0.5, 10.0);
        assert!((xg - 0.6).abs() < 1e-6, "{xg}");
    }

    #[test]
    fn stick_filter_reset_and_mode_switch() {
        let mut f = StickFilter::default();
        f.apply(1.0, 1.0, 1.0, 10.0);
        f.reset();
        assert_eq!(f.apply(0.2, 0.2, 1.0, 10.0), (0.2, 0.2)); // re-prime
                                                              // Switching smoothing off tracks the raw value: re-enabling it
                                                              // continues from the current position instead of jumping.
        let mut f = StickFilter::default();
        f.apply(0.0, 0.0, 1.0, 10.0);
        f.apply(1.0, 0.0, 0.0, 10.0);
        let (x, _) = f.apply(1.0, 0.0, 1.0, 10.0);
        assert!((x - 1.0).abs() < 1e-6, "{x}");
    }

    proptest! {
        #[test]
        fn deadzone_output_in_range(v in -1.0f32..=1.0, dz in 0.0f32..=0.9) {
            let out = apply_deadzone(v, dz);
            prop_assert!((-1.0..=1.0).contains(&out));
            if v.abs() <= dz {
                prop_assert_eq!(out, 0.0);
            }
            // The sign is preserved.
            if out != 0.0 {
                prop_assert_eq!(out.signum(), v.signum());
            }
        }

        #[test]
        fn curve_output_in_range_signed(v in -1.0f32..=1.0, e in 0.5f32..=3.0) {
            let c = Curve::Exponential { exponent: e };
            let out = c.apply_signed(v);
            prop_assert!((-1.0..=1.0).contains(&out));
            prop_assert_eq!(out.signum(), v.signum());
            prop_assert!(out.abs() <= v.abs() + 1e-6 || e < 1.0);
        }

        #[test]
        fn stick_magnitude_never_exceeds_max(x in -32768i16..=32767, y in -32768i16..=32767) {
            let (ox, oy) = process_stick(x, y, 0.08, &Curve::Linear, false, false);
            let mag = ((ox as f32).hypot(oy as f32)) as i32;
            prop_assert!(mag <= 32767);
        }

        #[test]
        fn stick_ranged_magnitude_never_exceeds_max(
            x in -32768i16..=32767,
            y in -32768i16..=32767,
            inner in 0.0f32..=0.9,
            outer in 0.0f32..=1.0,
        ) {
            let (ox, oy) =
                process_stick_ranged(x, y, inner, outer, &Curve::Linear, false, false);
            let mag = ((ox as f32).hypot(oy as f32)) as i32;
            prop_assert!(mag <= 32767);
        }

        #[test]
        fn trigger_ranged_output_in_range(v in 0u8..=255, inner in 0.0f32..=0.9, outer in 0.0f32..=1.0) {
            let out = process_trigger_ranged(v, inner, outer, &Curve::Linear);
            // The outer zone can lift the output above the raw value (full
            // scale before the physical end); u8 already caps it at 255.
            if (v as f32 / 255.0) <= inner {
                prop_assert_eq!(out, 0);
            }
        }

        #[test]
        fn stick_filter_output_in_range(
            x in -1.0f32..=1.0,
            y in -1.0f32..=1.0,
            filtering in -1.0f32..=1.0,
            dt_ms in 0.0f32..=100.0,
        ) {
            let mut f = StickFilter::default();
            f.apply(0.0, 0.0, filtering, dt_ms);
            let (ox, oy) = f.apply(x, y, filtering, dt_ms);
            prop_assert!((-1.0..=1.0).contains(&ox));
            prop_assert!((-1.0..=1.0).contains(&oy));
            // Passthrough is exact.
            let mut g = StickFilter::default();
            g.apply(x, y, 0.0, dt_ms);
            prop_assert_eq!(g.apply(x, y, 0.0, dt_ms), (x, y));
        }

        #[test]
        fn trigger_output_in_range(v in 0u8..=255) {
            let out = process_trigger(v, 0.02, &Curve::Linear);
            prop_assert!(out <= v);
        }
    }
}
