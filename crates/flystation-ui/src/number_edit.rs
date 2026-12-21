//! Manual number entry next to sliders — a shared mechanism for all
//! pages: clicking a number opens an input field, Enter applies the value
//! clamped to the engine's limits. The slider and the field edit the same quantity;
//! which field is being edited is stored in the application state.

use crate::pages::analog::AnalogControl;
use iced::widget::text_input;

/// Which number is being edited manually.
#[derive(Debug, Clone, PartialEq)]
pub enum NumberTarget {
    ComboRepeat(usize),
    ComboStep(usize, usize),
    ComboStickX(usize, usize),
    ComboStickY(usize, usize),
    ComboTriggerValue(usize, usize),
    TurboRate,
    BindingTurboRate(usize),
    BindingWindow(usize),
    BindingLong(usize),
    ActivatorWindow,
    ActivatorLong,
    Deadzone(AnalogControl),
    /// Outer deadzone of the two-handle range slider (2026-12-19).
    OuterDeadzone(AnalogControl),
    /// Stick filtering slider (-1 jitter ..= 1 smooth).
    StickFiltering(AnalogControl),
    Exponent(AnalogControl),
    ZoneMin(AnalogControl, usize),
    ZoneMax(AnalogControl, usize),
    ZoneTurboRate(AnalogControl, usize, usize),
    GyroFullScale,
    FlickThreshold,
    FlickDuration,
    FlickCooldown,
    FlickMagnitude,
    VirtualScale,
    GyroSensX,
    GyroSensY,
    GyroDeadzone,
    GyroSmoothing,
    /// Gyro→stick fine-tuning (user request 2026-12-20).
    GyroStickFilter,
    GyroStickDeadzone,
    GyroStickCurve,
    /// Small-movement precision of gyro→stick (user request 2026-12-21).
    GyroStickPrecision,
    /// Game-channel compensation of gyro→stick (user request 2026-12-20).
    GyroGameDeadzone,
    GyroGameCurve,
    StickMouseSensX(AnalogControl),
    StickMouseSensY(AnalogControl),
    StickMouseDeadzone(AnalogControl),
    LedBrightness,
    LedSpeed,
    LedR,
    LedG,
    LedB,
    RumbleLeft,
    RumbleRight,
    RumbleLeftTrigger,
    RumbleRightTrigger,
    RumbleDuration,
    RumbleLevel,
    /// Rumble patterns: step strength (shared), duration, pause.
    RumblePatternStrength(usize),
    RumblePatternDuration(usize),
    RumblePatternPause(usize),
}

/// Manual entry buffer (empty until the first character).
#[derive(Debug, Clone)]
pub struct NumberEdit {
    pub target: NumberTarget,
    pub text: String,
}

