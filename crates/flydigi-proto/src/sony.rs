//! Sony DualShock 4 / DualSense / DualSense Edge via evdev.
//!
//! The raw HID of these controllers is parsed by the kernel (`hid-playstation`,
//! mainline since Linux 5.12): it creates the gamepad, Motion Sensors, and
//! Touchpad evdev nodes, provides calibrated FF_RUMBLE vibration and normal
//! axis ranges. The daemon reads the same evdev events as for an XInput pad,
//! but with different mapping and normalization — this module is pure logic
//! with no I/O, like [`crate::xinput`].
//!
//! Gamepad node (standard evdev layout, NOT the xpad quirk):
//! - BTN_SOUTH=Cross→A, BTN_EAST=Circle→B, BTN_WEST=Square→X,
//!   BTN_NORTH=Triangle→Y; BTN_TL/TL2→LB/LT, BTN_TR/TR2→RB/RT;
//!   BTN_SELECT=Create/Share→BACK, BTN_START=Options→START,
//!   BTN_MODE=PS→GUIDE, BTN_THUMBL/THUMBR→LS/RS;
//! - BTN_TRIGGER_HAPPY1..4 (DualSense Edge only) → M1..M4;
//! - axes ABS_X/Y, ABS_RX/RY — sticks (usually 0..255, center 128),
//!   ABS_Z/RZ — triggers (0..255), ABS_HAT0X/Y — D-pad (-1..1).
//!   Ranges are taken from the device's AbsInfo, not hardcoded.
//!
//! Motion Sensors node: gyro on ABS_RX/RY/RZ in units of 1/1024 °/s,
//! accel on ABS_X/Y/Z in units of 1/8192 g. DeviceState axis order
//! [pitch, yaw, roll]: pitch=RX (tilt forward/back), yaw=RZ (turn),
//! roll=RY. Signs and axis order were not cross-checked on hardware — experimental.
//!
//! Not supported at this stage: touchpad (Touchpad node, click and
//! coordinates), lightbar/LED, battery, DualSense adaptive triggers
//! (the kernel does not export them in mainline), microphone and mute button.

use crate::state::{Buttons, DeviceState, Hat};
use crate::xinput::{EV_ABS, EV_KEY};

pub const SONY_VID: u16 = 0x054c;
pub const DS4_PID: u16 = 0x05c4;
pub const DS4_V2_PID: u16 = 0x09cc;
pub const DS4_DONGLE_PID: u16 = 0x0ba0;
pub const DUALSENSE_PID: u16 = 0x0ce6;
pub const DUALSENSE_EDGE_PID: u16 = 0x0df2;

/// Kind of connected Sony controller by VID/PID (identical on USB and BT).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SonyKind {
    DualShock4,
    DualSense,
    DualSenseEdge,
}

impl SonyKind {
    pub fn from_vid_pid(vid: u16, pid: u16) -> Option<Self> {
        if vid != SONY_VID {
            return None;
        }
        match pid {
            DS4_PID | DS4_V2_PID | DS4_DONGLE_PID => Some(Self::DualShock4),
            DUALSENSE_PID => Some(Self::DualSense),
            DUALSENSE_EDGE_PID => Some(Self::DualSenseEdge),
            _ => None,
        }
    }

    /// Canonical daemon `device_kind` and profile `device` value.
    pub fn connected_kind(self) -> &'static str {
        match self {
            Self::DualShock4 => "dualshock4",
            Self::DualSense => "dualsense",
            Self::DualSenseEdge => "dualsense-edge",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::DualShock4 => "DualShock 4",
            Self::DualSense => "DualSense",
            Self::DualSenseEdge => "DualSense Edge",
        }
    }

    /// Back paddles exist only on the DualSense Edge
    /// (BTN_TRIGGER_HAPPY1..4 → M1..M4).
    pub fn has_back_paddles(self) -> bool {
        matches!(self, Self::DualSenseEdge)
    }
}

/// Known Sony controller by VID/PID.
pub fn sony_kind(vid: u16, pid: u16) -> Option<SonyKind> {
    SonyKind::from_vid_pid(vid, pid)
}

// evdev codes (same as xinput.rs; the Sony layout has its own map here).
pub const BTN_SOUTH: u16 = 304;
pub const BTN_EAST: u16 = 305;
pub const BTN_NORTH: u16 = 307;
pub const BTN_WEST: u16 = 308;
pub const BTN_TL: u16 = 310;
pub const BTN_TR: u16 = 311;
pub const BTN_SELECT: u16 = 314;
pub const BTN_START: u16 = 315;
pub const BTN_MODE: u16 = 316;
pub const BTN_THUMBL: u16 = 317;
pub const BTN_THUMBR: u16 = 318;
pub const BTN_TRIGGER_HAPPY1: u16 = 704;
pub const BTN_TRIGGER_HAPPY2: u16 = 705;
pub const BTN_TRIGGER_HAPPY3: u16 = 706;
pub const BTN_TRIGGER_HAPPY4: u16 = 707;

