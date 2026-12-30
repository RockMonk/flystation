//! Virtual output devices: uinput gamepad, keyboard and mouse.

use crate::{
    OutputBackend, PhysicalMouse, PlatformError, VirtualKeyboard, VirtualMouse, VirtualPad,
};
use evdev::uinput::VirtualDevice;
use evdev::{AttributeSet, BusType, EventType, InputEvent, InputId, KeyCode, RelativeAxisCode};

use super::{LinuxPad, LinuxPhysicalMouse, LinuxSwitchPad};

pub struct LinuxOutput;

impl OutputBackend for LinuxOutput {
    fn create_pad(&self, model: vdev::PadModel) -> Result<Box<dyn VirtualPad>, PlatformError> {
        // Xbox360 — uinput, SwitchPro — uhid (057e:2009, reports 0x30/0x21,
        // host subcommands and HD rumble). Other models must not be silently
        // substituted with implemented ones (audit P2).
        match model {
            vdev::PadModel::Xbox360 => {
                let pad = LinuxPad::new().map_err(PlatformError::Io)?;
                Ok(Box::new(pad))
            }
            vdev::PadModel::SwitchPro => {
                let pad = LinuxSwitchPad::new().map_err(PlatformError::Io)?;
                Ok(Box::new(pad))
            }
            other => Err(PlatformError::Other(format!(
                "виртуальный пад {other:?} пока не реализован: доступны Xbox360 и SwitchPro"
            ))),
        }
    }

    fn create_keyboard(&self) -> Result<Box<dyn VirtualKeyboard>, PlatformError> {
        let kb = LinuxKeyboard::new().map_err(PlatformError::Io)?;
        Ok(Box::new(kb))
    }

    fn create_mouse(&self) -> Result<Box<dyn VirtualMouse>, PlatformError> {
        let mouse = LinuxMouse::new().map_err(PlatformError::Io)?;
        Ok(Box::new(mouse))
    }

    fn create_physical_mouse(&self) -> Result<Box<dyn PhysicalMouse>, PlatformError> {
        let mouse = LinuxPhysicalMouse::new().map_err(PlatformError::Io)?;
        Ok(Box::new(mouse))
    }
}