/// Unique input field id for focusing when opened.
pub fn input_id(target: &NumberTarget) -> text_input::Id {
    let key = match target {
        NumberTarget::ComboRepeat(i) => format!("num-combo-repeat-{i}"),
        NumberTarget::ComboStep(i, j) => format!("num-combo-step-{i}-{j}"),
        NumberTarget::ComboStickX(i, j) => format!("num-combo-stick-x-{i}-{j}"),
        NumberTarget::ComboStickY(i, j) => format!("num-combo-stick-y-{i}-{j}"),
        NumberTarget::ComboTriggerValue(i, j) => format!("num-combo-trigger-{i}-{j}"),
        NumberTarget::TurboRate => "num-turbo-rate".to_string(),
        NumberTarget::BindingTurboRate(i) => format!("num-binding-turbo-rate-{i}"),
        NumberTarget::BindingWindow(i) => format!("num-binding-window-{i}"),
        NumberTarget::BindingLong(i) => format!("num-binding-long-{i}"),
        NumberTarget::ActivatorWindow => "num-activator-window".to_string(),
        NumberTarget::ActivatorLong => "num-activator-long".to_string(),
        NumberTarget::Deadzone(c) => format!("num-deadzone-{c:?}"),
        NumberTarget::OuterDeadzone(c) => format!("num-outer-deadzone-{c:?}"),
        NumberTarget::StickFiltering(c) => format!("num-stick-filtering-{c:?}"),
        NumberTarget::Exponent(c) => format!("num-exponent-{c:?}"),
        NumberTarget::ZoneMin(c, i) => format!("num-zone-min-{c:?}-{i}"),
        NumberTarget::ZoneMax(c, i) => format!("num-zone-max-{c:?}-{i}"),
        NumberTarget::ZoneTurboRate(c, i, j) => format!("num-zone-turbo-rate-{c:?}-{i}-{j}"),
        NumberTarget::GyroFullScale => "num-gyro-full-scale".to_string(),
        NumberTarget::FlickThreshold => "num-flick-threshold".to_string(),
        NumberTarget::FlickDuration => "num-flick-duration".to_string(),
        NumberTarget::FlickCooldown => "num-flick-cooldown".to_string(),
        NumberTarget::FlickMagnitude => "num-flick-magnitude".to_string(),
        NumberTarget::VirtualScale => "num-virtual-scale".to_string(),
        NumberTarget::GyroSensX => "num-gyro-sens-x".to_string(),
        NumberTarget::GyroSensY => "num-gyro-sens-y".to_string(),
        NumberTarget::GyroDeadzone => "num-gyro-deadzone".to_string(),
        NumberTarget::GyroSmoothing => "num-gyro-smoothing".to_string(),
        NumberTarget::GyroStickFilter => "num-gyro-stick-filter".to_string(),
        NumberTarget::GyroStickDeadzone => "num-gyro-stick-deadzone".to_string(),
        NumberTarget::GyroStickCurve => "num-gyro-stick-curve".to_string(),
        NumberTarget::GyroStickPrecision => "num-gyro-stick-precision".to_string(),
        NumberTarget::GyroGameDeadzone => "num-gyro-game-deadzone".to_string(),
        NumberTarget::GyroGameCurve => "num-gyro-game-curve".to_string(),
        NumberTarget::StickMouseSensX(c) => format!("num-stick-mouse-sens-x-{c:?}"),
        NumberTarget::StickMouseSensY(c) => format!("num-stick-mouse-sens-y-{c:?}"),
        NumberTarget::StickMouseDeadzone(c) => format!("num-stick-mouse-deadzone-{c:?}"),
        NumberTarget::LedBrightness => "num-led-brightness".to_string(),
        NumberTarget::LedSpeed => "num-led-speed".to_string(),
        NumberTarget::LedR => "num-led-r".to_string(),
        NumberTarget::LedG => "num-led-g".to_string(),
        NumberTarget::LedB => "num-led-b".to_string(),
        NumberTarget::RumbleLeft => "num-rumble-left".to_string(),
        NumberTarget::RumbleRight => "num-rumble-right".to_string(),
        NumberTarget::RumbleLeftTrigger => "num-rumble-lt".to_string(),
        NumberTarget::RumbleRightTrigger => "num-rumble-rt".to_string(),
        NumberTarget::RumbleDuration => "num-rumble-duration".to_string(),
        NumberTarget::RumbleLevel => "num-rumble-level".to_string(),
        NumberTarget::RumblePatternStrength(i) => format!("num-rp-strength-{i}"),
        NumberTarget::RumblePatternDuration(i) => format!("num-rp-duration-{i}"),
        NumberTarget::RumblePatternPause(i) => format!("num-rp-pause-{i}"),
    };
    text_input::Id::new(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_ids_are_unique_per_target() {
        let a = input_id(&NumberTarget::ComboRepeat(0));
        let b = input_id(&NumberTarget::ComboRepeat(1));
        let c = input_id(&NumberTarget::ComboStep(0, 1));
        let d = input_id(&NumberTarget::Deadzone(AnalogControl::LeftStick));
        let e = input_id(&NumberTarget::Deadzone(AnalogControl::RightStick));
        let ids = [a, b, c, d, e];
        for (i, x) in ids.iter().enumerate() {
            for (j, y) in ids.iter().enumerate() {
                if i != j {
                    assert_ne!(x, y);
                }
            }
        }
    }
}