pub const ABS_X: u16 = 0;
pub const ABS_Y: u16 = 1;
pub const ABS_Z: u16 = 2;
pub const ABS_RX: u16 = 3;
pub const ABS_RY: u16 = 4;
pub const ABS_RZ: u16 = 5;
pub const ABS_HAT0X: u16 = 16;
pub const ABS_HAT0Y: u16 = 17;

/// Axis range from the device's AbsInfo (Sony sticks are usually 0..255).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AxisRange {
    pub min: i32,
    pub max: i32,
}

impl AxisRange {
    pub const fn new(min: i32, max: i32) -> Self {
        Self { min, max }
    }

    fn center_span(self) -> (f32, f32) {
        let center = (self.min as f32 + self.max as f32) / 2.0;
        let half = ((self.max - self.min) as f32 / 2.0).max(1.0);
        (center, half)
    }
}

impl Default for AxisRange {
    fn default() -> Self {
        Self { min: 0, max: 255 }
    }
}

/// Gamepad-node axis ranges from the device's AbsInfo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SonyRanges {
    pub lx: AxisRange,
    pub ly: AxisRange,
    pub rx: AxisRange,
    pub ry: AxisRange,
    pub lt: AxisRange,
    pub rt: AxisRange,
}

/// Stick normalization by the device range to i16 (-32768..32767):
/// the range center is zero, the edges are full deflection.
pub fn normalize_stick(value: i32, range: AxisRange) -> i16 {
    let (center, half) = range.center_span();
    (((value as f32 - center) / half) * 32767.0).clamp(-32768.0, 32767.0) as i16
}

/// Trigger normalization by the device range to 0..255.
pub fn normalize_trigger(value: i32, range: AxisRange) -> u8 {
    let span = (range.max - range.min).max(1);
    (((value - range.min) * 255) / span).clamp(0, 255) as u8
}

/// Accumulated Sony pad state: events from the gamepad node and the
/// Motion Sensors node are folded into a single [`DeviceState`].
#[derive(Debug, Clone)]
pub struct SonyState {
    state: DeviceState,
    hat_x: i32,
    hat_y: i32,
    ranges: SonyRanges,
}

impl Default for SonyState {
    fn default() -> Self {
        Self::new()
    }
}

impl SonyState {
    pub fn new() -> Self {
        Self {
            state: DeviceState::default(),
            hat_x: 0,
            hat_y: 0,
            ranges: SonyRanges::default(),
        }
    }

    pub fn with_ranges(ranges: SonyRanges) -> Self {
        Self {
            ranges,
            ..Self::new()
        }
    }

    pub fn state(&self) -> DeviceState {
        self.state
    }

    fn set_button(&mut self, flag: Buttons, pressed: bool) -> bool {
        // A repeated event for the same button does not wake the engine with an extra frame
        // (audit 2026-12-13, P3-6).
        if self.state.buttons.contains(flag) == pressed {
            return false;
        }
        self.state.buttons.set(flag, pressed);
        true
    }