/// Engine string key code ("KEY_*") -> evdev KeyCode.
/// Letters, digits, F1-F12, modifiers, arrows and special keys are supported.
pub fn parse_key_code(name: &str) -> Option<KeyCode> {
    Some(match name {
        "KEY_ESC" => KeyCode::KEY_ESC,
        "KEY_1" => KeyCode::KEY_1,
        "KEY_2" => KeyCode::KEY_2,
        "KEY_3" => KeyCode::KEY_3,
        "KEY_4" => KeyCode::KEY_4,
        "KEY_5" => KeyCode::KEY_5,
        "KEY_6" => KeyCode::KEY_6,
        "KEY_7" => KeyCode::KEY_7,
        "KEY_8" => KeyCode::KEY_8,
        "KEY_9" => KeyCode::KEY_9,
        "KEY_0" => KeyCode::KEY_0,
        "KEY_MINUS" => KeyCode::KEY_MINUS,
        "KEY_EQUAL" => KeyCode::KEY_EQUAL,
        "KEY_BACKSPACE" => KeyCode::KEY_BACKSPACE,
        "KEY_TAB" => KeyCode::KEY_TAB,
        "KEY_Q" => KeyCode::KEY_Q,
        "KEY_W" => KeyCode::KEY_W,
        "KEY_E" => KeyCode::KEY_E,
        "KEY_R" => KeyCode::KEY_R,
        "KEY_T" => KeyCode::KEY_T,
        "KEY_Y" => KeyCode::KEY_Y,
        "KEY_U" => KeyCode::KEY_U,
        "KEY_I" => KeyCode::KEY_I,
        "KEY_O" => KeyCode::KEY_O,
        "KEY_P" => KeyCode::KEY_P,
        "KEY_LEFTBRACE" => KeyCode::KEY_LEFTBRACE,
        "KEY_RIGHTBRACE" => KeyCode::KEY_RIGHTBRACE,
        "KEY_ENTER" => KeyCode::KEY_ENTER,
        "KEY_LEFTCTRL" => KeyCode::KEY_LEFTCTRL,
        "KEY_A" => KeyCode::KEY_A,
        "KEY_S" => KeyCode::KEY_S,
        "KEY_D" => KeyCode::KEY_D,
        "KEY_F" => KeyCode::KEY_F,
        "KEY_G" => KeyCode::KEY_G,
        "KEY_H" => KeyCode::KEY_H,
        "KEY_J" => KeyCode::KEY_J,
        "KEY_K" => KeyCode::KEY_K,
        "KEY_L" => KeyCode::KEY_L,
        "KEY_SEMICOLON" => KeyCode::KEY_SEMICOLON,
        "KEY_APOSTROPHE" => KeyCode::KEY_APOSTROPHE,
        "KEY_GRAVE" => KeyCode::KEY_GRAVE,
        "KEY_LEFTSHIFT" => KeyCode::KEY_LEFTSHIFT,
        "KEY_BACKSLASH" => KeyCode::KEY_BACKSLASH,
        "KEY_Z" => KeyCode::KEY_Z,
        "KEY_X" => KeyCode::KEY_X,
        "KEY_C" => KeyCode::KEY_C,
        "KEY_V" => KeyCode::KEY_V,
        "KEY_B" => KeyCode::KEY_B,
        "KEY_N" => KeyCode::KEY_N,
        "KEY_M" => KeyCode::KEY_M,
        "KEY_COMMA" => KeyCode::KEY_COMMA,
        "KEY_DOT" => KeyCode::KEY_DOT,
        "KEY_SLASH" => KeyCode::KEY_SLASH,
        "KEY_RIGHTSHIFT" => KeyCode::KEY_RIGHTSHIFT,
        "KEY_LEFTALT" => KeyCode::KEY_LEFTALT,
        "KEY_SPACE" => KeyCode::KEY_SPACE,
        "KEY_CAPSLOCK" => KeyCode::KEY_CAPSLOCK,
        "KEY_F1" => KeyCode::KEY_F1,
        "KEY_F2" => KeyCode::KEY_F2,
        "KEY_F3" => KeyCode::KEY_F3,
        "KEY_F4" => KeyCode::KEY_F4,
        "KEY_F5" => KeyCode::KEY_F5,
        "KEY_F6" => KeyCode::KEY_F6,
        "KEY_F7" => KeyCode::KEY_F7,
        "KEY_F8" => KeyCode::KEY_F8,
        "KEY_F9" => KeyCode::KEY_F9,
        "KEY_F10" => KeyCode::KEY_F10,
        "KEY_F11" => KeyCode::KEY_F11,
        "KEY_F12" => KeyCode::KEY_F12,
        "KEY_RIGHTCTRL" => KeyCode::KEY_RIGHTCTRL,
        "KEY_RIGHTALT" => KeyCode::KEY_RIGHTALT,
        "KEY_HOME" => KeyCode::KEY_HOME,
        "KEY_UP" => KeyCode::KEY_UP,
        "KEY_PAGEUP" => KeyCode::KEY_PAGEUP,
        "KEY_LEFT" => KeyCode::KEY_LEFT,
        "KEY_RIGHT" => KeyCode::KEY_RIGHT,
        "KEY_END" => KeyCode::KEY_END,
        "KEY_DOWN" => KeyCode::KEY_DOWN,
        "KEY_PAGEDOWN" => KeyCode::KEY_PAGEDOWN,
        "KEY_INSERT" => KeyCode::KEY_INSERT,
        "KEY_DELETE" => KeyCode::KEY_DELETE,
        "KEY_LEFTMETA" => KeyCode::KEY_LEFTMETA,
        "KEY_RIGHTMETA" => KeyCode::KEY_RIGHTMETA,
        "KEY_KP0" => KeyCode::KEY_KP0,
        "KEY_KP1" => KeyCode::KEY_KP1,
        "KEY_KP2" => KeyCode::KEY_KP2,
        "KEY_KP3" => KeyCode::KEY_KP3,
        "KEY_KP4" => KeyCode::KEY_KP4,
        "KEY_KP5" => KeyCode::KEY_KP5,
        "KEY_KP6" => KeyCode::KEY_KP6,
        "KEY_KP7" => KeyCode::KEY_KP7,
        "KEY_KP8" => KeyCode::KEY_KP8,
        "KEY_KP9" => KeyCode::KEY_KP9,
        "KEY_KPDOT" => KeyCode::KEY_KPDOT,
        "KEY_KPPLUS" => KeyCode::KEY_KPPLUS,
        "KEY_KPMINUS" => KeyCode::KEY_KPMINUS,
        "KEY_KPASTERISK" => KeyCode::KEY_KPASTERISK,
        "KEY_KPSLASH" => KeyCode::KEY_KPSLASH,
        "KEY_KPENTER" => KeyCode::KEY_KPENTER,
        "KEY_NUMLOCK" => KeyCode::KEY_NUMLOCK,
        _ => return None,
    })
}

/// All codes the virtual keyboard advertises to the kernel.
/// The list is the canonical vdev::KEY_NAMES (shared with profile validation).
pub fn keyboard_codes() -> Vec<KeyCode> {
    vdev::KEY_NAMES
        .iter()
        .filter_map(|n| parse_key_code(n))
        .collect()
}

