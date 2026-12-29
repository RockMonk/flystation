//! evdev-style key/button codes → Windows virtual-key codes (pure mapping).
//!
//! Compiled on every OS so the table is unit-testable on Linux too. The
//! Windows SendInput backend (`windows::sendinput`) is the only consumer.
//! The canonical code lists live in `vdev` (`KEY_NAMES`, `MOUSE_BUTTON_NAMES`);
//! the tests assert that every canonical key has a mapping.

/// evdev key code → (Windows VK, extended-key flag).
/// Extended keys (arrows, navigation cluster, right Ctrl/Alt, Win) need
/// `KEYEVENTF_EXTENDEDKEY` so apps distinguish them from the numpad.
pub fn evdev_to_vk(code: &str) -> Option<(u16, bool)> {
    let (vk, ext) = match code {
        "KEY_ESC" => (0x1B, false),
        "KEY_1" => (0x31, false),
        "KEY_2" => (0x32, false),
        "KEY_3" => (0x33, false),
        "KEY_4" => (0x34, false),
        "KEY_5" => (0x35, false),
        "KEY_6" => (0x36, false),
        "KEY_7" => (0x37, false),
        "KEY_8" => (0x38, false),
        "KEY_9" => (0x39, false),
        "KEY_0" => (0x30, false),
        "KEY_MINUS" => (0xBD, false), // VK_OEM_MINUS
        "KEY_EQUAL" => (0xBB, false), // VK_OEM_PLUS
        "KEY_BACKSPACE" => (0x08, false),
        "KEY_TAB" => (0x09, false),
        "KEY_Q" => (0x51, false),
        "KEY_W" => (0x57, false),
        "KEY_E" => (0x45, false),
        "KEY_R" => (0x52, false),
        "KEY_T" => (0x54, false),
        "KEY_Y" => (0x59, false),
        "KEY_U" => (0x55, false),
        "KEY_I" => (0x49, false),
        "KEY_O" => (0x4F, false),
        "KEY_P" => (0x50, false),
        "KEY_LEFTBRACE" => (0xDB, false),  // VK_OEM_4
        "KEY_RIGHTBRACE" => (0xDD, false), // VK_OEM_6
        "KEY_ENTER" => (0x0D, false),
        "KEY_LEFTCTRL" => (0xA2, false),
        "KEY_A" => (0x41, false),
        "KEY_S" => (0x53, false),
        "KEY_D" => (0x44, false),
        "KEY_F" => (0x46, false),
        "KEY_G" => (0x47, false),
        "KEY_H" => (0x48, false),
        "KEY_J" => (0x4A, false),
        "KEY_K" => (0x4B, false),
        "KEY_L" => (0x4C, false),
        "KEY_SEMICOLON" => (0xBA, false),  // VK_OEM_1
        "KEY_APOSTROPHE" => (0xDE, false), // VK_OEM_7
        "KEY_GRAVE" => (0xC0, false),      // VK_OEM_3
        "KEY_LEFTSHIFT" => (0xA0, false),
        "KEY_BACKSLASH" => (0xDC, false), // VK_OEM_5
        "KEY_Z" => (0x5A, false),
        "KEY_X" => (0x58, false),
        "KEY_C" => (0x43, false),
        "KEY_V" => (0x56, false),
        "KEY_B" => (0x42, false),
        "KEY_N" => (0x4E, false),
        "KEY_M" => (0x4D, false),
        "KEY_COMMA" => (0xBC, false), // VK_OEM_COMMA
        "KEY_DOT" => (0xBE, false),   // VK_OEM_PERIOD
        "KEY_SLASH" => (0xBF, false), // VK_OEM_2
        "KEY_RIGHTSHIFT" => (0xA1, false),
        "KEY_LEFTALT" => (0xA4, false), // VK_LMENU
        "KEY_SPACE" => (0x20, false),
        "KEY_CAPSLOCK" => (0x14, false),
        "KEY_F1" => (0x70, false),
        "KEY_F2" => (0x71, false),
        "KEY_F3" => (0x72, false),
        "KEY_F4" => (0x73, false),
        "KEY_F5" => (0x74, false),
        "KEY_F6" => (0x75, false),
        "KEY_F7" => (0x76, false),
        "KEY_F8" => (0x77, false),
        "KEY_F9" => (0x78, false),
        "KEY_F10" => (0x79, false),
        "KEY_F11" => (0x7A, false),
        "KEY_F12" => (0x7B, false),
        "KEY_RIGHTCTRL" => (0xA3, true),
        "KEY_RIGHTALT" => (0xA5, true), // VK_RMENU
        "KEY_HOME" => (0x24, true),
        "KEY_UP" => (0x26, true),
        "KEY_PAGEUP" => (0x21, true),
        "KEY_LEFT" => (0x25, true),
        "KEY_RIGHT" => (0x27, true),
        "KEY_END" => (0x23, true),
        "KEY_DOWN" => (0x28, true),
        "KEY_PAGEDOWN" => (0x22, true),
        "KEY_INSERT" => (0x2D, true),
        "KEY_DELETE" => (0x2E, true),
        "KEY_LEFTMETA" => (0x5B, true),    // VK_LWIN
        "KEY_RIGHTMETA" => (0x5C, true),   // VK_RWIN
        "KEY_KP0" => (0x60, false),        // VK_NUMPAD0
        "KEY_KP1" => (0x61, false),        // VK_NUMPAD1
        "KEY_KP2" => (0x62, false),        // VK_NUMPAD2
        "KEY_KP3" => (0x63, false),        // VK_NUMPAD3
        "KEY_KP4" => (0x64, false),        // VK_NUMPAD4
        "KEY_KP5" => (0x65, false),        // VK_NUMPAD5
        "KEY_KP6" => (0x66, false),        // VK_NUMPAD6
        "KEY_KP7" => (0x67, false),        // VK_NUMPAD7
        "KEY_KP8" => (0x68, false),        // VK_NUMPAD8
        "KEY_KP9" => (0x69, false),        // VK_NUMPAD9
        "KEY_KPDOT" => (0x6E, false),      // VK_DECIMAL
        "KEY_KPPLUS" => (0x6B, false),     // VK_ADD
        "KEY_KPMINUS" => (0x6D, false),    // VK_SUBTRACT
        "KEY_KPASTERISK" => (0x6A, false), // VK_MULTIPLY
        "KEY_KPSLASH" => (0x6F, false),    // VK_DIVIDE
        "KEY_KPENTER" => (0x0D, true),     // VK_RETURN, extended — numpad Enter
        "KEY_NUMLOCK" => (0x90, false),    // VK_NUMLOCK
        _ => return None,
    };
    Some((vk, ext))
}

