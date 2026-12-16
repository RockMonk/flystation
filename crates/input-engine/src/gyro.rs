//! Gyroscope: gyro→mouse/stick, flick stick, virtual gyro. Implementation — Phase 4.
//!
//! Pure math without I/O. The gyro input is [pitch, yaw, roll] in °/s,
//! as in `flydigi_proto::parse_gyro`. Frame time is passed explicitly
//! (`dt_ms`), so tests are deterministic.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum GyroTarget {
    #[default]
    Mouse,
    Stick,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlickStickSettings {
    #[serde(default)]
    pub enabled: bool,
    /// Angular velocity threshold, in °/s.
    #[serde(default = "default_flick_threshold")]
    pub threshold_dps: f32,
    #[serde(default = "default_flick_duration")]
    pub duration_ms: u64,
    #[serde(default = "default_flick_cooldown")]
    pub cooldown_ms: u64,
    /// Virtual stick deflection magnitude, 0.0..=1.0.
    #[serde(default = "default_flick_magnitude")]
    pub magnitude: f32,
}

fn default_flick_threshold() -> f32 {
    300.0
}
fn default_flick_duration() -> u64 {
    120
}
fn default_flick_cooldown() -> u64 {
    250
}
fn default_flick_magnitude() -> f32 {
    1.0
}

impl Default for FlickStickSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            threshold_dps: default_flick_threshold(),
            duration_ms: default_flick_duration(),
            cooldown_ms: default_flick_cooldown(),
            magnitude: default_flick_magnitude(),
        }
    }
}

impl FlickStickSettings {
    pub fn is_valid(&self) -> bool {
        (10.0..=5000.0).contains(&self.threshold_dps)
            && self.duration_ms <= 5000
            && self.cooldown_ms <= 10000
            && (0.0..=1.0).contains(&self.magnitude)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum VirtualGyroSource {
    LeftStick,
    #[default]
    RightStick,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VirtualGyroSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub source: VirtualGyroSource,
    /// Angular velocity at full stick deflection, in °/s.
    #[serde(default = "default_virtual_scale")]
    pub scale_dps: f32,
    #[serde(default)]
    pub invert_x: bool,
    #[serde(default)]
    pub invert_y: bool,
}

fn default_virtual_scale() -> f32 {
    400.0
}

impl Default for VirtualGyroSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            source: VirtualGyroSource::RightStick,
            scale_dps: default_virtual_scale(),
            invert_x: false,
            invert_y: false,
        }
    }
}

impl VirtualGyroSettings {
    pub fn is_valid(&self) -> bool {
        (1.0..=5000.0).contains(&self.scale_dps)
    }
}

/// Gyro activation mode: always, while a button is held, or toggled by a press.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum GyroActivationMode {
    /// Always active (the activation button is ignored).
    Always,
    /// Active while the button is held (the default; activation_invert inverts this).
    #[default]
    Hold,
    /// Turn on/off by pressing the activation button.
    Toggle,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GyroSettings {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub target: GyroTarget,
    /// For mouse — counts per degree of rotation; for stick — a multiplier.
    #[serde(default = "default_sensitivity")]
    pub sensitivity_x: f32,
    #[serde(default = "default_sensitivity")]
    pub sensitivity_y: f32,
    /// Angular velocity deadzone, in °/s per axis.
    #[serde(default = "default_gyro_deadzone")]
    pub deadzone_dps: f32,
    /// Smoothing 0.0..=0.95: 0 — no smoothing, higher — smoother.
    #[serde(default = "default_smoothing")]
    pub smoothing: f32,
    #[serde(default)]
    pub invert_x: bool,
    #[serde(default)]
    pub invert_y: bool,
    /// Invert roll (the third gyro axis) in the output gyro.
    #[serde(default)]
    pub invert_z: bool,
    /// Activation button (a name from ALL_BUTTONS); None — gyro is always active.
    #[serde(default)]
    pub activation_button: Option<String>,
    /// true — gyro is active while the button is NOT pressed.
    #[serde(default)]
    pub activation_invert: bool,
    /// Activation mode: always / while held / toggle on press.
    #[serde(default)]
    pub activation_mode: GyroActivationMode,
    /// Angular velocity that produces full virtual stick deflection, in °/s.
    #[serde(default = "default_stick_full_scale")]
    pub stick_full_scale_dps: f32,
    #[serde(default)]
    pub flick: FlickStickSettings,
    #[serde(default)]
    pub virtual_gyro: VirtualGyroSettings,
}

