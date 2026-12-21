//! Gyroscope: gyro→mouse/stick, flick stick, virtual gyro. Implementation — Phase 4.
//!
//! Pure math without I/O. The gyro input is [pitch, yaw, roll] in °/s,
//! as in `flydigi_proto::parse_gyro`. Frame time is passed explicitly
//! (`dt_ms`), so tests are deterministic.

use serde::{Deserialize, Serialize};

use crate::analog::StickFilter;
use crate::stick_mouse::StickSide;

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

/// How gyro→stick combines with the physical stick it targets:
/// replace it outright (the historical behavior) or add a deflection
/// on top of the physical stick (fine aim on top of manual input).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum GyroStickMerge {
    #[default]
    Replace,
    Add,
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
    /// Which stick gyro→stick (and flick stick) drives. Default right —
    /// the historical behavior.
    #[serde(default)]
    pub stick_side: StickSide,
    /// Replace the target stick or add the gyro deflection on top of the
    /// physical stick. Default replace (historical behavior).
    #[serde(default)]
    pub stick_merge: GyroStickMerge,
    /// dt-based jitter↔smooth filter for the gyro→stick deflection,
    /// -1.0..=1.0, same semantics as the per-stick filtering (user request
    /// 2026-12-20): >0 low-pass (suppresses micro-movement noise), <0
    /// velocity emphasis. Unlike `smoothing` (per-frame), this stage is
    /// dt-based, so the feel is independent of the report rate.
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub stick_filter: f32,
    /// Deadzone in normalized deflection space, 0.0..=0.3: deflections
    /// below it produce no stick output. Subtractive (like `deadzone_dps`
    /// but after scaling), so it trims micro-motion around the center
    /// without reducing sensitivity above it.
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub stick_deadzone: f32,
    /// Response-curve exponent for the scaled deflection, 0.3..=3.0:
    /// sign(v)·|v|^exp. Below 1 boosts small movements (finer aim without
    /// saturating full scale earlier); above 1 softens small movements.
    #[serde(
        default = "default_stick_curve",
        skip_serializing_if = "is_default_stick_curve"
    )]
    pub stick_curve: f32,
    /// Game-channel compensation (user request 2026-12-20): the game's own
    /// stick deadzone, 0.0..=0.5. The final gyro→stick deflection is offset
    /// additively so the game's deadzone subtracts back out, restoring a 1:1
    /// velocity mapping for small movements that the game would otherwise
    /// swallow. 0 — no compensation (historical behavior). When using this,
    /// keep `stick_deadzone` at 0 (they trim/offset in opposite directions).
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub game_deadzone: f32,
    /// Game-channel compensation: the exponent of the game's stick response
    /// curve, 1.0..=3.0. We pre-apply the inverse (|d|^(1/p)) so the game's
    /// curve composes back to linear. 1 — linear game (no compensation).
    #[serde(default = "default_game_curve", skip_serializing_if = "is_one_f32")]
    pub game_curve: f32,
    /// Small-movement precision for gyro→stick (user request 2026-12-21,
    /// full-range redesign after owner feedback 2026-12-21), 0.0..=1.0.
    /// The sensor quantizes pitch/yaw to ~2.2 °/s per LSB and the hard input
    /// deadzone (`deadzone_dps`, default 3 °/s) sits ABOVE that step, so the
    /// finest real motion is zeroed before `stick_curve` can boost it.
    /// precision > 0 acts on the whole chain so the effect stays perceptible
    /// across the ENTIRE 0..1 slider range (the first revision only lowered
    /// the gate by up to 50% and saturated perceptually above ~0.1):
    ///   1. the effective input deadzone drops by up to 90% and its hard gate
    ///      becomes a wide soft-knee ramp (small rates fade in continuously);
    ///   2. a micro-gain boosts SMALL deflections (≤0.04) by up to 4× at 1.0,
    ///      fading smoothly to unity by 0.12 — large motions are untouched;
    ///   3. the deflection deadzone `stick_deadzone` is lowered by up to 90%.
    ///
    /// The front EMA then averages the zero-mean rest noise. 0 — historical
    /// hard deadzone (exact). Stick target only; the mouse path is unaffected.
    /// Trade-off: more rest noise at high values (averaged by smoothing /
    /// the jitter filter); lower `deadzone_dps` alongside for the finest aim.
    #[serde(default, skip_serializing_if = "is_zero_f32")]
    pub stick_precision: f32,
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

