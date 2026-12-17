//! XUSB (Xbox 360) report layout and the pure `DeviceState` → XUSB conversion.
//!
//! Compiled on every OS: the conversion is unit-testable without Windows or
//! ViGEmBus. The Windows backend (`windows::vigem`) feeds this report to
//! `vigem_target_x360_update`; the layout matches `XUSB_REPORT` from the
//! ViGEmClient SDK (`include/ViGEm/Common.h`), which is identical to
//! `XINPUT_GAMEPAD`.

use flydigi_proto::state::{Buttons, DeviceState, Hat};

// XUSB_BUTTON bits (ViGEm/Common.h). GUIDE (0x0400) is a ViGEm extension:
// the stock XINPUT_GAMEPAD has no guide bit, ViGEmBus forwards it.
pub const XUSB_DPAD_UP: u16 = 0x0001;
pub const XUSB_DPAD_DOWN: u16 = 0x0002;
pub const XUSB_DPAD_LEFT: u16 = 0x0004;
pub const XUSB_DPAD_RIGHT: u16 = 0x0008;
pub const XUSB_START: u16 = 0x0010;
pub const XUSB_BACK: u16 = 0x0020;
pub const XUSB_LEFT_THUMB: u16 = 0x0040;
pub const XUSB_RIGHT_THUMB: u16 = 0x0080;
pub const XUSB_LEFT_SHOULDER: u16 = 0x0100;
pub const XUSB_RIGHT_SHOULDER: u16 = 0x0200;
pub const XUSB_GUIDE: u16 = 0x0400;
pub const XUSB_A: u16 = 0x1000;
pub const XUSB_B: u16 = 0x2000;
pub const XUSB_X: u16 = 0x4000;
pub const XUSB_Y: u16 = 0x8000;

/// `XUSB_REPORT`, byte-for-byte the C layout (12 bytes, passed by value).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct XusbReport {
    pub buttons: u16,
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub thumb_lx: i16,
    pub thumb_ly: i16,
    pub thumb_rx: i16,
    pub thumb_ry: i16,
}

/// Face/shoulder/menu buttons: flydigi flag → XUSB bit. Extra Flydigi buttons
/// (M1–M4, C, Z, CAPTURE, FN) have no Xbox 360 equivalent and are dropped —
/// the profile can still map them to keys/mouse via the engine.
const BUTTON_BITS: [(Buttons, u16); 11] = [
    (Buttons::A, XUSB_A),
    (Buttons::B, XUSB_B),
    (Buttons::X, XUSB_X),
    (Buttons::Y, XUSB_Y),
    (Buttons::LB, XUSB_LEFT_SHOULDER),
    (Buttons::RB, XUSB_RIGHT_SHOULDER),
    (Buttons::LS, XUSB_LEFT_THUMB),
    (Buttons::RS, XUSB_RIGHT_THUMB),
    (Buttons::START, XUSB_START),
    (Buttons::BACK, XUSB_BACK),
    (Buttons::GUIDE, XUSB_GUIDE),
];

/// Invert an axis: flydigi/evdev Y grows downwards, XUSB thumbs grow upwards.
/// -32768 would overflow i16 when negated, so clamp to 32767 (the SDL-style
/// full-scale asymmetry is already present in the source values).
fn invert_axis(v: i16) -> i16 {
    (-(v as i32)).clamp(-32768, 32767) as i16
}

