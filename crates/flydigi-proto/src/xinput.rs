//! Vader 4 Pro XInput mode (dongle, 045e:028e) via evdev/xpad.
//!
//! In XInput mode there is no HID descriptor and no 0xFFA0 vendor interface:
//! the kernel (xpad) exposes the pad as a regular evdev joystick,
//! "Microsoft X-Box 360 pad", event5/js0 on the user's machine.
//! This module is pure logic with no I/O and no dependency on evdev:
//! events (type, code, value) are folded into a [`DeviceState`].
//!
//! The map was taken from a live device on 2026-12-06 (capabilities event5):
//! - EV_KEY buttons: 304 A, 305 B, 307 X, 308 Y, 310 LB, 311 RB,
//!   314 BACK, 315 START, 316 GUIDE, 317 LS, 318 RS;
//!   note: physical X reports code 307 (BTN_NORTH), physical Y reports
//!   308 (BTN_WEST), i.e. swapped relative to the evdev names —
//!   confirmed by a live button-press test on 2026-12-06 (UI highlighting).
//!   314 BACK, 315 START, 316 GUIDE, 317 LS, 318 RS;
//!   there are no digital LT/RT (312/313) — triggers are analog only.
//! - EV_ABS axes: 0 LX, 1 LY, 3 RX, 4 RY (-32768..32767),
//!   2 LT, 5 RT (0..255), 16/17 hat (-1..1).
//! - no M1–M4, C/Z, gyro, accel, or battery — in DeviceState they
//!   stay empty (gyro [0.0; 3], battery None).

use crate::state::{Buttons, DeviceState, Hat};

pub const XINPUT_VID: u16 = 0x045e;
pub const XINPUT_PID: u16 = 0x028e;

/// Vader 4 Pro in XInput mode (the dongle pretends to be an Xbox 360 pad).
pub fn is_xinput(vid: u16, pid: u16) -> bool {
    vid == XINPUT_VID && pid == XINPUT_PID
}

pub const EV_SYN: u16 = 0;
pub const EV_KEY: u16 = 1;
pub const EV_ABS: u16 = 3;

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

pub const ABS_X: u16 = 0;
pub const ABS_Y: u16 = 1;
pub const ABS_Z: u16 = 2;
pub const ABS_RX: u16 = 3;
pub const ABS_RY: u16 = 4;
pub const ABS_RZ: u16 = 5;
pub const ABS_HAT0X: u16 = 16;
pub const ABS_HAT0Y: u16 = 17;

/// Accumulated XInput pad state: applies evdev events one by one
/// and yields a ready [`DeviceState`] for the engine.
#[derive(Debug, Clone, Default)]
pub struct XInputState {
    state: DeviceState,
    hat_x: i32,
    hat_y: i32,
}