fn default_sensitivity() -> f32 {
    2.0
}
fn default_gyro_deadzone() -> f32 {
    3.0
}
fn default_smoothing() -> f32 {
    0.35
}
fn default_stick_full_scale() -> f32 {
    600.0
}

impl Default for GyroSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            target: GyroTarget::Mouse,
            sensitivity_x: default_sensitivity(),
            sensitivity_y: default_sensitivity(),
            deadzone_dps: default_gyro_deadzone(),
            smoothing: default_smoothing(),
            invert_x: false,
            invert_y: false,
            invert_z: false,
            activation_button: None,
            activation_invert: false,
            activation_mode: GyroActivationMode::default(),
            stick_full_scale_dps: default_stick_full_scale(),
            flick: FlickStickSettings::default(),
            virtual_gyro: VirtualGyroSettings::default(),
        }
    }
}

impl GyroSettings {
    pub fn is_valid(&self) -> bool {
        (0.0..=100.0).contains(&self.sensitivity_x)
            && (0.0..=100.0).contains(&self.sensitivity_y)
            && (0.0..=200.0).contains(&self.deadzone_dps)
            && (0.0..=0.95).contains(&self.smoothing)
            && (10.0..=5000.0).contains(&self.stick_full_scale_dps)
            && self.flick.is_valid()
            && self.virtual_gyro.is_valid()
            && match &self.activation_button {
                None => true,
                Some(name) => crate::engine::parse_button(name).is_some(),
            }
    }
}

/// Sanitize a single gyro input: non-finite → 0, finite values clamped to ±5000 °/s
/// (physically achievable values are an order of magnitude lower; the limit exists
/// so `sx*sx` and counts do not go to Inf on corrupted input). Audit 2026-12-10:
/// a single NaN frame poisoned the smoothed state forever.
fn sanitize_axis(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(-5000.0, 5000.0)
    } else {
        0.0
    }
}

