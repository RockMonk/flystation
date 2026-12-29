//! Cross-platform virtual device models (layouts, axes, buttons).
//!
//! Actual output goes through `platform::output` (uinput/uhid on Linux, ViGEm on Windows).

/// Virtual pad model. Only Xbox360 is implemented (uinput,
/// Xbox evdev layout). The other variants are reserved for future
/// uhid backends (DS4/Switch Pro with gyro is a separate core task):
/// backends must return an error for an unimplemented model instead
/// of silently substituting Xbox360 (audit P2, stage 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PadModel {
    Xbox360,
    XboxOne,
    DualShock4,
    SwitchPro,
}

// HID descriptors and axis/button mappings for models other than Xbox360
// will arrive together with their uhid backends; until then create_pad
// returns an error for them (see PadModel).

/// Canonical list of keys supported by the virtual keyboard.
/// The single source of truth for profile validation (input-engine),
/// the codes advertised via uinput (platform) and the UI lists. Codes are evdev strings.
pub const KEY_NAMES: &[&str] = &[
    "KEY_ESC",
    "KEY_1",
    "KEY_2",
    "KEY_3",
    "KEY_4",
    "KEY_5",
    "KEY_6",
    "KEY_7",
    "KEY_8",
    "KEY_9",
    "KEY_0",
    "KEY_MINUS",
    "KEY_EQUAL",
    "KEY_BACKSPACE",
    "KEY_TAB",
    "KEY_Q",
    "KEY_W",
    "KEY_E",
    "KEY_R",
    "KEY_T",
    "KEY_Y",
    "KEY_U",
    "KEY_I",
    "KEY_O",
    "KEY_P",
    "KEY_LEFTBRACE",
    "KEY_RIGHTBRACE",
    "KEY_ENTER",
    "KEY_LEFTCTRL",
    "KEY_A",
    "KEY_S",
    "KEY_D",
    "KEY_F",
    "KEY_G",
    "KEY_H",
    "KEY_J",
    "KEY_K",
    "KEY_L",
    "KEY_SEMICOLON",
    "KEY_APOSTROPHE",
    "KEY_GRAVE",
    "KEY_LEFTSHIFT",
    "KEY_BACKSLASH",
    "KEY_Z",
    "KEY_X",
    "KEY_C",
    "KEY_V",
    "KEY_B",
    "KEY_N",
    "KEY_M",
    "KEY_COMMA",
    "KEY_DOT",
    "KEY_SLASH",
    "KEY_RIGHTSHIFT",
    "KEY_LEFTALT",
    "KEY_SPACE",
    "KEY_CAPSLOCK",
    "KEY_F1",
    "KEY_F2",
    "KEY_F3",
    "KEY_F4",
    "KEY_F5",
    "KEY_F6",
    "KEY_F7",
    "KEY_F8",
    "KEY_F9",
    "KEY_F10",
    "KEY_F11",
    "KEY_F12",
    "KEY_RIGHTCTRL",
    "KEY_RIGHTALT",
    "KEY_HOME",
    "KEY_UP",
    "KEY_PAGEUP",
    "KEY_LEFT",
    "KEY_RIGHT",
    "KEY_END",
    "KEY_DOWN",
    "KEY_PAGEDOWN",
    "KEY_INSERT",
    "KEY_DELETE",
    "KEY_LEFTMETA",
    "KEY_RIGHTMETA",
    "KEY_KP0",
    "KEY_KP1",
    "KEY_KP2",
    "KEY_KP3",
    "KEY_KP4",
    "KEY_KP5",
    "KEY_KP6",
    "KEY_KP7",
    "KEY_KP8",
    "KEY_KP9",
    "KEY_KPDOT",
    "KEY_KPPLUS",
    "KEY_KPMINUS",
    "KEY_KPASTERISK",
    "KEY_KPSLASH",
    "KEY_KPENTER",
    "KEY_NUMLOCK",
];

/// Canonical list of mouse buttons supported by the virtual mouse.
/// `BTN_WHEEL_UP`/`BTN_WHEEL_DOWN` are scroll pseudo-buttons: a press
/// produces one wheel click (REL_WHEEL ±1), a release sends nothing.
pub const MOUSE_BUTTON_NAMES: &[&str] = &[
    "BTN_LEFT",
    "BTN_RIGHT",
    "BTN_MIDDLE",
    "BTN_SIDE",
    "BTN_EXTRA",
    "BTN_WHEEL_UP",
    "BTN_WHEEL_DOWN",
];

pub fn is_supported_key(name: &str) -> bool {
    KEY_NAMES.contains(&name)
}

pub fn is_supported_mouse_button(name: &str) -> bool {
    MOUSE_BUTTON_NAMES.contains(&name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_and_mouse_lists_are_unique() {
        let mut keys: Vec<&str> = KEY_NAMES.to_vec();
        keys.sort_unstable();
        let before = keys.len();
        keys.dedup();
        assert_eq!(before, keys.len());
        assert!(is_supported_key("KEY_A"));
        assert!(!is_supported_key("KEY_VOLUMEUP"));
        assert!(is_supported_mouse_button("BTN_LEFT"));
        assert!(is_supported_mouse_button("BTN_WHEEL_UP"));
        assert!(is_supported_mouse_button("BTN_WHEEL_DOWN"));
        assert!(!is_supported_mouse_button("BTN_FOO"));
    }
}
