//! Mapping of iced physical keys (`key::Physical`) to the engine's string
//! codes (`KEY_*`) understood by `platform::parse_key_code`.
//! Used for key recording by pressing: the user presses a key,
//! and the UI stores the physical code rather than the layout character.

use iced::keyboard::key::{Code, Physical};

/// Physical key → `KEY_*` code; `None` if the engine's virtual keyboard
/// does not declare such a key.
pub fn key_code(physical: Physical) -> Option<&'static str> {
    let Physical::Code(code) = physical else {
        return None;
    };
    Some(match code {
        Code::Escape => "KEY_ESC",
        Code::Digit1 => "KEY_1",
        Code::Digit2 => "KEY_2",
        Code::Digit3 => "KEY_3",
        Code::Digit4 => "KEY_4",
        Code::Digit5 => "KEY_5",
        Code::Digit6 => "KEY_6",
        Code::Digit7 => "KEY_7",
        Code::Digit8 => "KEY_8",
        Code::Digit9 => "KEY_9",
        Code::Digit0 => "KEY_0",
        Code::Minus => "KEY_MINUS",
        Code::Equal => "KEY_EQUAL",
        Code::Backspace => "KEY_BACKSPACE",
        Code::Tab => "KEY_TAB",
        Code::KeyQ => "KEY_Q",
        Code::KeyW => "KEY_W",
        Code::KeyE => "KEY_E",
        Code::KeyR => "KEY_R",
        Code::KeyT => "KEY_T",
        Code::KeyY => "KEY_Y",
        Code::KeyU => "KEY_U",
        Code::KeyI => "KEY_I",
        Code::KeyO => "KEY_O",
        Code::KeyP => "KEY_P",
        Code::BracketLeft => "KEY_LEFTBRACE",
        Code::BracketRight => "KEY_RIGHTBRACE",
        Code::Enter => "KEY_ENTER",
        Code::ControlLeft => "KEY_LEFTCTRL",
        Code::KeyA => "KEY_A",
        Code::KeyS => "KEY_S",
        Code::KeyD => "KEY_D",
        Code::KeyF => "KEY_F",
        Code::KeyG => "KEY_G",
        Code::KeyH => "KEY_H",
        Code::KeyJ => "KEY_J",
        Code::KeyK => "KEY_K",
        Code::KeyL => "KEY_L",
        Code::Semicolon => "KEY_SEMICOLON",
        Code::Quote => "KEY_APOSTROPHE",
        Code::Backquote => "KEY_GRAVE",
        Code::ShiftLeft => "KEY_LEFTSHIFT",
        Code::Backslash => "KEY_BACKSLASH",
        Code::KeyZ => "KEY_Z",
        Code::KeyX => "KEY_X",
        Code::KeyC => "KEY_C",
        Code::KeyV => "KEY_V",
        Code::KeyB => "KEY_B",
        Code::KeyN => "KEY_N",
        Code::KeyM => "KEY_M",
        Code::Comma => "KEY_COMMA",
        Code::Period => "KEY_DOT",
        Code::Slash => "KEY_SLASH",
        Code::ShiftRight => "KEY_RIGHTSHIFT",
        Code::AltLeft => "KEY_LEFTALT",
        Code::Space => "KEY_SPACE",
        Code::CapsLock => "KEY_CAPSLOCK",
        Code::F1 => "KEY_F1",
        Code::F2 => "KEY_F2",
        Code::F3 => "KEY_F3",
        Code::F4 => "KEY_F4",
        Code::F5 => "KEY_F5",
        Code::F6 => "KEY_F6",
        Code::F7 => "KEY_F7",
        Code::F8 => "KEY_F8",
        Code::F9 => "KEY_F9",
        Code::F10 => "KEY_F10",
        Code::F11 => "KEY_F11",
        Code::F12 => "KEY_F12",
        Code::ControlRight => "KEY_RIGHTCTRL",
        Code::AltRight => "KEY_RIGHTALT",
        Code::Home => "KEY_HOME",
        Code::ArrowUp => "KEY_UP",
        Code::PageUp => "KEY_PAGEUP",
        Code::ArrowLeft => "KEY_LEFT",
        Code::ArrowRight => "KEY_RIGHT",
        Code::End => "KEY_END",
        Code::ArrowDown => "KEY_DOWN",
        Code::PageDown => "KEY_PAGEDOWN",
        Code::Insert => "KEY_INSERT",
        Code::Delete => "KEY_DELETE",
        Code::SuperLeft => "KEY_LEFTMETA",
        Code::SuperRight => "KEY_RIGHTMETA",
        Code::Numpad0 => "KEY_KP0",
        Code::Numpad1 => "KEY_KP1",
        Code::Numpad2 => "KEY_KP2",
        Code::Numpad3 => "KEY_KP3",
        Code::Numpad4 => "KEY_KP4",
        Code::Numpad5 => "KEY_KP5",
        Code::Numpad6 => "KEY_KP6",
        Code::Numpad7 => "KEY_KP7",
        Code::Numpad8 => "KEY_KP8",
        Code::Numpad9 => "KEY_KP9",
        Code::NumpadDecimal => "KEY_KPDOT",
        Code::NumpadAdd => "KEY_KPPLUS",
        Code::NumpadSubtract => "KEY_KPMINUS",
        Code::NumpadMultiply => "KEY_KPASTERISK",
        Code::NumpadDivide => "KEY_KPSLASH",
        Code::NumpadEnter => "KEY_KPENTER",
        Code::NumLock => "KEY_NUMLOCK",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_letters_arrows_and_function_keys() {
        assert_eq!(key_code(Physical::Code(Code::KeyA)), Some("KEY_A"));
        assert_eq!(key_code(Physical::Code(Code::ArrowUp)), Some("KEY_UP"));
        assert_eq!(key_code(Physical::Code(Code::F5)), Some("KEY_F5"));
        assert_eq!(key_code(Physical::Code(Code::Digit0)), Some("KEY_0"));
    }

    #[test]
    fn maps_numpad_keys() {
        assert_eq!(key_code(Physical::Code(Code::Numpad0)), Some("KEY_KP0"));
        assert_eq!(key_code(Physical::Code(Code::Numpad9)), Some("KEY_KP9"));
        assert_eq!(
            key_code(Physical::Code(Code::NumpadDecimal)),
            Some("KEY_KPDOT")
        );
        assert_eq!(
            key_code(Physical::Code(Code::NumpadAdd)),
            Some("KEY_KPPLUS")
        );
        assert_eq!(
            key_code(Physical::Code(Code::NumpadSubtract)),
            Some("KEY_KPMINUS")
        );
        assert_eq!(
            key_code(Physical::Code(Code::NumpadMultiply)),
            Some("KEY_KPASTERISK")
        );
        assert_eq!(
            key_code(Physical::Code(Code::NumpadDivide)),
            Some("KEY_KPSLASH")
        );
        assert_eq!(
            key_code(Physical::Code(Code::NumpadEnter)),
            Some("KEY_KPENTER")
        );
        assert_eq!(key_code(Physical::Code(Code::NumLock)), Some("KEY_NUMLOCK"));
    }

    #[test]
    fn unsupported_keys_are_none() {
        assert_eq!(key_code(Physical::Code(Code::NumpadClear)), None);
    }
}