fn apply_deadzone(value: f32, deadzone: f32) -> f32 {
    let a = value.abs();
    if a <= deadzone {
        0.0
    } else {
        value.signum() * (a - deadzone)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GyroOutput {
    pub mouse_dx: i32,
    pub mouse_dy: i32,
    /// Virtual stick deflection (gyro→stick or flick), if any.
    pub stick: Option<(i16, i16)>,
    pub flick_active: bool,
}

#[derive(Debug, Default)]
pub struct GyroProcessor {
    smoothed_pitch: f32,
    smoothed_yaw: f32,
    remainder_x: f32,
    remainder_y: f32,
    flick_until_ms: u64,
    flick_cooldown_until_ms: u64,
    flick_dir: (f32, f32),
}

impl GyroProcessor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// `active` is decided by the caller: activation_button/invert AND the allowed
    /// enabled (the GyroOn/Off master switch on top of the profile) — this way
    /// the engine does not clone the settings on every frame (audit 2026-12-13,
    /// P2-2). `dt_ms` is the fractional frame dt in ms (the daemon computes it via Instant).
    pub fn process(
        &mut self,
        settings: &GyroSettings,
        gyro: [f32; 3],
        dt_ms: f32,
        now_ms: u64,
        active: bool,
    ) -> GyroOutput {
        let mut out = GyroOutput::default();
        if !active {
            self.smoothed_pitch = 0.0;
            self.smoothed_yaw = 0.0;
            self.remainder_x = 0.0;
            self.remainder_y = 0.0;
            return out;
        }
        let dt_s = dt_ms.clamp(0.0, 100.0) / 1000.0;
        // Safety net against an already-poisoned state (e.g. a frame before sanitization):
        // non-finite smoothed/remainder is reset instead of living forever.
        if !self.smoothed_pitch.is_finite() {
            self.smoothed_pitch = 0.0;
        }
        if !self.smoothed_yaw.is_finite() {
            self.smoothed_yaw = 0.0;
        }
        if !self.remainder_x.is_finite() {
            self.remainder_x = 0.0;
        }
        if !self.remainder_y.is_finite() {
            self.remainder_y = 0.0;
        }
        let pitch = apply_deadzone(sanitize_axis(gyro[0]), settings.deadzone_dps);
        let yaw = apply_deadzone(sanitize_axis(gyro[1]), settings.deadzone_dps);
        let alpha = 1.0 - settings.smoothing.clamp(0.0, 0.95);
        self.smoothed_pitch += (pitch - self.smoothed_pitch) * alpha;
        self.smoothed_yaw += (yaw - self.smoothed_yaw) * alpha;
        let mut sx = self.smoothed_yaw;
        let mut sy = self.smoothed_pitch;
        if settings.invert_x {
            sx = -sx;
        }
        if settings.invert_y {
            sy = -sy;
        }
        // Flick stick: a sharp turn gives full stick deflection
        // in the turn direction for duration_ms, with a cooldown against spam.
        if settings.flick.enabled {
            let mag = (sx * sx + sy * sy).sqrt();
            if mag >= settings.flick.threshold_dps
                && now_ms >= self.flick_cooldown_until_ms
                && now_ms >= self.flick_until_ms
            {
                self.flick_dir = (sx / mag, sy / mag);
                self.flick_until_ms = now_ms.saturating_add(settings.flick.duration_ms);
                self.flick_cooldown_until_ms = self
                    .flick_until_ms
                    .saturating_add(settings.flick.cooldown_ms);
            }
            if now_ms < self.flick_until_ms {
                let m = settings.flick.magnitude.clamp(0.0, 1.0) * 32767.0;
                out.stick = Some((
                    (self.flick_dir.0 * m).round() as i16,
                    (self.flick_dir.1 * m).round() as i16,
                ));
                out.flick_active = true;
                return out;
            }
        }
        match settings.target {
            GyroTarget::Mouse => {
                // Non-finite counts (e.g. sensitivity=Inf in a hand-written profile)
                // must not poison the remainder: such a frame yields 0 counts.
                let counts_x = sx * dt_s * settings.sensitivity_x + self.remainder_x;
                let counts_y = sy * dt_s * settings.sensitivity_y + self.remainder_y;
                let counts_x = if counts_x.is_finite() { counts_x } else { 0.0 };
                let counts_y = if counts_y.is_finite() { counts_y } else { 0.0 };
                out.mouse_dx = counts_x.trunc() as i32;
                out.mouse_dy = counts_y.trunc() as i32;
                self.remainder_x = counts_x - out.mouse_dx as f32;
                self.remainder_y = counts_y - out.mouse_dy as f32;
            }
            GyroTarget::Stick => {
                let full = settings.stick_full_scale_dps.max(1.0);
                let x = (sx / full * settings.sensitivity_x).clamp(-1.0, 1.0);
                let y = (sy / full * settings.sensitivity_y).clamp(-1.0, 1.0);
                out.stick = Some(((x * 32767.0).round() as i16, (y * 32767.0).round() as i16));
            }
        }
        out
    }
}

/// Virtual gyro from stick deflection: [pitch, yaw, roll] in °/s.
/// Needed by games that expect gyro when the source is a stick (and for p4-6).
pub fn virtual_gyro(
    settings: &VirtualGyroSettings,
    lx: i16,
    ly: i16,
    rx: i16,
    ry: i16,
) -> [f32; 3] {
    if !settings.enabled {
        return [0.0; 3];
    }
    let (x, y) = match settings.source {
        VirtualGyroSource::LeftStick => (lx, ly),
        VirtualGyroSource::RightStick => (rx, ry),
    };
    let mut yaw = (x as f32 / 32768.0) * settings.scale_dps;
    let mut pitch = (-(y as f32) / 32768.0) * settings.scale_dps;
    if settings.invert_x {
        yaw = -yaw;
    }
    if settings.invert_y {
        pitch = -pitch;
    }
    [pitch, yaw, 0.0]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mouse_settings() -> GyroSettings {
        GyroSettings {
            enabled: true,
            smoothing: 0.0,
            deadzone_dps: 0.0,
            ..GyroSettings::default()
        }
    }

    #[test]
    fn deadzone_suppresses_small_rotation() {
        let s = GyroSettings {
            enabled: true,
            smoothing: 0.0,
            ..GyroSettings::default()
        };
        let mut p = GyroProcessor::new();
        let out = p.process(&s, [2.0, -2.0, 0.0], 16.0, 0, true);
        assert_eq!(out.mouse_dx, 0);
        assert_eq!(out.mouse_dy, 0);
    }

    #[test]
    fn mouse_accumulates_subpixel_remainder() {
        let s = mouse_settings();
        let mut p = GyroProcessor::new();
        // 10 °/s yaw * 0.016 s * 2 counts/° = 0.32 counts per frame:
        // an integer displacement appears only on the 4th frame.
        let mut total = 0;
        for frame in 0..4 {
            total += p
                .process(&s, [0.0, 10.0, 0.0], 16.0, frame * 16, true)
                .mouse_dx;
        }
        assert_eq!(total, 1);
    }

    #[test]
    fn stick_target_maps_and_clamps() {
        let mut s = mouse_settings();
        s.target = GyroTarget::Stick;
        s.stick_full_scale_dps = 600.0;
        let mut p = GyroProcessor::new();
        let out = p.process(&s, [0.0, 300.0, 0.0], 16.0, 0, true);
        // 300/600 * sensitivity 2.0 = 1.0 — full deflection.
        assert_eq!(out.stick, Some((32767, 0)));
        let out = p.process(&s, [0.0, 150.0, 0.0], 16.0, 16, true);
        assert_eq!(out.stick, Some((16384, 0)));
    }

    #[test]
    fn flick_triggers_on_fast_rotation_and_expires() {
        let mut s = mouse_settings();
        s.flick = FlickStickSettings {
            enabled: true,
            threshold_dps: 300.0,
            duration_ms: 120,
            cooldown_ms: 250,
            magnitude: 1.0,
        };
        let mut p = GyroProcessor::new();
        let out = p.process(&s, [0.0, 400.0, 0.0], 16.0, 0, true);
        assert!(out.flick_active);
        assert_eq!(out.stick, Some((32767, 0)));
        let out = p.process(&s, [0.0, 0.0, 0.0], 16.0, 100, true);
        assert!(out.flick_active);
        let out = p.process(&s, [0.0, 0.0, 0.0], 16.0, 121, true);
        assert!(!out.flick_active);
    }

    #[test]
    fn inactive_or_disabled_gives_no_output() {
        let s = mouse_settings();
        let mut p = GyroProcessor::new();
        let out = p.process(&s, [0.0, 500.0, 0.0], 16.0, 0, false);
        assert_eq!(out, GyroOutput::default());
    }

    #[test]
    fn virtual_gyro_from_right_stick() {
        let v = VirtualGyroSettings {
            enabled: true,
            scale_dps: 400.0,
            ..VirtualGyroSettings::default()
        };
        let g = virtual_gyro(&v, 0, 0, 32767, 0);
        assert!((g[1] - 400.0).abs() < 1.0);
        assert_eq!(g[0], 0.0);
        let off = VirtualGyroSettings::default();
        assert_eq!(virtual_gyro(&off, 0, 0, 32767, 0), [0.0; 3]);
    }

    #[test]
    fn nan_and_inf_frames_do_not_poison_processor() {
        // Audit 2026-12-10: a NaN frame poisoned smoothed forever, Inf produced
        // dx=i32::MAX. After a corrupted frame, valid input must work.
        let s = mouse_settings();
        let mut p = GyroProcessor::new();
        let out = p.process(&s, [f32::NAN, f32::NAN, 0.0], 16.0, 0, true);
        assert_eq!(out.mouse_dx, 0);
        assert_eq!(out.mouse_dy, 0);
        let out = p.process(&s, [0.0, f32::INFINITY, 0.0], 16.0, 16, true);
        assert!(out.mouse_dx.abs() < 10_000);
        // A valid frame after the corrupted ones moves the mouse again and does not stick in NaN.
        let mut total = 0;
        for frame in 0..4 {
            total += p
                .process(&s, [0.0, 10.0, 0.0], 16.0, 32 + frame * 16, true)
                .mouse_dx;
        }
        assert_eq!(total, 1);
    }

    #[test]
    fn settings_validation() {
        assert!(mouse_settings().is_valid());
        let mut bad = mouse_settings();
        bad.smoothing = 1.5;
        assert!(!bad.is_valid());
        let mut bad = mouse_settings();
        bad.activation_button = Some("NOPE".into());
        assert!(!bad.is_valid());
        let mut ok = mouse_settings();
        ok.activation_button = Some("LT".into());
        assert!(ok.is_valid());
    }
}
