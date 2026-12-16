//! Virtual keyboard and mouse via Win32 `SendInput` (Windows port, W2).
//!
//! No device handle is needed: SendInput injects into the system input
//! stream. Key codes are the canonical evdev strings from `vdev::KEY_NAMES`,
//! translated by the pure `win_keymap` table (unit-tested on every OS).

use crate::win_keymap::{evdev_to_vk, mouse_button_index};
use crate::{PlatformError, VirtualKeyboard, VirtualMouse};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN,
    MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
    MOUSEEVENTF_WHEEL, MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, MOUSEINPUT,
};

/// XBUTTON1/XBUTTON2 identifiers for MOUSEEVENTF_XDOWN/XUP (mouseData).
const XBUTTON1: u32 = 0x0001;
const XBUTTON2: u32 = 0x0002;

/// One wheel click in Windows units (WHEEL_DELTA). The engine's wheel delta
/// is in clicks (Linux REL_WHEEL semantics), so it is scaled by 120.
const WHEEL_DELTA: i32 = 120;

fn inject(input: INPUT) -> Result<(), PlatformError> {
    // SAFETY: `input` is a fully initialized INPUT of the correct variant;
    // cbSize is the size of the INPUT struct as required by SendInput.
    let sent = unsafe { SendInput(1, &input, std::mem::size_of::<INPUT>() as i32) };
    if sent == 1 {
        Ok(())
    } else {
        Err(PlatformError::Io(std::io::Error::last_os_error()))
    }
}

pub struct SendInputKeyboard;

impl VirtualKeyboard for SendInputKeyboard {
    fn send_key(&mut self, code: &str, pressed: bool) -> Result<(), PlatformError> {
        let (vk, extended) = evdev_to_vk(code).ok_or_else(|| {
            PlatformError::Other(format!("неизвестный код клавиши для SendInput: {code}"))
        })?;
        let mut flags = 0u32;
        if !pressed {
            flags |= KEYEVENTF_KEYUP;
        }
        if extended {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        inject(INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        })
    }
}

/// (down, up) flags and the XBUTTON data for the five real mouse buttons,
/// indexed by `win_keymap::mouse_button_index`.
const MOUSE_FLAGS: [(u32, u32, u32); 5] = [
    (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, 0),
    (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, 0),
    (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, 0),
    (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, XBUTTON1),
    (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, XBUTTON2),
];

pub struct SendInputMouse;

impl SendInputMouse {
    fn mouse_input(dx: i32, dy: i32, data: u32, flags: u32) -> INPUT {
        INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx,
                    dy,
                    mouseData: data,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }
}

impl VirtualMouse for SendInputMouse {
    fn send_button(&mut self, button: &str, pressed: bool) -> Result<(), PlatformError> {
        // Wheel pseudo-buttons: a press is one wheel click, a release sends
        // nothing (mirrors the Linux REL_WHEEL semantics).
        match button {
            "BTN_WHEEL_UP" => {
                return if pressed { self.wheel(1) } else { Ok(()) };
            }
            "BTN_WHEEL_DOWN" => {
                return if pressed { self.wheel(-1) } else { Ok(()) };
            }
            _ => {}
        }
        let idx = mouse_button_index(button).ok_or_else(|| {
            PlatformError::Other(format!("неизвестная кнопка мыши для SendInput: {button}"))
        })?;
        let (down, up, data) = MOUSE_FLAGS[idx];
        inject(Self::mouse_input(
            0,
            0,
            data,
            if pressed { down } else { up },
        ))
    }

    fn move_by(&mut self, dx: i32, dy: i32) -> Result<(), PlatformError> {
        // Screen coordinates grow downwards, same as the engine's deltas.
        inject(Self::mouse_input(dx, dy, 0, MOUSEEVENTF_MOVE))
    }

    fn wheel(&mut self, delta: i32) -> Result<(), PlatformError> {
        inject(Self::mouse_input(
            0,
            0,
            (delta * WHEEL_DELTA) as u32,
            MOUSEEVENTF_WHEEL,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Tests must not inject real input into the desktop session: only
    // creation and the unknown-code error paths are exercised here.

    #[test]
    fn unknown_key_is_an_error_before_any_injection() {
        let mut kb = SendInputKeyboard;
        assert!(kb.send_key("KEY_VOLUMEUP", true).is_err());
        assert!(kb.send_key("", false).is_err());
    }

    #[test]
    fn unknown_mouse_button_is_an_error() {
        let mut mouse = SendInputMouse;
        assert!(mouse.send_button("BTN_FOO", true).is_err());
    }

    #[test]
    fn wheel_release_is_a_noop() {
        let mut mouse = SendInputMouse;
        assert!(mouse.send_button("BTN_WHEEL_UP", false).is_ok());
        assert!(mouse.send_button("BTN_WHEEL_DOWN", false).is_ok());
    }
}