/// Pure conversion of the engine output state to an XUSB report.
pub fn state_to_xusb(s: &DeviceState) -> XusbReport {
    let mut buttons = 0u16;
    for (flag, bit) in BUTTON_BITS {
        if s.buttons.contains(flag) {
            buttons |= bit;
        }
    }
    // D-pad: the hat and the parsed DPAD_* flags are OR-ed (V4P delivers the
    // hat, some models deliver digital D-pad flags; diagonals yield two bits).
    let (hx, hy) = s.hat.xy();
    let dx = hx + i32::from(s.buttons.contains(Buttons::DPAD_RIGHT))
        - i32::from(s.buttons.contains(Buttons::DPAD_LEFT));
    let dy = hy + i32::from(s.buttons.contains(Buttons::DPAD_DOWN))
        - i32::from(s.buttons.contains(Buttons::DPAD_UP));
    if dx > 0 {
        buttons |= XUSB_DPAD_RIGHT;
    } else if dx < 0 {
        buttons |= XUSB_DPAD_LEFT;
    }
    if dy > 0 {
        buttons |= XUSB_DPAD_DOWN;
    } else if dy < 0 {
        buttons |= XUSB_DPAD_UP;
    }
    // Triggers: analog values; a digital-only trigger bit with a zero analog
    // value means fully pressed (models without analog trigger resolution).
    let lt = if s.lt == 0 && s.buttons.contains(Buttons::LT_DIGITAL) {
        255
    } else {
        s.lt
    };
    let rt = if s.rt == 0 && s.buttons.contains(Buttons::RT_DIGITAL) {
        255
    } else {
        s.rt
    };
    XusbReport {
        buttons,
        left_trigger: lt,
        right_trigger: rt,
        thumb_lx: s.lx,
        thumb_ly: invert_axis(s.ly),
        thumb_rx: s.rx,
        thumb_ry: invert_axis(s.ry),
    }
}

