//! Normalized device state (independent of any particular model's layout).

use bitflags::bitflags;

bitflags! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Buttons: u32 {
        const A = 1 << 0;
        const B = 1 << 1;
        const X = 1 << 2;
        const Y = 1 << 3;
        const LB = 1 << 4;
        const RB = 1 << 5;
        const LS = 1 << 6;
        const RS = 1 << 7;
        const START = 1 << 8;
        const BACK = 1 << 9;
        const GUIDE = 1 << 10;
        const M1 = 1 << 11;
        const M2 = 1 << 12;
        const M3 = 1 << 13;
        const M4 = 1 << 14;
        const C = 1 << 15;
        const Z = 1 << 16;
        const LT_DIGITAL = 1 << 17;
        const RT_DIGITAL = 1 << 18;
        const DPAD_UP = 1 << 19;
        const DPAD_DOWN = 1 << 20;
        const DPAD_LEFT = 1 << 21;
        const DPAD_RIGHT = 1 << 22;
        const CAPTURE = 1 << 23;
        /// V1 byte 8 bit 0 (BIT_PLUS): per PROTOCOL-V4P this is "+"/gyro-toggle,
        /// not verified on hardware. Kept as a separate flag, NOT merged
        /// with START (START is byte 10 bit 1, confirmed): otherwise the
        /// Fn/gyro button would silently press Start in games.
        const FN = 1 << 24;
    }
}

/// Canonical button names and their flags — the single source of truth
/// for profiles, IPC macro recording, and CLI debug output.
pub const ALL_BUTTONS: [(&str, Buttons); 25] = [
    ("A", Buttons::A),
    ("B", Buttons::B),
    ("X", Buttons::X),
    ("Y", Buttons::Y),
    ("LB", Buttons::LB),
    ("RB", Buttons::RB),
    ("LS", Buttons::LS),
    ("RS", Buttons::RS),
    ("START", Buttons::START),
    ("BACK", Buttons::BACK),
    ("GUIDE", Buttons::GUIDE),
    ("M1", Buttons::M1),
    ("M2", Buttons::M2),
    ("M3", Buttons::M3),
    ("M4", Buttons::M4),
    ("C", Buttons::C),
    ("Z", Buttons::Z),
    ("LT", Buttons::LT_DIGITAL),
    ("RT", Buttons::RT_DIGITAL),
    ("DPAD_UP", Buttons::DPAD_UP),
    ("DPAD_DOWN", Buttons::DPAD_DOWN),
    ("DPAD_LEFT", Buttons::DPAD_LEFT),
    ("DPAD_RIGHT", Buttons::DPAD_RIGHT),
    ("CAPTURE", Buttons::CAPTURE),
    ("FN", Buttons::FN),
];

/// Parse a button name (canonical or evdev alias) into a flag.
pub fn parse_button(name: &str) -> Option<Buttons> {
    match name {
        "A" | "BTN_SOUTH" => Some(Buttons::A),
        "B" | "BTN_EAST" => Some(Buttons::B),
        "X" | "BTN_WEST" => Some(Buttons::X),
        "Y" | "BTN_NORTH" => Some(Buttons::Y),
        "LB" | "BTN_TL" | "L" => Some(Buttons::LB),
        "RB" | "BTN_TR" | "R" => Some(Buttons::RB),
        "LS" | "BTN_THUMBL" => Some(Buttons::LS),
        "RS" | "BTN_THUMBR" => Some(Buttons::RS),
        "START" | "BTN_START" | "PLUS" => Some(Buttons::START),
        "BACK" | "BTN_SELECT" | "MINUS" => Some(Buttons::BACK),
        "GUIDE" | "BTN_MODE" | "HOME" => Some(Buttons::GUIDE),
        "M1" | "BTN_TRIGGER_HAPPY1" => Some(Buttons::M1),
        "M2" | "BTN_TRIGGER_HAPPY2" => Some(Buttons::M2),
        "M3" | "BTN_TRIGGER_HAPPY3" => Some(Buttons::M3),
        "M4" | "BTN_TRIGGER_HAPPY4" => Some(Buttons::M4),
        "C" | "BTN_TRIGGER_HAPPY5" => Some(Buttons::C),
        "Z" | "BTN_TRIGGER_HAPPY6" => Some(Buttons::Z),
        "LT" | "LT_DIGITAL" | "BTN_TL2" | "ZL" => Some(Buttons::LT_DIGITAL),
        "RT" | "RT_DIGITAL" | "BTN_TR2" | "ZR" => Some(Buttons::RT_DIGITAL),
        "DPAD_UP" => Some(Buttons::DPAD_UP),
        "DPAD_DOWN" => Some(Buttons::DPAD_DOWN),
        "DPAD_LEFT" => Some(Buttons::DPAD_LEFT),
        "DPAD_RIGHT" => Some(Buttons::DPAD_RIGHT),
        "CAPTURE" | "BTN_TRIGGER_HAPPY7" => Some(Buttons::CAPTURE),
        "FN" => Some(Buttons::FN),
        _ => None,
    }
}