    /// Apply a gamepad-node event. True means the state changed
    /// (SYN, digital BTN_TL2/TR2/BTN_TL2 duplicates, and unknown codes return false).
    pub fn apply(&mut self, ev_type: u16, code: u16, value: i32) -> bool {
        match ev_type {
            EV_KEY => {
                let pressed = value != 0;
                match code {
                    BTN_SOUTH => self.set_button(Buttons::A, pressed),
                    BTN_EAST => self.set_button(Buttons::B, pressed),
                    BTN_NORTH => self.set_button(Buttons::Y, pressed),
                    BTN_WEST => self.set_button(Buttons::X, pressed),
                    BTN_TL => self.set_button(Buttons::LB, pressed),
                    BTN_TR => self.set_button(Buttons::RB, pressed),
                    BTN_SELECT => self.set_button(Buttons::BACK, pressed),
                    BTN_START => self.set_button(Buttons::START, pressed),
                    BTN_MODE => self.set_button(Buttons::GUIDE, pressed),
                    BTN_THUMBL => self.set_button(Buttons::LS, pressed),
                    BTN_THUMBR => self.set_button(Buttons::RS, pressed),
                    BTN_TRIGGER_HAPPY1 => self.set_button(Buttons::M1, pressed),
                    BTN_TRIGGER_HAPPY2 => self.set_button(Buttons::M2, pressed),
                    BTN_TRIGGER_HAPPY3 => self.set_button(Buttons::M3, pressed),
                    BTN_TRIGGER_HAPPY4 => self.set_button(Buttons::M4, pressed),
                    // BTN_TL2/BTN_TR2 (312/313) are not used: the digital
                    // trigger is synthesized from the analog threshold below.
                    _ => false,
                }
            }
            EV_ABS => match code {
                ABS_X => {
                    self.state.lx = normalize_stick(value, self.ranges.lx);
                    true
                }
                ABS_Y => {
                    self.state.ly = normalize_stick(value, self.ranges.ly);
                    true
                }
                ABS_RX => {
                    self.state.rx = normalize_stick(value, self.ranges.rx);
                    true
                }
                ABS_RY => {
                    self.state.ry = normalize_stick(value, self.ranges.ry);
                    true
                }
                ABS_Z => {
                    self.state.lt = normalize_trigger(value, self.ranges.lt);
                    self.sync_digital_trigger(true);
                    true
                }
                ABS_RZ => {
                    self.state.rt = normalize_trigger(value, self.ranges.rt);
                    self.sync_digital_trigger(false);
                    true
                }
                ABS_HAT0X => {
                    self.hat_x = value.clamp(-1, 1);
                    self.sync_hat();
                    true
                }
                ABS_HAT0Y => {
                    self.hat_y = value.clamp(-1, 1);
                    self.sync_hat();
                    true
                }
                _ => false,
            },
            _ => false,
        }
    }

    /// Apply a Motion Sensors node event (gyro/accel). True means
    /// the event was handled; other nodes/codes are ignored.
    pub fn apply_motion(&mut self, ev_type: u16, code: u16, value: i32) -> bool {
        if ev_type != EV_ABS {
            return false;
        }
        match code {
            ABS_RX => self.state.gyro[0] = value as f32 / 1024.0,
            ABS_RY => self.state.gyro[2] = value as f32 / 1024.0,
            ABS_RZ => self.state.gyro[1] = value as f32 / 1024.0,
            ABS_X => self.state.accel[0] = value as f32 / 8192.0,
            ABS_Y => self.state.accel[1] = value as f32 / 8192.0,
            ABS_Z => self.state.accel[2] = value as f32 / 8192.0,
            _ => return false,
        }
        true
    }

    fn sync_digital_trigger(&mut self, left: bool) {
        let (value, flag) = if left {
            (self.state.lt, Buttons::LT_DIGITAL)
        } else {
            (self.state.rt, Buttons::RT_DIGITAL)
        };
        if value >= 128 {
            self.state.buttons.insert(flag);
        } else {
            self.state.buttons.remove(flag);
        }
    }