fn default_stick_curve() -> f32 {
    1.0
}

fn default_game_curve() -> f32 {
    1.0
}

fn is_zero_f32(v: &f32) -> bool {
    *v == 0.0
}

fn is_one_f32(v: &f32) -> bool {
    *v == 1.0
}

fn is_default_stick_curve(v: &f32) -> bool {
    *v == 1.0
}

/// Reference frame time for the dt-based front smoothing (variant 2). The
/// old per-frame EMA is reproduced exactly at this dt (1000 Hz — the rate
/// the daemon's fractional-dt path was designed for); at lower report rates
/// the same continuous time-constant is kept, so the feel is rate-independent.
const SMOOTHING_REF_DT_MS: f32 = 1.0;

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
            stick_side: StickSide::default(),
            stick_merge: GyroStickMerge::default(),
            stick_filter: 0.0,
            stick_deadzone: 0.0,
            stick_curve: default_stick_curve(),
            game_deadzone: 0.0,
            game_curve: default_game_curve(),
            stick_precision: 0.0,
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
            && (-1.0..=1.0).contains(&self.stick_filter)
            && (0.0..=0.3).contains(&self.stick_deadzone)
            && (0.3..=3.0).contains(&self.stick_curve)
            && (0.0..=0.5).contains(&self.game_deadzone)
            && (1.0..=3.0).contains(&self.game_curve)
            && (0.0..=1.0).contains(&self.stick_precision)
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

/// Soft-knee deadzone for the gyro→stick precision stage (user request
/// 2026-12-21). Unlike the hard subtractive gate, the transition is a smooth
/// quadratic ramp over a knee of width `knee` centered on `deadzone`: below
/// `deadzone - knee/2` the output is 0, above `deadzone + knee/2` it equals the
/// historical `value - deadzone`, and in between it fades in continuously
/// (value and slope match at both edges). This lets small rates just under the
/// threshold contribute a little instead of being zeroed all-or-nothing.
/// `knee <= 0` reproduces the hard deadzone exactly. Non-finite input → 0.
fn soft_deadzone(value: f32, deadzone: f32, knee: f32) -> f32 {
    if !value.is_finite() {
        return 0.0;
    }
    if knee <= 0.0 {
        return apply_deadzone(value, deadzone);
    }
    let a = value.abs();
    let lo = (deadzone - knee * 0.5).max(0.0);
    let hi = deadzone + knee * 0.5;
    if a <= lo {
        0.0
    } else if a >= hi {
        value.signum() * (a - deadzone)
    } else {
        let t = a - lo;
        value.signum() * (t * t) / (2.0 * knee)
    }
}

/// Precision micro-gain (owner feedback 2026-12-21): lowering the input gate
/// alone saturates perceptually above precision ≈ 0.1 — once a rate passes the
/// knee, the only remaining effect is the linear deadzone reduction, which the
/// game's response curve compresses into invisibility. The micro-gain boosts
/// SMALL deflections (|d| ≤ 0.04) by up to 4× at precision = 1, fading smoothly
/// (smoothstep, value and slope continuous) to unity by |d| = 0.12, so the whole
/// 0..1 slider range stays perceptible while large motions are untouched.
/// Applied in deflection space after `stick_curve`, before the jitter filter.
/// precision = 0 or a non-finite deflection is the identity.
fn precision_micro_gain(d: f32, precision: f32) -> f32 {
    const LO: f32 = 0.04;
    const HI: f32 = 0.12;
    if precision <= 0.0 || !d.is_finite() {
        return d;
    }
    let a = d.abs();
    if a >= HI {
        return d;
    }
    let boost = 1.0 + 3.0 * precision;
    let gain = if a <= LO {
        boost
    } else {
        let t = (a - LO) / (HI - LO);
        let s = t * t * (3.0 - 2.0 * t);
        boost + (1.0 - boost) * s
    };
    d * gain
}

/// Sign-preserving response curve: sign(v)·|v|^exponent. Exponent 1.0 is
/// the identity; the caller clamps the exponent to the valid range, and a
/// non-finite scaled value (corrupted profile) degrades to 0 instead of
/// poisoning the output.
fn curve_axis(value: f32, exponent: f32) -> f32 {
    if !value.is_finite() {
        return 0.0;
    }
    value.signum() * value.abs().powf(exponent)
}