/// Canonical button name (from [`ALL_BUTTONS`]) for a flag: the reverse
/// mapping used to normalize aliases in profiles.
pub fn canonical_button_name(flag: Buttons) -> Option<&'static str> {
    ALL_BUTTONS
        .iter()
        .find(|(_, f)| *f == flag)
        .map(|(name, _)| *name)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hat {
    Center,
    Up,
    UpRight,
    Right,
    DownRight,
    Down,
    DownLeft,
    Left,
    UpLeft,
}

impl Hat {
    /// D-pad directions as button flags: a diagonal yields two flags so
    /// that each direction can be mapped separately.
    pub fn buttons(self) -> Buttons {
        match self {
            Self::Center => Buttons::empty(),
            Self::Up => Buttons::DPAD_UP,
            Self::UpRight => Buttons::DPAD_UP | Buttons::DPAD_RIGHT,
            Self::Right => Buttons::DPAD_RIGHT,
            Self::DownRight => Buttons::DPAD_DOWN | Buttons::DPAD_RIGHT,
            Self::Down => Buttons::DPAD_DOWN,
            Self::DownLeft => Buttons::DPAD_DOWN | Buttons::DPAD_LEFT,
            Self::Left => Buttons::DPAD_LEFT,
            Self::UpLeft => Buttons::DPAD_UP | Buttons::DPAD_LEFT,
        }
    }

    /// Build a hat from direction flags (engine output after remapping).
    pub fn from_buttons(buttons: Buttons) -> Self {
        let x = i32::from(buttons.contains(Buttons::DPAD_RIGHT))
            - i32::from(buttons.contains(Buttons::DPAD_LEFT));
        let y = i32::from(buttons.contains(Buttons::DPAD_DOWN))
            - i32::from(buttons.contains(Buttons::DPAD_UP));
        Self::from_xy(x, y)
    }

    /// Build a hat from x (right +) / y (down +) coordinates — the common
    /// mapping for evdev ABS_HAT0X/Y and DPAD flags.
    pub fn from_xy(x: i32, y: i32) -> Self {
        match (x.signum(), y.signum()) {
            (0, -1) => Self::Up,
            (1, -1) => Self::UpRight,
            (1, 0) => Self::Right,
            (1, 1) => Self::DownRight,
            (0, 1) => Self::Down,
            (-1, 1) => Self::DownLeft,
            (-1, 0) => Self::Left,
            (-1, -1) => Self::UpLeft,
            _ => Self::Center,
        }
    }