impl XInputState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn state(&self) -> DeviceState {
        self.state
    }

    /// Apply a single evdev event. Returns true if the state changed
    /// (SYN and unknown codes return false).
    pub fn apply(&mut self, ev_type: u16, code: u16, value: i32) -> bool {
        match ev_type {
            EV_KEY => {
                let Some(flag) = (match code {
                    BTN_SOUTH => Some(Buttons::A),
                    BTN_EAST => Some(Buttons::B),
                    BTN_NORTH => Some(Buttons::X),
                    BTN_WEST => Some(Buttons::Y),
                    BTN_TL => Some(Buttons::LB),
                    BTN_TR => Some(Buttons::RB),
                    BTN_SELECT => Some(Buttons::BACK),
                    BTN_START => Some(Buttons::START),
                    BTN_MODE => Some(Buttons::GUIDE),
                    BTN_THUMBL => Some(Buttons::LS),
                    BTN_THUMBR => Some(Buttons::RS),
                    _ => None,
                }) else {
                    return false;
                };
                if value != 0 {
                    self.state.buttons.insert(flag);
                } else {
                    self.state.buttons.remove(flag);
                }
                true
            }
            EV_ABS => {
                match code {
                    ABS_X => self.state.lx = value.clamp(-32768, 32767) as i16,
                    ABS_Y => self.state.ly = value.clamp(-32768, 32767) as i16,
                    ABS_RX => self.state.rx = value.clamp(-32768, 32767) as i16,
                    ABS_RY => self.state.ry = value.clamp(-32768, 32767) as i16,
                    ABS_Z => {
                        self.state.lt = value.clamp(0, 255) as u8;
                        // Digital LT/RT for mapping: XInput has no digital
                        // trigger at all, so synthesize one from mid-travel.
                        if self.state.lt >= 128 {
                            self.state.buttons.insert(Buttons::LT_DIGITAL);
                        } else {
                            self.state.buttons.remove(Buttons::LT_DIGITAL);
                        }
                    }
                    ABS_RZ => {
                        self.state.rt = value.clamp(0, 255) as u8;
                        if self.state.rt >= 128 {
                            self.state.buttons.insert(Buttons::RT_DIGITAL);
                        } else {
                            self.state.buttons.remove(Buttons::RT_DIGITAL);
                        }
                    }
                    ABS_HAT0X => {
                        self.hat_x = value.clamp(-1, 1);
                        self.state.hat = Hat::from_xy(self.hat_x, self.hat_y);
                        self.state.buttons.remove(
                            Buttons::DPAD_UP
                                | Buttons::DPAD_DOWN
                                | Buttons::DPAD_LEFT
                                | Buttons::DPAD_RIGHT,
                        );
                        self.state.buttons.insert(self.state.hat.buttons());
                    }
                    ABS_HAT0Y => {
                        self.hat_y = value.clamp(-1, 1);
                        self.state.hat = Hat::from_xy(self.hat_x, self.hat_y);
                        self.state.buttons.remove(
                            Buttons::DPAD_UP
                                | Buttons::DPAD_DOWN
                                | Buttons::DPAD_LEFT
                                | Buttons::DPAD_RIGHT,
                        );
                        self.state.buttons.insert(self.state.hat.buttons());
                    }
                    _ => return false,
                }
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifies_xinput_vid_pid() {
        assert!(is_xinput(0x045e, 0x028e));
        assert!(!is_xinput(0x04b4, 0x2412));
        assert!(!is_xinput(0x045e, 0x02d1));
    }

    #[test]
    fn buttons_map_to_xbox_layout() {
        let mut s = XInputState::new();
        assert!(s.apply(EV_KEY, BTN_SOUTH, 1));
        assert!(s.state().buttons.contains(Buttons::A));
        assert!(s.apply(EV_KEY, BTN_NORTH, 1));
        assert!(s.state().buttons.contains(Buttons::X));
        assert!(s.apply(EV_KEY, BTN_WEST, 1));
        assert!(s.state().buttons.contains(Buttons::Y));
        assert!(s.apply(EV_KEY, BTN_MODE, 1));
        assert!(s.state().buttons.contains(Buttons::GUIDE));
        assert!(s.apply(EV_KEY, BTN_SOUTH, 0));
        assert!(!s.state().buttons.contains(Buttons::A));
        // XInput has no digital triggers: 312/313 are ignored.
        assert!(!s.apply(EV_KEY, 312, 1));
        assert!(!s.apply(EV_KEY, 313, 1));
    }

    #[test]
    fn sticks_triggers_and_hat() {
        let mut s = XInputState::new();
        assert!(s.apply(EV_ABS, ABS_X, 20000));
        assert!(s.apply(EV_ABS, ABS_Y, -15000));
        assert!(s.apply(EV_ABS, ABS_RX, -32768));
        assert!(s.apply(EV_ABS, ABS_Z, 200));
        assert!(s.apply(EV_ABS, ABS_RZ, 255));
        let st = s.state();
        assert_eq!(
            (st.lx, st.ly, st.rx, st.lt, st.rt),
            (20000, -15000, -32768, 200, 255)
        );
        assert!(s.apply(EV_ABS, ABS_HAT0X, 1));
        assert!(s.apply(EV_ABS, ABS_HAT0Y, -1));
        assert_eq!(s.state().hat, Hat::UpRight);
        assert!(s.apply(EV_ABS, ABS_HAT0X, 0));
        assert!(s.apply(EV_ABS, ABS_HAT0Y, 0));
        assert_eq!(s.state().hat, Hat::Center);
        // Out-of-range values are clamped, not overflowed.
        assert!(s.apply(EV_ABS, ABS_X, 99999));
        assert_eq!(s.state().lx, 32767);
    }

    #[test]
    fn syn_and_unknown_codes_ignored() {
        let mut s = XInputState::new();
        assert!(!s.apply(EV_SYN, 0, 0));
        assert!(!s.apply(EV_KEY, 999, 1));
        assert!(!s.apply(EV_ABS, 99, 1));
        assert_eq!(s.state(), DeviceState::default());
    }
}