/// Inverse of the game's stick processing (variant 1, user request
/// 2026-12-20). A game typically subtracts a deadzone `dz`, rescales
/// [dz,1]→[0,1] and applies a response curve `^p`, so a small intended
/// deflection is swallowed or slowed. To make the effective in-game
/// deflection equal our intended `d`, we send
///   g = sign(d)·(dz + (1-dz)·|d|^(1/p)).
/// At d=0 the output is exactly 0 — no rest drift (f32::signum(0) is +1, so
/// without this guard the dz offset would leak into a centered stick).
/// dz=0, p=1 is the identity. The caller clamps dz/p to their valid ranges;
/// a non-finite d degrades to 0 instead of poisoning the output.
fn compensate_game_channel(d: f32, dz: f32, p: f32) -> f32 {
    if d == 0.0 || !d.is_finite() {
        return 0.0;
    }
    let inv = d.abs().powf(1.0 / p);
    let g = dz + (1.0 - dz) * inv;
    d.signum() * g.clamp(0.0, 1.0)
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
    /// dt-based jitter↔smooth stage for the gyro→stick deflection.
    stick_filter_state: StickFilter,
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
            // A stale primed filter would drag the stick from the pre-off
            // position on reactivation; re-prime on the next active frame.
            self.stick_filter_state.reset();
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
        let precision = settings.stick_precision.clamp(0.0, 1.0);
        // Small-movement precision (user request 2026-12-21, full-range
        // redesign after owner feedback: the first revision saturated above
        // ~0.1). Stick target only: lower the effective input deadzone by up
        // to 90% and widen the soft knee to a full deadzone width, so the
        // finest sensor steps (~2.2 °/s) pass almost un-gated at 1.0 instead of
        // being hard-gated by `deadzone_dps` (default 3 °/s, above one LSB).
        // The micro-gain below then boosts the small deflections across the
        // whole slider range, and the front EMA averages the zero-mean rest
        // noise. precision=0 or the mouse target → knee=0 → the historical
        // hard deadzone, exactly.
        let (dz, knee) = if settings.target == GyroTarget::Stick && precision > 0.0 {
            (
                settings.deadzone_dps * (1.0 - 0.9 * precision),
                settings.deadzone_dps * precision,
            )
        } else {
            (settings.deadzone_dps, 0.0)
        };
        let pitch = soft_deadzone(sanitize_axis(gyro[0]), dz, knee);
        let yaw = soft_deadzone(sanitize_axis(gyro[1]), dz, knee);
        // dt-based front smoothing (variant 2, user request 2026-12-20): the
        // old per-frame EMA `smoothed += (raw-smoothed)*(1-smoothing)` felt
        // different at every report rate (100/200/1000 Hz). It is now a
        // continuous-time filter anchored at SMOOTHING_REF_DT_MS: alpha =
        // 1 - smoothing^(dt/REF). At dt=REF this reproduces the old per-frame
        // alpha exactly; at lower rates the same time-constant is kept (a
        // snappier per-frame alpha, never more lag than before). smoothing=0
        // → alpha=1 (instant passthrough, unchanged); dt=0 → alpha=0.
        let smooth = settings.smoothing.clamp(0.0, 0.95);
        let alpha = if dt_ms > 0.0 {
            1.0 - smooth.powf(dt_ms / SMOOTHING_REF_DT_MS)
        } else {
            0.0
        };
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
                // Fine-tuning stages (user request 2026-12-20): response
                // curve (small-movement sensitivity), then the dt-based
                // jitter↔smooth filter (micro-motion noise), then a
                // deflection-space deadzone around the center. All default
                // to pass-through, preserving the historical mapping.
                let curve = settings.stick_curve.clamp(0.3, 3.0);
                let (x, y) = (curve_axis(x, curve), curve_axis(y, curve));
                // Precision micro-gain: boost small deflections across the
                // whole 0..1 precision range (large motions pass unchanged).
                let (x, y) = (
                    precision_micro_gain(x, precision),
                    precision_micro_gain(y, precision),
                );
                let (x, y) = self.stick_filter_state.apply(
                    x,
                    y,
                    settings.stick_filter.clamp(-1.0, 1.0),
                    dt_ms,
                );
                // Precision also lowers the deflection-space gate (up to 90%),
                // so a user-set stick_deadzone does not re-swallow the finest
                // steps the input stage just un-gated.
                let dz = settings.stick_deadzone.clamp(0.0, 0.3) * (1.0 - 0.9 * precision);
                let (x, y) = (apply_deadzone(x, dz), apply_deadzone(y, dz));
                // Game-channel compensation (variant 1, user request
                // 2026-12-20): the last stage models the game's own stick
                // deadzone + response curve and applies their inverse, so the
                // effective in-game deflection matches our intended value.
                // Defaults (game_deadzone=0, game_curve=1) are the identity —
                // the historical mapping is preserved.
                let gdz = settings.game_deadzone.clamp(0.0, 0.5);
                let gp = settings.game_curve.clamp(1.0, 3.0);
                let (x, y) = (
                    compensate_game_channel(x, gdz, gp),
                    compensate_game_channel(y, gdz, gp),
                );
                out.stick = Some((
                    (x.clamp(-1.0, 1.0) * 32767.0).round() as i16,
                    (y.clamp(-1.0, 1.0) * 32767.0).round() as i16,
                ));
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
    fn stick_curve_below_one_boosts_small_deflections() {
        let mut s = mouse_settings();
        s.target = GyroTarget::Stick;
        s.stick_full_scale_dps = 600.0;
        s.stick_curve = 0.5;
        let mut p = GyroProcessor::new();
        // 37.5/600 * 2.0 = 0.125 deflection; sqrt curve -> ~0.354.
        let out = p.process(&s, [0.0, 37.5, 0.0], 16.0, 0, true);
        let (x, _) = out.stick.unwrap();
        assert!((x - 11585).abs() <= 2, "x={x}");
        assert!(x > 8192, "curve must amplify the small deflection: x={x}");
    }

    #[test]
    fn stick_deflection_deadzone_suppresses_micro_motion() {
        let mut s = mouse_settings();
        s.target = GyroTarget::Stick;
        s.stick_full_scale_dps = 600.0;
        s.stick_deadzone = 0.2;
        let mut p = GyroProcessor::new();
        // 30/600*2 = 0.1 < 0.2 deadzone -> nothing.
        let out = p.process(&s, [0.0, 30.0, 0.0], 16.0, 0, true);
        assert_eq!(out.stick, Some((0, 0)));
        // 150/600*2 = 0.5; minus deadzone = 0.3 -> 9830.
        let out = p.process(&s, [0.0, 150.0, 0.0], 16.0, 16, true);
        let (x, _) = out.stick.unwrap();
        assert!((x - 9830).abs() <= 2, "x={x}");
    }

    #[test]
    fn stick_filter_smooth_is_dt_based_and_converges() {
        let mut s = mouse_settings();
        s.target = GyroTarget::Stick;
        s.stick_full_scale_dps = 600.0;
        s.stick_filter = 1.0; // tau = 150 ms
        let mut p = GyroProcessor::new();
        // Prime at rest.
        let out = p.process(&s, [0.0, 0.0, 0.0], 16.0, 0, true);
        assert_eq!(out.stick, Some((0, 0)));
        // One 16 ms frame toward full deflection: alpha = 1-exp(-16/150) ≈ 0.101.
        let out = p.process(&s, [0.0, 300.0, 0.0], 16.0, 16, true);
        let (x, _) = out.stick.unwrap();
        assert!(
            x > 0 && x < 6000,
            "first filtered frame must be partial: x={x}"
        );
        // Steady input converges to full deflection.
        let mut last = x;
        for i in 0..40 {
            let out = p.process(&s, [0.0, 300.0, 0.0], 16.0, 32 + i * 16, true);
            last = out.stick.unwrap().0;
        }
        assert!(last > 31000, "converged near full scale: x={last}");
    }

    #[test]
    fn stick_filter_jitter_boosts_changes_not_constants() {
        let mut s = mouse_settings();
        s.target = GyroTarget::Stick;
        s.stick_full_scale_dps = 600.0;
        s.stick_filter = -1.0;
        let mut p = GyroProcessor::new();
        let _ = p.process(&s, [0.0, 0.0, 0.0], 16.0, 0, true); // prime
                                                               // 75/600*2 = 0.25 raw; jitter adds the change: 0.25 + (0.25-0) = 0.5.
        let out = p.process(&s, [0.0, 75.0, 0.0], 16.0, 16, true);
        let (x, _) = out.stick.unwrap();
        assert!((x - 16384).abs() <= 2, "x={x}");
        // Constant input stays at the raw value (no runaway).
        let out = p.process(&s, [0.0, 75.0, 0.0], 16.0, 32, true);
        let (x, _) = out.stick.unwrap();
        assert!((x - 8192).abs() <= 2, "x={x}");
    }

    #[test]
    fn stick_filter_reprimed_after_inactive() {
        let mut s = mouse_settings();
        s.target = GyroTarget::Stick;
        s.stick_full_scale_dps = 600.0;
        s.stick_filter = 1.0;
        let mut p = GyroProcessor::new();
        let _ = p.process(&s, [0.0, 300.0, 0.0], 16.0, 0, true);
        let _ = p.process(&s, [0.0, 300.0, 0.0], 16.0, 16, false); // off: state reset
                                                                   // First active frame re-primes with the raw value instead of
                                                                   // smoothing from the stale pre-off state.
        let out = p.process(&s, [0.0, 300.0, 0.0], 16.0, 32, true);
        assert_eq!(out.stick, Some((32767, 0)));
    }

    #[test]
    fn old_toml_without_stick_fields_uses_historical_defaults() {
        let s: GyroSettings = toml::from_str("enabled = true\n").unwrap();
        assert_eq!(s.stick_side, StickSide::Right);
        assert_eq!(s.stick_merge, GyroStickMerge::Replace);
        assert_eq!(s.stick_filter, 0.0);
        assert_eq!(s.stick_deadzone, 0.0);
        assert_eq!(s.stick_curve, 1.0);
        assert!(s.is_valid());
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
        // Stick fine-tuning ranges (user request 2026-12-20).
        let mut bad = mouse_settings();
        bad.stick_curve = 0.1;
        assert!(!bad.is_valid());
        bad = mouse_settings();
        bad.stick_deadzone = 0.5;
        assert!(!bad.is_valid());
        bad = mouse_settings();
        bad.stick_filter = 2.0;
        assert!(!bad.is_valid());
        // Game-channel compensation ranges (variant 1, user request 2026-12-20).
        let mut bad = mouse_settings();
        bad.game_deadzone = 0.6;
        assert!(!bad.is_valid());
        bad = mouse_settings();
        bad.game_curve = 0.5;
        assert!(!bad.is_valid());
        bad = mouse_settings();
        bad.game_curve = 3.5;
        assert!(!bad.is_valid());
    }

    // --- Variant 1: game-channel compensation (user request 2026-12-20) ---

    fn stick_settings() -> GyroSettings {
        let mut s = mouse_settings();
        s.target = GyroTarget::Stick;
        s.stick_full_scale_dps = 600.0;
        s
    }

    #[test]
    fn game_deadzone_offset_restores_small_deflection() {
        let mut s = stick_settings();
        s.game_deadzone = 0.15;
        let mut p = GyroProcessor::new();
        // Intended d=0.1 (yaw 30/600*2). The game's dz=0.15 would swallow it;
        // compensation sends g=0.15+0.85*0.1=0.235 so the game subtracts back
        // to 0.1. 0.235*32767 ≈ 7700, comfortably above the dz (4915).
        let out = p.process(&s, [0.0, 30.0, 0.0], 16.0, 0, true);
        let (x, _) = out.stick.unwrap();
        assert!((x - 7700).abs() <= 2, "x={x}");
        assert!(x > 4915, "must clear the game deadzone: x={x}");
    }

    #[test]
    fn game_curve_inverse_linearizes_small_deflection() {
        let mut s = stick_settings();
        s.game_curve = 2.0;
        let mut p = GyroProcessor::new();
        // Intended d=0.25 (yaw 75). Pre-apply sqrt: g=0.5 -> 16384; the game's
        // ^2 composes back to 0.25. Without compensation it would be 8192 and
        // the game would see only 0.0625.
        let out = p.process(&s, [0.0, 75.0, 0.0], 16.0, 0, true);
        let (x, _) = out.stick.unwrap();
        assert!((x - 16384).abs() <= 2, "x={x}");
        assert!(
            x > 8192,
            "inverse curve must boost the small deflection: x={x}"
        );
    }

    #[test]
    fn game_deadzone_and_curve_compose() {
        let mut s = stick_settings();
        s.game_deadzone = 0.15;
        s.game_curve = 2.0;
        let mut p = GyroProcessor::new();
        // d=0.25: g=0.15+0.85*sqrt(0.25)=0.575 -> 18840. Game: ((0.575-0.15)/0.85)^2=0.25.
        let out = p.process(&s, [0.0, 75.0, 0.0], 16.0, 0, true);
        let (x, _) = out.stick.unwrap();
        assert!((x - 18840).abs() <= 2, "x={x}");
    }

    #[test]
    fn game_compensation_no_rest_drift() {
        let mut s = stick_settings();
        s.game_deadzone = 0.3;
        s.game_curve = 2.0;
        let mut p = GyroProcessor::new();
        // Centered stick must stay exactly 0 — the dz offset must not leak
        // (signum(0)=+1 would otherwise emit 0.3*32767 at rest).
        let out = p.process(&s, [0.0, 0.0, 0.0], 16.0, 0, true);
        assert_eq!(out.stick, Some((0, 0)));
        // Below the gyro deadzone also yields exactly 0.
        s.deadzone_dps = 3.0;
        let out = p.process(&s, [0.0, 2.0, 0.0], 16.0, 16, true);
        assert_eq!(out.stick, Some((0, 0)));
    }

    #[test]
    fn game_compensation_defaults_are_identity() {
        let s = stick_settings();
        assert_eq!(s.game_deadzone, 0.0);
        assert_eq!(s.game_curve, 1.0);
        let mut p = GyroProcessor::new();
        // d=0.5 (yaw 150) passes through unchanged: 16384.
        let out = p.process(&s, [0.0, 150.0, 0.0], 16.0, 0, true);
        assert_eq!(out.stick, Some((16384, 0)));
        // Old TOML without the game fields keeps the historical mapping.
        let old: GyroSettings = toml::from_str("enabled = true\ntarget = \"stick\"\n").unwrap();
        assert_eq!(old.game_deadzone, 0.0);
        assert_eq!(old.game_curve, 1.0);
        assert!(old.is_valid());
    }

    // --- Variant 2: dt-based front smoothing (user request 2026-12-20) ---

    #[test]
    fn front_smoothing_is_rate_independent() {
        let mut s = stick_settings();
        s.smoothing = 0.5;
        // Two 1 ms frames must equal one 2 ms frame (same elapsed time → same
        // continuous-time EMA state), proving the feel no longer depends on
        // the report rate. yaw 150 → intended d=0.5.
        let mut a = GyroProcessor::new();
        let _ = a.process(&s, [0.0, 150.0, 0.0], 1.0, 0, true);
        let a2 = a
            .process(&s, [0.0, 150.0, 0.0], 1.0, 1, true)
            .stick
            .unwrap()
            .0;
        let mut b = GyroProcessor::new();
        let b1 = b
            .process(&s, [0.0, 150.0, 0.0], 2.0, 0, true)
            .stick
            .unwrap()
            .0;
        assert_eq!(a2, b1, "2×1ms ({a2}) must equal 1×2ms ({b1})");
        // alpha at dt=1 is 0.5, at dt=2 is 0.75 → both reach 0.375 deflection.
        assert!((a2 - 12288).abs() <= 2, "a2={a2}");
    }

    #[test]
    fn front_smoothing_zero_is_instant() {
        let mut s = stick_settings();
        s.smoothing = 0.0;
        let mut p = GyroProcessor::new();
        // No smoothing: the very first frame already reflects the raw input.
        let out = p.process(&s, [0.0, 150.0, 0.0], 16.0, 0, true);
        assert_eq!(out.stick, Some((16384, 0)));
    }

    #[test]
    fn front_smoothing_first_frame_is_partial() {
        let mut s = stick_settings();
        s.smoothing = 0.5;
        let mut p = GyroProcessor::new();
        // dt=1 → alpha=0.5: the first frame is half the intended deflection.
        let out = p.process(&s, [0.0, 150.0, 0.0], 1.0, 0, true);
        let (x, _) = out.stick.unwrap();
        assert!((x - 8192).abs() <= 2, "x={x}");
        assert!(x < 16384, "smoothing must lag the first frame: x={x}");
    }

    // --- Small-movement precision: soft-knee input deadzone (2026-12-21) ---

    #[test]
    fn precision_zero_is_historical_hard_deadzone() {
        let mut s = stick_settings();
        s.deadzone_dps = 3.0;
        s.stick_precision = 0.0;
        let mut p = GyroProcessor::new();
        // One sensor LSB (~2.2 °/s) is below the 3 °/s hard gate → nothing,
        // exactly as before the feature existed.
        let out = p.process(&s, [0.0, 2.2, 0.0], 16.0, 0, true);
        assert_eq!(out.stick, Some((0, 0)));
    }

    #[test]
    fn precision_recovers_finest_sensor_step() {
        let mut s = stick_settings();
        s.deadzone_dps = 3.0;
        s.stick_precision = 1.0;
        let mut p = GyroProcessor::new();
        // dz=0.3, knee=3 → knee region [0, 1.8]; 2.2 °/s passes above hi:
        // 2.2-0.3=1.9 °/s → 1.9/600*2=0.00633 deflection → micro-gain 4×
        // (below 0.04) → 0.02533*32767 ≈ 830 counts.
        let out = p.process(&s, [0.0, 2.2, 0.0], 16.0, 0, true);
        let (x, _) = out.stick.unwrap();
        assert!((x - 830).abs() <= 3, "x={x}");
        assert!(x > 0, "precision must un-gate the finest step: x={x}");
    }

    #[test]
    fn precision_more_gives_more_small_signal() {
        let base = {
            let mut s = stick_settings();
            s.deadzone_dps = 3.0;
            s
        };
        let mut prev = 0i16;
        for precision in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
            let mut s = base.clone();
            s.stick_precision = precision;
            let mut p = GyroProcessor::new();
            let (x, _) = p.process(&s, [0.0, 2.2, 0.0], 16.0, 0, true).stick.unwrap();
            assert!(x >= prev, "precision {precision}: x={x} < prev={prev}");
            prev = x;
        }
        // Full-range effect (owner feedback 2026-12-21): the top of the slider
        // must be FAR above the first visible step, not perceptually saturated.
        // Expected ladder ≈ 0, 8, 154, 435, 830 counts.
        assert!(prev > 500, "precision=1 must give a strong signal: {prev}");
    }

    #[test]
    fn precision_effect_is_strictly_monotonic_across_range() {
        let mut s = stick_settings();
        s.deadzone_dps = 3.0;
        let mut prev = -1i16;
        for step in 0..=20 {
            s.stick_precision = step as f32 / 20.0;
            let mut p = GyroProcessor::new();
            let (x, _) = p.process(&s, [0.0, 2.2, 0.0], 16.0, 0, true).stick.unwrap();
            assert!(
                x >= prev,
                "precision {}: x={x} < prev={prev}",
                s.stick_precision
            );
            prev = x;
        }
    }

    #[test]
    fn precision_rest_noise_gated_at_mid_precision() {
        let mut s = stick_settings();
        s.deadzone_dps = 3.0;
        s.stick_precision = 0.5;
        let mut p = GyroProcessor::new();
        // dz=1.65, knee=1.5 → lo=0.9; a tiny rest jitter (0.5 °/s) stays gated.
        let out = p.process(&s, [0.0, 0.5, 0.0], 16.0, 0, true);
        assert_eq!(out.stick, Some((0, 0)));
    }

    #[test]
    fn precision_full_passes_sub_lsb_noise_softly() {
        let mut s = stick_settings();
        s.deadzone_dps = 3.0;
        s.stick_precision = 1.0;
        let mut p = GyroProcessor::new();
        // Honest trade-off: at precision=1 the knee starts at 0, so sub-LSB
        // rest jitter is no longer fully gated — but the quadratic knee keeps
        // it far below the finest real step (0.5 °/s → ≈18 counts vs 830).
        let out = p.process(&s, [0.0, 0.5, 0.0], 16.0, 0, true);
        let (x, _) = out.stick.unwrap();
        assert!(x > 0 && x < 100, "x={x}");
    }

    #[test]
    fn precision_lowers_stick_deflection_deadzone() {
        let mut s = stick_settings();
        s.deadzone_dps = 3.0;
        s.stick_deadzone = 0.05;
        let mut p = GyroProcessor::new();
        // precision=0: the hard input gate zeroes the finest step anyway.
        s.stick_precision = 0.0;
        assert_eq!(
            p.process(&s, [0.0, 2.2, 0.0], 16.0, 0, true).stick,
            Some((0, 0))
        );
        // precision=1: input un-gated AND the deflection gate drops to 0.005,
        // so the boosted step (0.0253) survives it: ≈666 counts.
        s.stick_precision = 1.0;
        let mut p = GyroProcessor::new();
        let (x, _) = p.process(&s, [0.0, 2.2, 0.0], 16.0, 0, true).stick.unwrap();
        assert!(x > 500, "x={x}");
    }

    #[test]
    fn precision_micro_gain_window_and_limits() {
        // precision=0 is the identity everywhere.
        assert_eq!(precision_micro_gain(0.01, 0.0), 0.01);
        // Full boost below LO, unity above HI.
        assert!((precision_micro_gain(0.02, 1.0) - 0.08).abs() < 1e-6);
        assert_eq!(precision_micro_gain(0.12, 1.0), 0.12);
        assert_eq!(precision_micro_gain(0.5, 1.0), 0.5);
        assert_eq!(precision_micro_gain(-0.5, 1.0), -0.5);
        // Continuity at both window edges (value and slope via smoothstep).
        let lo = precision_micro_gain(0.04, 1.0);
        assert!((lo - 0.16).abs() < 1e-6, "lo={lo}");
        let hi_in = precision_micro_gain(0.1199, 1.0);
        assert!((hi_in - 0.1199).abs() < 1e-3, "hi_in={hi_in}");
        // Monotonic in precision for a small deflection.
        let mut prev = 0.0f32;
        for step in 0..=10 {
            let g = precision_micro_gain(0.01, step as f32 / 10.0);
            assert!(g >= prev);
            prev = g;
        }
        // Non-finite degrades to identity-safe 0 passthrough (no NaN poison).
        assert!(precision_micro_gain(f32::NAN, 1.0).is_nan());
    }

    #[test]
    fn precision_does_not_affect_mouse_target() {
        let mut s = mouse_settings();
        s.deadzone_dps = 3.0;
        s.stick_precision = 1.0; // mouse target: precision is ignored
        let mut p = GyroProcessor::new();
        // Hard gate still applies → sub-threshold rotation yields no counts.
        let out = p.process(&s, [0.0, 2.2, 0.0], 16.0, 0, true);
        assert_eq!(out.mouse_dx, 0);
        assert_eq!(out.mouse_dy, 0);
    }

    #[test]
    fn soft_deadzone_knee_is_continuous_and_matches_hard_edges() {
        // dz=1.5, knee=1.5 → lo=0.75, hi=2.25.
        assert_eq!(soft_deadzone(0.75, 1.5, 1.5), 0.0);
        assert_eq!(soft_deadzone(-0.75, 1.5, 1.5), 0.0);
        // At hi the quadratic equals the historical subtractive value (0.75).
        assert!((soft_deadzone(2.25, 1.5, 1.5) - 0.75).abs() < 1e-6);
        assert!((soft_deadzone(-2.25, 1.5, 1.5) + 0.75).abs() < 1e-6);
        // Above hi it is exactly the hard deadzone.
        assert!((soft_deadzone(4.0, 1.5, 1.5) - 2.5).abs() < 1e-6);
        // Mid-knee is a smooth partial value, monotonic in |value|.
        let mid = soft_deadzone(1.5, 1.5, 1.5);
        assert!(mid > 0.0 && mid < 0.75, "mid={mid}");
        assert!(soft_deadzone(1.8, 1.5, 1.5) > mid);
        // knee<=0 reproduces the hard deadzone exactly.
        assert_eq!(soft_deadzone(2.2, 3.0, 0.0), 0.0);
        assert!((soft_deadzone(4.0, 3.0, 0.0) - 1.0).abs() < 1e-6);
        // Non-finite degrades to 0.
        assert_eq!(soft_deadzone(f32::NAN, 1.5, 1.5), 0.0);
    }

    #[test]
    fn precision_validation_and_old_toml_compat() {
        let mut bad = stick_settings();
        bad.stick_precision = 1.5;
        assert!(!bad.is_valid());
        bad.stick_precision = -0.1;
        assert!(!bad.is_valid());
        bad.stick_precision = 1.0;
        assert!(bad.is_valid());
        // Old TOML without the field keeps the historical hard deadzone.
        let old: GyroSettings = toml::from_str("enabled = true\ntarget = \"stick\"\n").unwrap();
        assert_eq!(old.stick_precision, 0.0);
        assert!(old.is_valid());
    }
}