    /// Canonical direction name (matches the UI/IPC representation).
    pub fn name(self) -> &'static str {
        match self {
            Self::Center => "Center",
            Self::Up => "Up",
            Self::UpRight => "UpRight",
            Self::Right => "Right",
            Self::DownRight => "DownRight",
            Self::Down => "Down",
            Self::DownLeft => "DownLeft",
            Self::Left => "Left",
            Self::UpLeft => "UpLeft",
        }
    }

    /// Hat coordinates: x — right +, y — down + (as in evdev).
    pub fn xy(self) -> (i32, i32) {
        match self {
            Self::Center => (0, 0),
            Self::Up => (0, -1),
            Self::UpRight => (1, -1),
            Self::Right => (1, 0),
            Self::DownRight => (1, 1),
            Self::Down => (0, 1),
            Self::DownLeft => (-1, 1),
            Self::Left => (-1, 0),
            Self::UpLeft => (-1, -1),
        }
    }
}

impl Hat {
    /// Decodes a 4-bit hat (1=Up, 2=Right, 4=Down, 8=Left).
    pub fn from_nibble(n: u8) -> Hat {
        match n & 0x0F {
            1 => Hat::Up,
            3 => Hat::UpRight,
            2 => Hat::Right,
            6 => Hat::DownRight,
            4 => Hat::Down,
            12 => Hat::DownLeft,
            8 => Hat::Left,
            9 => Hat::UpLeft,
            _ => Hat::Center,
        }
    }
}

impl std::fmt::Display for Hat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DeviceState {
    pub buttons: Buttons,
    pub hat: Hat,
    pub lx: i16,
    pub ly: i16,
    pub rx: i16,
    pub ry: i16,
    pub lt: u8,
    pub rt: u8,
    /// Gyroscope, °/s (per-model scales — calibration, Phase 0).
    pub gyro: [f32; 3],
    /// Accelerometer, g.
    pub accel: [f32; 3],
    /// Battery level 0..5 (6 = charging), if known.
    pub battery: Option<u8>,
    pub timestamp_ms: u64,
}

impl Default for DeviceState {
    fn default() -> Self {
        Self {
            buttons: Buttons::empty(),
            hat: Hat::Center,
            lx: 0,
            ly: 0,
            rx: 0,
            ry: 0,
            lt: 0,
            rt: 0,
            gyro: [0.0; 3],
            accel: [0.0; 3],
            battery: None,
            timestamp_ms: 0,
        }
    }
}

/// Normalizes an 8-bit stick (center 0x7f) to i16, like SDL.
pub fn remap_stick(v: u8) -> i16 {
    ((v as i32 * 257) - 32768).clamp(-32768, 32767) as i16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hat_name_and_display() {
        assert_eq!(Hat::UpRight.name(), "UpRight");
        assert_eq!(Hat::Center.to_string(), "Center");
        for (n, hat) in [(1, Hat::Up), (3, Hat::UpRight), (2, Hat::Right)] {
            assert_eq!(Hat::from_nibble(n), hat);
            assert_eq!(Hat::from_nibble(n).to_string(), hat.name());
            assert_eq!(Hat::from_xy(hat.xy().0, hat.xy().1), hat);
        }
        // Raw evdev values need not be -1/0/1: only the sign matters.
        assert_eq!(Hat::from_xy(0, i32::MIN), Hat::Up);
        assert_eq!(Hat::from_xy(5, 7), Hat::DownRight);
    }

    #[test]
    fn hat_decoding() {
        assert_eq!(Hat::from_nibble(0), Hat::Center);
        assert_eq!(Hat::from_nibble(1), Hat::Up);
        assert_eq!(Hat::from_nibble(2), Hat::Right);
        assert_eq!(Hat::from_nibble(4), Hat::Down);
        assert_eq!(Hat::from_nibble(8), Hat::Left);
        assert_eq!(Hat::from_nibble(3), Hat::UpRight);
        assert_eq!(Hat::from_nibble(15), Hat::Center);
    }

    #[test]
    fn stick_remap_center_and_extremes() {
        assert_eq!(remap_stick(0x7f), -129);
        assert_eq!(remap_stick(0), -32768);
        assert_eq!(remap_stick(255), 32767);
    }
}