/// Engine string mouse button code ("BTN_*") -> evdev KeyCode.
/// The wheel (`BTN_WHEEL_*`) is not a button but the REL_WHEEL axis: None here.
pub fn parse_mouse_button(name: &str) -> Option<KeyCode> {
    Some(match name {
        "BTN_LEFT" => KeyCode::BTN_LEFT,
        "BTN_RIGHT" => KeyCode::BTN_RIGHT,
        "BTN_MIDDLE" => KeyCode::BTN_MIDDLE,
        "BTN_SIDE" => KeyCode::BTN_SIDE,
        "BTN_EXTRA" => KeyCode::BTN_EXTRA,
        _ => return None,
    })
}

/// Wheel pseudo-buttons: a press is one scroll click, a release is
/// nothing. `None` means a regular mouse button.
pub fn wheel_delta(button: &str, pressed: bool) -> Option<i32> {
    match button {
        "BTN_WHEEL_UP" => Some(if pressed { 1 } else { 0 }),
        "BTN_WHEEL_DOWN" => Some(if pressed { -1 } else { 0 }),
        _ => None,
    }
}

pub struct LinuxKeyboard {
    dev: VirtualDevice,
}

impl LinuxKeyboard {
    pub fn new() -> std::io::Result<Self> {
        let mut keys = AttributeSet::<KeyCode>::new();
        for code in keyboard_codes() {
            keys.insert(code);
        }
        let dev = VirtualDevice::builder()?
            .name("FlyStation Virtual Keyboard")
            .input_id(InputId::new(BusType::BUS_VIRTUAL, 0xfeed, 0x0002, 1))
            .with_keys(&keys)?
            .build()?;
        tracing::info!("виртуальная клавиатура создана (uinput)");
        Ok(Self { dev })
    }
}

impl VirtualKeyboard for LinuxKeyboard {
    fn send_key(&mut self, code: &str, pressed: bool) -> Result<(), PlatformError> {
        let key = parse_key_code(code)
            .ok_or_else(|| PlatformError::Other(format!("неизвестный код клавиши: {code}")))?;
        self.dev
            .emit(&[InputEvent::new(EventType::KEY.0, key.0, i32::from(pressed))])
            .map_err(PlatformError::Io)
    }
}

pub struct LinuxMouse {
    dev: VirtualDevice,
}

impl LinuxMouse {
    pub fn new() -> std::io::Result<Self> {
        let mut keys = AttributeSet::<KeyCode>::new();
        for name in [
            "BTN_LEFT",
            "BTN_RIGHT",
            "BTN_MIDDLE",
            "BTN_SIDE",
            "BTN_EXTRA",
        ] {
            if let Some(code) = parse_mouse_button(name) {
                keys.insert(code);
            }
        }
        let mut rel = AttributeSet::<RelativeAxisCode>::new();
        rel.insert(RelativeAxisCode::REL_X);
        rel.insert(RelativeAxisCode::REL_Y);
        rel.insert(RelativeAxisCode::REL_WHEEL);
        rel.insert(RelativeAxisCode::REL_HWHEEL);
        let dev = VirtualDevice::builder()?
            .name("FlyStation Virtual Mouse")
            .input_id(InputId::new(BusType::BUS_VIRTUAL, 0xfeed, 0x0003, 1))
            .with_keys(&keys)?
            .with_relative_axes(&rel)?
            .build()?;
        tracing::info!("виртуальная мышь создана (uinput)");
        Ok(Self { dev })
    }
}

impl VirtualMouse for LinuxMouse {
    fn send_button(&mut self, button: &str, pressed: bool) -> Result<(), PlatformError> {
        if let Some(delta) = wheel_delta(button, pressed) {
            return self.wheel(delta);
        }
        let code = parse_mouse_button(button)
            .ok_or_else(|| PlatformError::Other(format!("неизвестная кнопка мыши: {button}")))?;
        self.dev
            .emit(&[InputEvent::new(
                EventType::KEY.0,
                code.0,
                i32::from(pressed),
            )])
            .map_err(PlatformError::Io)
    }

    fn move_by(&mut self, dx: i32, dy: i32) -> Result<(), PlatformError> {
        if dx == 0 && dy == 0 {
            return Ok(());
        }
        let mut ev = [InputEvent::new(EventType::RELATIVE.0, 0, 0); 2];
        let mut n = 0usize;
        if dx != 0 {
            ev[n] = InputEvent::new(EventType::RELATIVE.0, RelativeAxisCode::REL_X.0, dx);
            n += 1;
        }
        if dy != 0 {
            ev[n] = InputEvent::new(EventType::RELATIVE.0, RelativeAxisCode::REL_Y.0, dy);
            n += 1;
        }
        self.dev.emit(&ev[..n]).map_err(PlatformError::Io)
    }

    fn wheel(&mut self, delta: i32) -> Result<(), PlatformError> {
        if delta == 0 {
            return Ok(());
        }
        self.dev
            .emit(&[InputEvent::new(
                EventType::RELATIVE.0,
                RelativeAxisCode::REL_WHEEL.0,
                delta,
            )])
            .map_err(PlatformError::Io)
    }
}