/// Inverse of [`state_to_xusb`]: an XUSB/XINPUT_GAMEPAD report → engine state
/// (Windows XInput input session, W7a). Y axes are inverted back (XUSB thumbs
/// grow upwards, flydigi/evdev downwards), D-pad bits become the hat plus the
/// digital DPAD_* flags, and analog triggers synthesize LT_DIGITAL/RT_DIGITAL
/// at >= 128 — XInput has no digital triggers, same convention as the Linux
/// evdev XInput session. Extra Flydigi buttons (M1–M4, C/Z, ...), gyro and
/// battery stay empty: XInput does not carry them.
pub fn xusb_to_state(r: &XusbReport) -> DeviceState {
    let mut s = DeviceState::default();
    for (flag, bit) in BUTTON_BITS {
        if r.buttons & bit != 0 {
            s.buttons.insert(flag);
        }
    }
    let dx =
        i32::from(r.buttons & XUSB_DPAD_RIGHT != 0) - i32::from(r.buttons & XUSB_DPAD_LEFT != 0);
    let dy = i32::from(r.buttons & XUSB_DPAD_DOWN != 0) - i32::from(r.buttons & XUSB_DPAD_UP != 0);
    s.hat = Hat::from_xy(dx, dy);
    s.buttons.insert(s.hat.buttons());
    s.lx = r.thumb_lx;
    s.ly = invert_axis(r.thumb_ly);
    s.rx = r.thumb_rx;
    s.ry = invert_axis(r.thumb_ry);
    s.lt = r.left_trigger;
    s.rt = r.right_trigger;
    if s.lt >= 128 {
        s.buttons.insert(Buttons::LT_DIGITAL);
    }
    if s.rt >= 128 {
        s.buttons.insert(Buttons::RT_DIGITAL);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use flydigi_proto::state::Hat;

    #[test]
    fn default_state_is_a_zero_report() {
        assert_eq!(
            state_to_xusb(&DeviceState::default()),
            XusbReport::default()
        );
    }

    #[test]
    fn every_mapped_button_yields_its_bit() {
        for (flag, bit) in BUTTON_BITS {
            let s = DeviceState {
                buttons: flag,
                ..Default::default()
            };
            assert_eq!(state_to_xusb(&s).buttons, bit, "{flag:?}");
        }
    }

    #[test]
    fn extra_flydigi_buttons_are_dropped() {
        for flag in [
            Buttons::M1,
            Buttons::M2,
            Buttons::M3,
            Buttons::M4,
            Buttons::C,
            Buttons::Z,
            Buttons::CAPTURE,
            Buttons::FN,
        ] {
            let s = DeviceState {
                buttons: flag,
                ..Default::default()
            };
            assert_eq!(state_to_xusb(&s).buttons, 0, "{flag:?}");
        }
    }

    #[test]
    fn hat_directions_map_to_dpad_bits() {
        let cases = [
            (Hat::Up, XUSB_DPAD_UP),
            (Hat::Down, XUSB_DPAD_DOWN),
            (Hat::Left, XUSB_DPAD_LEFT),
            (Hat::Right, XUSB_DPAD_RIGHT),
            (Hat::UpRight, XUSB_DPAD_UP | XUSB_DPAD_RIGHT),
            (Hat::DownLeft, XUSB_DPAD_DOWN | XUSB_DPAD_LEFT),
            (Hat::Center, 0),
        ];
        for (hat, bits) in cases {
            let s = DeviceState {
                hat,
                ..Default::default()
            };
            assert_eq!(state_to_xusb(&s).buttons, bits, "{hat:?}");
        }
    }

    #[test]
    fn digital_dpad_flags_map_too() {
        let s = DeviceState {
            buttons: Buttons::DPAD_UP | Buttons::DPAD_RIGHT,
            ..Default::default()
        };
        assert_eq!(state_to_xusb(&s).buttons, XUSB_DPAD_UP | XUSB_DPAD_RIGHT);
    }

    #[test]
    fn y_axes_are_inverted_and_clamped() {
        let s = DeviceState {
            lx: 1000,
            ly: -2000,
            rx: -3000,
            ry: 32767,
            ..Default::default()
        };
        let r = state_to_xusb(&s);
        assert_eq!(r.thumb_lx, 1000);
        assert_eq!(r.thumb_ly, 2000);
        assert_eq!(r.thumb_rx, -3000);
        assert_eq!(r.thumb_ry, -32767);
        // The -32768 edge must not overflow.
        let edge = DeviceState {
            ly: -32768,
            ry: -32768,
            ..Default::default()
        };
        let r = state_to_xusb(&edge);
        assert_eq!(r.thumb_ly, 32767);
        assert_eq!(r.thumb_ry, 32767);
    }

    #[test]
    fn triggers_analog_and_digital_fallback() {
        let s = DeviceState {
            lt: 128,
            rt: 7,
            ..Default::default()
        };
        let r = state_to_xusb(&s);
        assert_eq!((r.left_trigger, r.right_trigger), (128, 7));
        // Digital bit with a zero analog value — fully pressed.
        let digital = DeviceState {
            buttons: Buttons::LT_DIGITAL | Buttons::RT_DIGITAL,
            ..Default::default()
        };
        let r = state_to_xusb(&digital);
        assert_eq!((r.left_trigger, r.right_trigger), (255, 255));
        // Analog value wins over the digital bit (no double scaling).
        let both = DeviceState {
            buttons: Buttons::LT_DIGITAL,
            lt: 42,
            ..Default::default()
        };
        assert_eq!(state_to_xusb(&both).left_trigger, 42);
    }

    #[test]
    fn report_layout_matches_xusb_report() {
        // XUSB_REPORT: USHORT + BYTE + BYTE + 4×SHORT = 12 bytes, no padding
        // before the shorts (2+1+1 = 4, already aligned).
        assert_eq!(std::mem::size_of::<XusbReport>(), 12);
        assert_eq!(std::mem::align_of::<XusbReport>(), 2);
    }

    #[test]
    fn xusb_to_state_default_is_zero() {
        assert_eq!(
            xusb_to_state(&XusbReport::default()),
            DeviceState::default()
        );
    }

    #[test]
    fn xusb_to_state_maps_every_button_bit_including_guide() {
        for (flag, bit) in BUTTON_BITS {
            let r = XusbReport {
                buttons: bit,
                ..Default::default()
            };
            let s = xusb_to_state(&r);
            assert!(s.buttons.contains(flag), "{flag:?}");
        }
        // Unknown bits are ignored, not panicked on.
        let r = XusbReport {
            buttons: 0x0800,
            ..Default::default()
        };
        assert_eq!(xusb_to_state(&r).buttons, Buttons::empty());
    }

    #[test]
    fn xusb_to_state_dpad_bits_become_hat_and_flags() {
        let cases = [
            (XUSB_DPAD_UP, Hat::Up),
            (XUSB_DPAD_DOWN, Hat::Down),
            (XUSB_DPAD_LEFT, Hat::Left),
            (XUSB_DPAD_RIGHT, Hat::Right),
            (XUSB_DPAD_UP | XUSB_DPAD_RIGHT, Hat::UpRight),
            (XUSB_DPAD_DOWN | XUSB_DPAD_LEFT, Hat::DownLeft),
        ];
        for (bits, hat) in cases {
            let r = XusbReport {
                buttons: bits,
                ..Default::default()
            };
            let s = xusb_to_state(&r);
            assert_eq!(s.hat, hat, "{bits:#06x}");
            assert_eq!(
                s.buttons
                    & (Buttons::DPAD_UP
                        | Buttons::DPAD_DOWN
                        | Buttons::DPAD_LEFT
                        | Buttons::DPAD_RIGHT),
                hat.buttons()
            );
        }
    }

    #[test]
    fn xusb_to_state_inverts_y_axes() {
        let r = XusbReport {
            thumb_lx: 1000,
            thumb_ly: 2000,
            thumb_rx: -3000,
            thumb_ry: -32767,
            ..Default::default()
        };
        let s = xusb_to_state(&r);
        assert_eq!((s.lx, s.ly, s.rx, s.ry), (1000, -2000, -3000, 32767));
        // The -32768 edge clamps like state_to_xusb (no overflow).
        let edge = XusbReport {
            thumb_ly: -32768,
            thumb_ry: -32768,
            ..Default::default()
        };
        let s = xusb_to_state(&edge);
        assert_eq!((s.ly, s.ry), (32767, 32767));
    }

    #[test]
    fn xusb_to_state_synthesizes_digital_triggers_at_half_travel() {
        let r = XusbReport {
            left_trigger: 128,
            right_trigger: 127,
            ..Default::default()
        };
        let s = xusb_to_state(&r);
        assert_eq!((s.lt, s.rt), (128, 127));
        assert!(s.buttons.contains(Buttons::LT_DIGITAL));
        assert!(!s.buttons.contains(Buttons::RT_DIGITAL));
        let full = XusbReport {
            left_trigger: 255,
            right_trigger: 255,
            ..Default::default()
        };
        let s = xusb_to_state(&full);
        assert!(s
            .buttons
            .contains(Buttons::LT_DIGITAL | Buttons::RT_DIGITAL));
    }

    #[test]
    fn xusb_state_roundtrip() {
        // state_to_xusb(xusb_to_state(r)) == r for reports built from known
        // bits/values (the -32768 axis edge is intentionally asymmetric).
        let r = XusbReport {
            buttons: XUSB_A
                | XUSB_Y
                | XUSB_LEFT_SHOULDER
                | XUSB_START
                | XUSB_GUIDE
                | XUSB_DPAD_UP
                | XUSB_DPAD_RIGHT,
            left_trigger: 200,
            right_trigger: 30,
            thumb_lx: 1000,
            thumb_ly: -2000,
            thumb_rx: -3000,
            thumb_ry: 4000,
        };
        assert_eq!(state_to_xusb(&xusb_to_state(&r)), r);
        // And the other direction for a representative engine state (the hat
        // implies the digital DPAD flags after the roundtrip).
        let s = DeviceState {
            buttons: Buttons::B
                | Buttons::LS
                | Buttons::BACK
                | Buttons::DPAD_DOWN
                | Buttons::DPAD_LEFT,
            hat: Hat::DownLeft,
            lx: -12345,
            ly: 6789,
            rx: 32767,
            ry: -1,
            lt: 42,
            rt: 250,
            ..Default::default()
        };
        let back = xusb_to_state(&state_to_xusb(&s));
        assert_eq!(back.buttons, s.buttons | Buttons::RT_DIGITAL);
        assert_eq!(back.hat, s.hat);
        assert_eq!(
            (back.lx, back.ly, back.rx, back.ry),
            (s.lx, s.ly, s.rx, s.ry)
        );
        assert_eq!((back.lt, back.rt), (s.lt, s.rt));
    }
}