    fn sync_hat(&mut self) {
        self.state.hat = Hat::from_xy(self.hat_x, self.hat_y);
        self.state.buttons.remove(
            Buttons::DPAD_UP | Buttons::DPAD_DOWN | Buttons::DPAD_LEFT | Buttons::DPAD_RIGHT,
        );
        self.state.buttons.insert(self.state.hat.buttons());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xinput::EV_SYN;

    #[test]
    fn sony_kind_by_pid() {
        assert_eq!(sony_kind(0x054c, 0x05c4), Some(SonyKind::DualShock4));
        assert_eq!(sony_kind(0x054c, 0x09cc), Some(SonyKind::DualShock4));
        assert_eq!(sony_kind(0x054c, 0x0ba0), Some(SonyKind::DualShock4));
        assert_eq!(sony_kind(0x054c, 0x0ce6), Some(SonyKind::DualSense));
        assert_eq!(sony_kind(0x054c, 0x0df2), Some(SonyKind::DualSenseEdge));
        assert_eq!(sony_kind(0x054c, 0x0268), None); // DualShock 3 is not supported
        assert_eq!(sony_kind(0x04b4, 0x2412), None);
        assert!(SonyKind::DualSenseEdge.has_back_paddles());
        assert!(!SonyKind::DualSense.has_back_paddles());
        assert_eq!(SonyKind::DualSense.connected_kind(), "dualsense");
        assert_eq!(SonyKind::DualShock4.connected_kind(), "dualshock4");
        assert_eq!(SonyKind::DualSenseEdge.connected_kind(), "dualsense-edge");
    }

    #[test]
    fn sony_buttons_use_standard_evdev_layout() {
        let mut s = SonyState::new();
        // Standard kernel layout: NORTH=Triangle, WEST=Square —
        // the opposite of the xpad quirk in xinput.rs.
        assert!(s.apply(EV_KEY, BTN_NORTH, 1));
        assert!(s.state().buttons.contains(Buttons::Y));
        assert!(s.apply(EV_KEY, BTN_WEST, 1));
        assert!(s.state().buttons.contains(Buttons::X));
        assert!(s.apply(EV_KEY, BTN_SOUTH, 1));
        assert!(s.state().buttons.contains(Buttons::A));
        assert!(s.apply(EV_KEY, BTN_TL, 1));
        assert!(s.state().buttons.contains(Buttons::LB));
        assert!(s.apply(EV_KEY, BTN_SELECT, 1));
        assert!(s.state().buttons.contains(Buttons::BACK));
        assert!(s.apply(EV_KEY, BTN_MODE, 1));
        assert!(s.state().buttons.contains(Buttons::GUIDE));
        assert!(s.apply(EV_KEY, BTN_TRIGGER_HAPPY3, 1));
        assert!(s.state().buttons.contains(Buttons::M3));
        assert!(s.apply(EV_KEY, BTN_SOUTH, 0));
        assert!(!s.state().buttons.contains(Buttons::A));
        // Digital TL2/TR2 are ignored (the analog threshold synthesizes LT/RT).
        assert!(!s.apply(EV_KEY, 312, 1));
        assert!(!s.apply(EV_KEY, 313, 1));
        assert!(!s.apply(EV_SYN, 0, 0));
    }

    #[test]
    fn repeated_button_event_is_not_a_change() {
        // Audit 2026-12-13 (P3-6): a repeat of the same button state
        // must not produce a frame for the engine.
        let mut s = SonyState::new();
        assert!(s.apply(EV_KEY, BTN_SOUTH, 1));
        assert!(!s.apply(EV_KEY, BTN_SOUTH, 1));
        assert!(!s.apply(EV_KEY, BTN_SOUTH, 2)); // autorepeat
        assert!(s.apply(EV_KEY, BTN_SOUTH, 0));
        assert!(!s.apply(EV_KEY, BTN_SOUTH, 0));
        assert!(!s.state().buttons.contains(Buttons::A));
    }

    #[test]
    fn sony_axes_normalize_by_range() {
        // Default range 0..255: center 128 ≈ 0, edges are the extremes.
        let mut s = SonyState::new();
        assert!(s.apply(EV_ABS, ABS_X, 128));
        assert!(s.state().lx.abs() <= 129);
        assert!(s.apply(EV_ABS, ABS_X, 255));
        assert_eq!(s.state().lx, 32767);
        assert!(s.apply(EV_ABS, ABS_X, 0));
        assert_eq!(s.state().lx, -32767);
        // Trigger: analog travel plus a digital flag from the 128 threshold.
        assert!(s.apply(EV_ABS, ABS_Z, 100));
        assert!(!s.state().buttons.contains(Buttons::LT_DIGITAL));
        assert!(s.apply(EV_ABS, ABS_Z, 200));
        assert_eq!(s.state().lt, 200);
        assert!(s.state().buttons.contains(Buttons::LT_DIGITAL));
        // A non-standard range from AbsInfo (e.g. 0..1023) is scaled.
        let s2 = SonyState::with_ranges(SonyRanges {
            lx: AxisRange::new(0, 1023),
            ..SonyRanges::default()
        });
        let mut s2 = s2;
        assert!(s2.apply(EV_ABS, ABS_X, 1023));
        assert_eq!(s2.state().lx, 32767);
        assert!(s2.apply(EV_ABS, ABS_X, 511));
        assert!(s2.state().lx.abs() <= 33);
    }

    #[test]
    fn sony_hat_and_motion_scales() {
        let mut s = SonyState::new();
        assert!(s.apply(EV_ABS, ABS_HAT0Y, -1));
        assert!(s.apply(EV_ABS, ABS_HAT0X, 1));
        assert_eq!(s.state().hat, Hat::UpRight);
        assert!(s
            .state()
            .buttons
            .contains(Buttons::DPAD_UP | Buttons::DPAD_RIGHT));
        // Motion Sensors: gyro 1/1024 °/s, accel 1/8192 g.
        assert!(s.apply_motion(EV_ABS, ABS_RX, 1024));
        assert!((s.state().gyro[0] - 1.0).abs() < 1e-6);
        assert!(s.apply_motion(EV_ABS, ABS_RZ, -2048));
        assert!((s.state().gyro[1] + 2.0).abs() < 1e-6);
        assert!(s.apply_motion(EV_ABS, ABS_RY, 512));
        assert!((s.state().gyro[2] - 0.5).abs() < 1e-6);
        assert!(s.apply_motion(EV_ABS, ABS_Y, 8192));
        assert!((s.state().accel[1] - 1.0).abs() < 1e-6);
        assert!(!s.apply_motion(EV_KEY, BTN_SOUTH, 1));
        assert!(!s.apply_motion(EV_ABS, 99, 1));
    }
}