/// Mouse button code → index into the SendInput button flag table
/// (left, right, middle, X1=side, X2=extra). The wheel pseudo-buttons
/// (`BTN_WHEEL_UP/DOWN`) are not buttons: the backend translates a press
/// into one wheel click and ignores the release (same as Linux REL_WHEEL).
pub fn mouse_button_index(button: &str) -> Option<usize> {
    match button {
        "BTN_LEFT" => Some(0),
        "BTN_RIGHT" => Some(1),
        "BTN_MIDDLE" => Some(2),
        "BTN_SIDE" => Some(3),
        "BTN_EXTRA" => Some(4),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_canonical_key_has_a_vk() {
        for name in vdev::KEY_NAMES {
            assert!(evdev_to_vk(name).is_some(), "нет VK для {name}");
        }
    }

    #[test]
    fn unknown_codes_are_rejected() {
        assert!(evdev_to_vk("KEY_VOLUMEUP").is_none());
        assert!(evdev_to_vk("").is_none());
        assert!(evdev_to_vk("VK_A").is_none());
        assert!(mouse_button_index("BTN_FOO").is_none());
        assert!(mouse_button_index("BTN_WHEEL_UP").is_none());
    }

    #[test]
    fn every_canonical_mouse_button_except_wheel_has_an_index() {
        for name in vdev::MOUSE_BUTTON_NAMES {
            if name.starts_with("BTN_WHEEL") {
                assert!(mouse_button_index(name).is_none());
            } else {
                assert!(mouse_button_index(name).is_some(), "нет индекса для {name}");
            }
        }
    }

    #[test]
    fn letters_and_digits_are_ascii_vks() {
        assert_eq!(evdev_to_vk("KEY_A"), Some((0x41, false)));
        assert_eq!(evdev_to_vk("KEY_Z"), Some((0x5A, false)));
        assert_eq!(evdev_to_vk("KEY_0"), Some((0x30, false)));
        assert_eq!(evdev_to_vk("KEY_9"), Some((0x39, false)));
    }

    #[test]
    fn navigation_and_right_modifiers_are_extended() {
        for code in [
            "KEY_UP",
            "KEY_DOWN",
            "KEY_LEFT",
            "KEY_RIGHT",
            "KEY_HOME",
            "KEY_END",
            "KEY_PAGEUP",
            "KEY_PAGEDOWN",
            "KEY_INSERT",
            "KEY_DELETE",
            "KEY_RIGHTCTRL",
            "KEY_RIGHTALT",
            "KEY_LEFTMETA",
            "KEY_RIGHTMETA",
        ] {
            assert_eq!(evdev_to_vk(code).map(|(_, ext)| ext), Some(true), "{code}");
        }
        // Left modifiers are NOT extended.
        for code in ["KEY_LEFTCTRL", "KEY_LEFTALT", "KEY_LEFTSHIFT"] {
            assert_eq!(evdev_to_vk(code).map(|(_, ext)| ext), Some(false), "{code}");
        }
    }

    #[test]
    fn vk_values_are_unique_per_code() {
        // Distinct canonical keys must not collide on the same VK+ext pair
        // (a collision would make two profile keys indistinguishable).
        let mut seen = std::collections::HashSet::new();
        for name in vdev::KEY_NAMES {
            let pair = evdev_to_vk(name).unwrap();
            assert!(seen.insert(pair), "дубликат VK для {name}: {pair:?}");
        }
    }
}
