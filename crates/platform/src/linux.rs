//! Linux PAL backend: virtual gamepad via uinput (evdev crate).
//!
//! Xbox-style layout + extra buttons M1–M4/C/Z (BTN_TRIGGER_HAPPY1..6).
//! FF_RUMBLE: upload/erase/play are polled non-blockingly in the main loop.
//! uhid (DS4/Switch) is the next iteration of Phase 2.

use crate::{
    HotplugEvent, HotplugMonitor, OutputBackend, PhysicalMouse, PlatformError, RumbleCommand,
    VirtualKeyboard, VirtualMouse, VirtualPad,
};
use evdev::uinput::VirtualDevice;
use evdev::{
    AbsInfo, AbsoluteAxisCode, AttributeSet, BusType, EventSummary, EventType, FFEffect,
    FFEffectCode, FFEffectData, FFEffectKind, FFReplay, FFTrigger, InputEvent, InputId, KeyCode,
    RelativeAxisCode, UInputCode, UinputAbsSetup,
};
use flydigi_proto::sony::{SonyKind, SonyRanges, SonyState};
use flydigi_proto::switch;
use flydigi_proto::xinput::{self, XInputState};
#[cfg(test)]
use flydigi_proto::Hat;
use flydigi_proto::{Buttons, DeviceState};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::time::{Duration, Instant};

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
fn keyboard_codes() -> Vec<KeyCode> {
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

/// Names that cannot be a mouse→stick source: our virtual mouse and any
/// interfaces of the pad itself (the Vader 4 Pro has its own mouse
/// interface `Flydigi Flydigi VADER4`, which otherwise got picked first
/// instead of a real mouse).
fn is_excluded_mouse_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("flystation") || lower.contains("flydigi")
}

/// A touchpad/trackpad must not be a mouse→stick source: it has
/// REL_X/REL_Y and BTN_LEFT, and it used to win the enumeration first.
fn is_touchpad_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("touchpad") || lower.contains("trackpad")
}

/// Scoring of physical mouse candidates for mouse→stick (P1): None means
/// not a candidate (our virtual mouse, a pad interface, a touchpad),
/// otherwise a score: a real mouse (no absolute axes, "mouse" in the name)
/// beats unnamed receivers and other REL devices.
fn physical_mouse_score(name: &str, has_abs_axes: bool) -> Option<i32> {
    if is_excluded_mouse_name(name) || is_touchpad_name(name) {
        return None;
    }
    let lower = name.to_ascii_lowercase();
    let mut score = 0;
    if !has_abs_axes {
        score += 1;
    }
    if lower.contains("mouse") {
        score += 2;
    }
    Some(score)
}

/// Physical mouse for mouse→stick: the highest-scoring evdev device
/// with REL_X/REL_Y and BTN_LEFT, excluding our virtual mouse, pad
/// interfaces and touchpads. Opened without grab: reading from evdev
/// does not take events away from other readers.
pub struct LinuxPhysicalMouse {
    dev: evdev::Device,
}

impl LinuxPhysicalMouse {
    pub fn new() -> std::io::Result<Self> {
        let mut best: Option<(i32, evdev::Device, String)> = None;
        for (_, dev) in evdev::enumerate() {
            let name = dev.name().unwrap_or("").to_string();
            let has_rel = dev
                .supported_relative_axes()
                .map(|axes| {
                    axes.contains(RelativeAxisCode::REL_X) && axes.contains(RelativeAxisCode::REL_Y)
                })
                .unwrap_or(false);
            let has_btn = dev
                .supported_keys()
                .map(|keys| keys.contains(KeyCode::BTN_LEFT))
                .unwrap_or(false);
            if !has_rel || !has_btn {
                continue;
            }
            let has_abs = dev
                .supported_absolute_axes()
                .map(|axes| {
                    axes.contains(AbsoluteAxisCode::ABS_X) || axes.contains(AbsoluteAxisCode::ABS_Y)
                })
                .unwrap_or(false);
            let Some(score) = physical_mouse_score(&name, has_abs) else {
                continue;
            };
            if best.as_ref().map(|(s, _, _)| score > *s).unwrap_or(true) {
                best = Some((score, dev, name));
            }
        }
        let Some((_, dev, name)) = best else {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "физическая мышь не найдена",
            ));
        };
        dev.set_nonblocking(true)?;
        tracing::info!(name = %name, "физическая мышь открыта для mouse->stick");
        Ok(Self { dev })
    }
}

/// Sum of REL_X/REL_Y from a batch of events — a pure function for tests.
fn sum_relative_deltas(events: &[InputEvent]) -> (i32, i32) {
    let mut dx = 0i32;
    let mut dy = 0i32;
    for ev in events {
        if ev.event_type() != EventType::RELATIVE {
            continue;
        }
        if ev.code() == RelativeAxisCode::REL_X.0 {
            dx = dx.saturating_add(ev.value());
        } else if ev.code() == RelativeAxisCode::REL_Y.0 {
            dy = dy.saturating_add(ev.value());
        }
    }
    (dx, dy)
}

impl PhysicalMouse for LinuxPhysicalMouse {
    fn poll_delta(&mut self) -> Result<(i32, i32), PlatformError> {
        let mut total = (0i32, 0i32);
        loop {
            let events: Vec<InputEvent> = match self.dev.fetch_events() {
                Ok(it) => it.collect(),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(e) => return Err(PlatformError::Io(e)),
            };
            if events.is_empty() {
                break;
            }
            let (dx, dy) = sum_relative_deltas(&events);
            total.0 = total.0.saturating_add(dx);
            total.1 = total.1.saturating_add(dy);
        }
        Ok(total)
    }
}

/// Find the Vader 4 Pro evdev device in XInput mode (045e:028e).
/// Our virtual pad has a different VID/PID and does not match here.
pub fn find_xinput_path() -> Option<std::path::PathBuf> {
    list_xinput_paths().into_iter().next()
}

/// All connected XInput-mode gamepads (045e:028e), one evdev node each
/// (Phase 2 multi-gamepad). Our virtual pad has a different VID/PID and is
/// excluded. Order follows evdev::enumerate().
pub fn list_xinput_paths() -> Vec<std::path::PathBuf> {
    evdev::enumerate()
        .filter_map(|(path, dev)| {
            let id = dev.input_id();
            if !xinput::is_xinput(id.vendor(), id.product()) {
                return None;
            }
            let has_buttons = dev
                .supported_keys()
                .map(|keys| keys.contains(KeyCode::BTN_SOUTH) && keys.contains(KeyCode::BTN_MODE))
                .unwrap_or(false);
            let has_axes = dev
                .supported_absolute_axes()
                .map(|axes| {
                    axes.contains(AbsoluteAxisCode::ABS_X)
                        && axes.contains(AbsoluteAxisCode::ABS_HAT0X)
                })
                .unwrap_or(false);
            (has_buttons && has_axes).then_some(path)
        })
        .collect()
}

/// Find the Nintendo Switch Pro Controller evdev device (057e:2009)
/// that hid-nintendo creates alongside hidraw. Our virtual pad has
/// the Xbox 360 VID/PID and does not match here.
pub fn find_switch_evdev_path() -> Option<std::path::PathBuf> {
    evdev::enumerate().find_map(|(path, dev)| {
        let id = dev.input_id();
        if id.vendor() != 0x057e || id.product() != 0x2009 {
            return None;
        }
        let has_buttons = dev
            .supported_keys()
            .map(|keys| keys.contains(KeyCode::BTN_SOUTH) && keys.contains(KeyCode::BTN_MODE))
            .unwrap_or(false);
        let has_axes = dev
            .supported_absolute_axes()
            .map(|axes| {
                axes.contains(AbsoluteAxisCode::ABS_X) && axes.contains(AbsoluteAxisCode::ABS_HAT0X)
            })
            .unwrap_or(false);
        (has_buttons && has_axes).then_some(path)
    })
}

/// Grab of the physical evdev Switch Pro for the duration of the daemon session.
/// hidraw grab (HIDIOCGRAB) is unavailable on 7.x kernels and does not hide evdev,
/// so without this grab games would receive input twice: directly from
/// hid-nintendo and through the daemon's virtual pad. Events of the grabbed device
/// are not read — input comes only from hidraw; the holder simply lives
/// until the end of the session, Drop releases the grab.
pub struct SwitchEvdevGrab {
    dev: evdev::Device,
    grabbed: bool,
    /// Grab is unavailable (the ioctl returned an error): it must not be
    /// retried every frame — set_grabbed is called from the hot session loop,
    /// and an unsupported operation would otherwise spam the log every frame.
    grab_unsupported: bool,
}

impl SwitchEvdevGrab {
    pub fn open(path: &std::path::Path) -> std::io::Result<Self> {
        let mut dev = evdev::Device::open(path)?;
        dev.set_nonblocking(true)?;
        let mut grab_unsupported = false;
        let grabbed = match dev.grab() {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!(error = %e, path = %path.display(), "evdev grab Switch Pro не удался; физический пад останется виден играм");
                grab_unsupported = true;
                false
            }
        };
        tracing::info!(path = %path.display(), grabbed, "физический evdev Switch Pro открыт для grab");
        Ok(Self {
            dev,
            grabbed,
            grab_unsupported,
        })
    }
}

impl SwitchEvdevGrab {
    /// Enable/disable the grab: in native output mode the physical pad
    /// must remain visible to games, so the grab is released.
    pub fn set_grabbed(&mut self, grab: bool) {
        if grab == self.grabbed || self.grab_unsupported {
            return;
        }
        let result = if grab {
            self.dev.grab()
        } else {
            self.dev.ungrab()
        };
        match result {
            Ok(()) => {
                self.grabbed = grab;
                tracing::info!(grabbed = grab, "evdev grab Switch Pro переключён");
            }
            Err(e) => {
                // Latch the unsupported state: otherwise a call on every
                // session frame keeps hitting the ioctl and logging a warn.
                self.grab_unsupported = true;
                tracing::warn!(error = %e, grab, "не удалось переключить evdev grab Switch Pro");
            }
        }
    }
}

impl Drop for SwitchEvdevGrab {
    fn drop(&mut self) {
        if self.grabbed {
            let _ = self.dev.ungrab();
        }
    }
}

/// Find and grab the physical evdev Switch Pro if present.
/// None — not found or failed to open: the hidraw session still works,
/// hiding then relies solely on the SDL ignore in environment.d.
pub fn grab_switch_evdev() -> Option<SwitchEvdevGrab> {
    let path = find_switch_evdev_path()?;
    match SwitchEvdevGrab::open(&path) {
        Ok(g) => Some(g),
        Err(e) => {
            tracing::warn!(error = %e, path = %path.display(), "не удалось открыть evdev Switch Pro для grab");
            None
        }
    }
}

/// Physical XInput pad via evdev/xpad: the grab hides it from games,
/// events are folded into DeviceState by the pure flydigi-proto parser.
pub struct XInputPad {
    dev: evdev::Device,
    state: XInputState,
    grabbed: bool,
    /// See SwitchEvdevGrab::grab_unsupported: an unavailable grab
    /// is not retried on every session frame.
    grab_unsupported: bool,
    ff: FfRumbleSender,
    /// Reusable event buffer (avoids an allocation per batch in poll_timeout).
    events_buf: Vec<InputEvent>,
}

impl XInputPad {
    pub fn open(path: &std::path::Path) -> std::io::Result<Self> {
        let mut dev = evdev::Device::open(path)?;
        dev.set_nonblocking(true)?;
        let mut grab_unsupported = false;
        let grabbed = match dev.grab() {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!(error = %e, path = %path.display(), "evdev grab XInput не удался; физический пад останется виден играм");
                grab_unsupported = true;
                false
            }
        };
        let mut state = XInputState::new();
        // Audit 2026-12-10: initial-state errors used to be swallowed
        // silently — a button/axis held at open time stayed zero until the
        // next change. Now an explicit warn (the session continues).
        match dev.get_key_state() {
            Ok(keys) => {
                for code in [
                    KeyCode::BTN_SOUTH,
                    KeyCode::BTN_EAST,
                    KeyCode::BTN_NORTH,
                    KeyCode::BTN_WEST,
                    KeyCode::BTN_TL,
                    KeyCode::BTN_TR,
                    KeyCode::BTN_SELECT,
                    KeyCode::BTN_START,
                    KeyCode::BTN_MODE,
                    KeyCode::BTN_THUMBL,
                    KeyCode::BTN_THUMBR,
                ] {
                    if keys.contains(code) {
                        state.apply(xinput::EV_KEY, code.0, 1);
                    }
                }
            }
            Err(e) => {
                tracing::warn!(error = %e, path = %path.display(), "не удалось прочитать начальное состояние кнопок XInput; удержанные при открытии кнопки появятся при следующем изменении");
            }
        }
        match dev.get_abs_state() {
            Ok(abs) => {
                for code in [
                    AbsoluteAxisCode::ABS_X,
                    AbsoluteAxisCode::ABS_Y,
                    AbsoluteAxisCode::ABS_Z,
                    AbsoluteAxisCode::ABS_RX,
                    AbsoluteAxisCode::ABS_RY,
                    AbsoluteAxisCode::ABS_RZ,
                    AbsoluteAxisCode::ABS_HAT0X,
                    AbsoluteAxisCode::ABS_HAT0Y,
                ] {
                    state.apply(xinput::EV_ABS, code.0, abs[code.0 as usize].value);
                }
            }
            Err(e) => {
                tracing::warn!(error = %e, path = %path.display(), "не удалось прочитать начальное состояние осей XInput; удержанные при открытии оси появятся при следующем изменении");
            }
        }
        tracing::info!(path = %path.display(), grabbed, "XInput-геймпад открыт через evdev");
        Ok(Self {
            dev,
            state,
            grabbed,
            grab_unsupported,
            ff: FfRumbleSender::default(),
            events_buf: Vec::new(),
        })
    }

    pub fn state(&self) -> DeviceState {
        self.state.state()
    }

    /// Enable/disable the grab: in native output mode the physical
    /// XInput pad must remain visible to games, so the grab is released;
    /// events keep being read for keyboard mapping meanwhile.
    pub fn set_grabbed(&mut self, grab: bool) {
        if grab == self.grabbed || self.grab_unsupported {
            return;
        }
        let result = if grab {
            self.dev.grab()
        } else {
            self.dev.ungrab()
        };
        match result {
            Ok(()) => {
                self.grabbed = grab;
                tracing::info!(grabbed = grab, "evdev grab XInput переключён");
            }
            Err(e) => {
                // Latch the unsupported state: retrying every frame
                // would otherwise spam warns in the hot loop.
                self.grab_unsupported = true;
                tracing::warn!(error = %e, grab, "не удалось переключить evdev grab XInput");
            }
        }
    }

    /// Wait for events up to timeout_ms and apply them to the state.
    /// Ok(false) — timeout with no events; disconnect — BrokenPipe.
    pub fn poll_timeout(&mut self, timeout_ms: u16) -> std::io::Result<bool> {
        use nix::poll::{poll, PollFd, PollFlags};
        let fd = unsafe { std::os::fd::BorrowedFd::borrow_raw(self.dev.as_raw_fd()) };
        let mut fds = [PollFd::new(fd, PollFlags::POLLIN)];
        let n = poll(&mut fds, timeout_ms).map_err(|e| std::io::Error::other(e.to_string()))?;
        if n == 0 {
            return Ok(false);
        }
        if let Some(re) = fds[0].revents() {
            if re.contains(PollFlags::POLLHUP) || re.contains(PollFlags::POLLERR) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::BrokenPipe,
                    "XInput evdev отключён (POLLHUP/POLLERR)",
                ));
            }
        }
        let mut changed = false;
        loop {
            self.events_buf.clear();
            match self.dev.fetch_events() {
                Ok(it) => self.events_buf.extend(it),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(e) => return Err(e),
            }
            if self.events_buf.is_empty() {
                break;
            }
            for idx in 0..self.events_buf.len() {
                let ev = self.events_buf[idx];
                changed |= self.state.apply(ev.event_type().0, ev.code(), ev.value());
            }
        }
        Ok(changed)
    }

    /// Device liveness check: evdev sends no events when idle, so silence
    /// is normal, not a stall (unlike V1, which streams at ~1000 Hz).
    /// A periodic EVIOCGABS ioctl confirms the fd is still attached to
    /// the device; after a disconnect it returns ENODEV and the session
    /// reopens.
    pub fn check_alive(&mut self) -> std::io::Result<()> {
        let _ = self.dev.get_abs_state()?;
        Ok(())
    }

    /// Rumble via evdev FF_RUMBLE (shared sender with SonyPad:
    /// trigger channels are folded into the main motors).
    pub fn set_rumble(&mut self, cmd: RumbleCommand) -> std::io::Result<()> {
        self.ff.send(&mut self.dev, cmd)
    }
}

impl Drop for XInputPad {
    fn drop(&mut self) {
        self.ff.stop();
        if self.grabbed {
            let _ = self.dev.ungrab();
        }
    }
}

/// Shared FF_RUMBLE sender for evdev pads: the effect is uploaded once
/// and reused via update(). evdev pads have no separate trigger motors,
/// so LT is added to the left motor and RT to the right one: otherwise
/// the trigger test would be silent (with left=right=0 the code went
/// straight to stop).
#[derive(Default)]
struct FfRumbleSender {
    effect: Option<FFEffect>,
    last: RumbleCommand,
}

impl FfRumbleSender {
    fn send(&mut self, dev: &mut evdev::Device, cmd: RumbleCommand) -> std::io::Result<()> {
        let cmd = RumbleCommand {
            left: cmd.left.max(cmd.left_trigger),
            right: cmd.right.max(cmd.right_trigger),
            left_trigger: 0,
            right_trigger: 0,
        };
        if cmd == self.last {
            return Ok(());
        }
        if cmd.left == 0 && cmd.right == 0 {
            if let Some(effect) = self.effect.as_mut() {
                effect.stop()?;
            }
            self.last = cmd;
            return Ok(());
        }
        let data = FFEffectData {
            direction: 0,
            trigger: FFTrigger {
                button: 0,
                interval: 0,
            },
            replay: FFReplay {
                length: 0,
                delay: 0,
            },
            kind: FFEffectKind::Rumble {
                strong_magnitude: cmd.left,
                weak_magnitude: cmd.right,
            },
        };
        match self.effect.as_mut() {
            Some(effect) => effect.update(data)?,
            None => self.effect = Some(dev.upload_ff_effect(data)?),
        }
        if let Some(effect) = self.effect.as_mut() {
            effect.play(1)?;
        }
        self.last = cmd;
        Ok(())
    }

    fn stop(&mut self) {
        if let Some(effect) = self.effect.as_mut() {
            let _ = effect.stop();
        }
        // FFEffect erases the effect itself on drop (EVIOCRMFF).
        self.effect = None;
    }
}

/// Physical evdev gamepad for the shared daemon session (XInput and Sony):
/// state reading, liveness probe, grab and FF rumble.
pub trait EvdevGamepad {
    fn evdev_state(&self) -> DeviceState;
    /// Wait for events up to timeout_ms and apply them. Ok(false) — timeout.
    fn poll_evdev(&mut self, timeout_ms: u16) -> std::io::Result<bool>;
    /// Liveness probe via an ioctl request (ENODEV after disconnect).
    fn check_evdev_alive(&mut self) -> std::io::Result<()>;
    fn set_evdev_grabbed(&mut self, grab: bool);
    fn set_evdev_rumble(&mut self, cmd: RumbleCommand) -> std::io::Result<()>;
}

impl EvdevGamepad for XInputPad {
    fn evdev_state(&self) -> DeviceState {
        self.state()
    }

    fn poll_evdev(&mut self, timeout_ms: u16) -> std::io::Result<bool> {
        self.poll_timeout(timeout_ms)
    }

    fn check_evdev_alive(&mut self) -> std::io::Result<()> {
        self.check_alive()
    }

    fn set_evdev_grabbed(&mut self, grab: bool) {
        self.set_grabbed(grab);
    }

    fn set_evdev_rumble(&mut self, cmd: RumbleCommand) -> std::io::Result<()> {
        self.set_rumble(cmd)
    }
}

/// Grab an evdev node with an unsupported latch (see XInputPad):
/// returns (grabbed, grab_unsupported).
fn grab_evdev_node(dev: &mut evdev::Device, path: &std::path::Path, label: &str) -> (bool, bool) {
    match dev.grab() {
        Ok(()) => (true, false),
        Err(e) => {
            tracing::warn!(error = %e, path = %path.display(), "{label}: evdev grab не удался; узел останется виден играм");
            (false, true)
        }
    }
}

fn set_evdev_grabbed_node(
    dev: &mut evdev::Device,
    grabbed: &mut bool,
    unsupported: &mut bool,
    grab: bool,
    label: &str,
) {
    if grab == *grabbed || *unsupported {
        return;
    }
    let result = if grab { dev.grab() } else { dev.ungrab() };
    match result {
        Ok(()) => {
            *grabbed = grab;
            tracing::info!(grabbed = grab, "{label}: evdev grab переключён");
        }
        Err(e) => {
            *unsupported = true;
            tracing::warn!(error = %e, grab, "{label}: не удалось переключить evdev grab");
        }
    }
}

/// Physical Sony controller (DS4/DualSense/Edge) via hid-playstation:
/// gamepad node + Motion Sensors node. The touchpad is not opened (MVP).
/// Events are parsed by the pure [`SonyState`] from flydigi-proto.
pub struct SonyPad {
    dev: evdev::Device,
    motion: Option<evdev::Device>,
    state: SonyState,
    grabbed: bool,
    grab_unsupported: bool,
    motion_grabbed: bool,
    motion_grab_unsupported: bool,
    ff: FfRumbleSender,
    events_buf: Vec<InputEvent>,
}

impl SonyPad {
    pub fn open(
        path: &std::path::Path,
        motion_path: Option<&std::path::Path>,
    ) -> std::io::Result<Self> {
        let mut dev = evdev::Device::open(path)?;
        dev.set_nonblocking(true)?;
        let (grabbed, grab_unsupported) = grab_evdev_node(&mut dev, path, "Sony gamepad");
        // Axis ranges come from the device's AbsInfo, not hardcoded (0..255 on DS4,
        // on DualSense they may differ after kernel calibration).
        let mut ranges = SonyRanges::default();
        match dev.get_absinfo() {
            Ok(infos) => {
                for (code, info) in infos {
                    let r = flydigi_proto::sony::AxisRange::new(info.minimum(), info.maximum());
                    match code {
                        AbsoluteAxisCode::ABS_X => ranges.lx = r,
                        AbsoluteAxisCode::ABS_Y => ranges.ly = r,
                        AbsoluteAxisCode::ABS_RX => ranges.rx = r,
                        AbsoluteAxisCode::ABS_RY => ranges.ry = r,
                        AbsoluteAxisCode::ABS_Z => ranges.lt = r,
                        AbsoluteAxisCode::ABS_RZ => ranges.rt = r,
                        _ => {}
                    }
                }
            }
            Err(e) => {
                tracing::warn!(error = %e, path = %path.display(), "Sony: не удалось прочитать AbsInfo, беру диапазоны 0..255");
            }
        }
        let mut state = SonyState::with_ranges(ranges);
        match dev.get_key_state() {
            Ok(keys) => {
                for code in [
                    KeyCode::BTN_SOUTH,
                    KeyCode::BTN_EAST,
                    KeyCode::BTN_NORTH,
                    KeyCode::BTN_WEST,
                    KeyCode::BTN_TL,
                    KeyCode::BTN_TR,
                    KeyCode::BTN_SELECT,
                    KeyCode::BTN_START,
                    KeyCode::BTN_MODE,
                    KeyCode::BTN_THUMBL,
                    KeyCode::BTN_THUMBR,
                    KeyCode::BTN_TRIGGER_HAPPY1,
                    KeyCode::BTN_TRIGGER_HAPPY2,
                    KeyCode::BTN_TRIGGER_HAPPY3,
                    KeyCode::BTN_TRIGGER_HAPPY4,
                ] {
                    if keys.contains(code) {
                        state.apply(xinput::EV_KEY, code.0, 1);
                    }
                }
            }
            Err(e) => {
                tracing::warn!(error = %e, path = %path.display(), "Sony: не удалось прочитать начальное состояние кнопок; удержанные при открытии кнопки появятся при следующем изменении");
            }
        }
        match dev.get_abs_state() {
            Ok(abs) => {
                for code in [
                    AbsoluteAxisCode::ABS_X,
                    AbsoluteAxisCode::ABS_Y,
                    AbsoluteAxisCode::ABS_Z,
                    AbsoluteAxisCode::ABS_RX,
                    AbsoluteAxisCode::ABS_RY,
                    AbsoluteAxisCode::ABS_RZ,
                    AbsoluteAxisCode::ABS_HAT0X,
                    AbsoluteAxisCode::ABS_HAT0Y,
                ] {
                    state.apply(xinput::EV_ABS, code.0, abs[code.0 as usize].value);
                }
            }
            Err(e) => {
                tracing::warn!(error = %e, path = %path.display(), "Sony: не удалось прочитать начальное состояние осей; удержанные при открытии оси появятся при следующем изменении");
            }
        }
        let (motion, motion_grabbed, motion_grab_unsupported) = match motion_path {
            Some(mp) => match evdev::Device::open(mp) {
                Ok(mut mdev) => {
                    if let Err(e) = mdev.set_nonblocking(true) {
                        tracing::warn!(error = %e, path = %mp.display(), "Sony Motion Sensors: set_nonblocking не удался, gyro будет недоступен");
                        (None, false, true)
                    } else {
                        let (g, u) = grab_evdev_node(&mut mdev, mp, "Sony Motion Sensors");
                        (Some(mdev), g, u)
                    }
                }
                Err(e) => {
                    tracing::warn!(error = %e, path = %mp.display(), "Sony Motion Sensors не открылся; gyro/accel недоступны в этой сессии");
                    (None, false, true)
                }
            },
            None => (None, false, true),
        };
        tracing::info!(path = %path.display(), grabbed, motion = motion.is_some(), "Sony-геймпад открыт через evdev");
        Ok(Self {
            dev,
            motion,
            state,
            grabbed,
            grab_unsupported,
            motion_grabbed,
            motion_grab_unsupported,
            ff: FfRumbleSender::default(),
            events_buf: Vec::new(),
        })
    }

    /// Drain Motion Sensors node events into the state (no poll:
    /// the events already arrived while we waited on the gamepad node).
    fn drain_motion(&mut self) {
        let Some(mdev) = self.motion.as_mut() else {
            return;
        };
        loop {
            self.events_buf.clear();
            match mdev.fetch_events() {
                Ok(it) => self.events_buf.extend(it),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
            if self.events_buf.is_empty() {
                break;
            }
            for idx in 0..self.events_buf.len() {
                let ev = self.events_buf[idx];
                self.state
                    .apply_motion(ev.event_type().0, ev.code(), ev.value());
            }
        }
    }
}

impl EvdevGamepad for SonyPad {
    fn evdev_state(&self) -> DeviceState {
        self.state.state()
    }

    fn poll_evdev(&mut self, timeout_ms: u16) -> std::io::Result<bool> {
        use nix::poll::{poll, PollFd, PollFlags};
        let fd = unsafe { std::os::fd::BorrowedFd::borrow_raw(self.dev.as_raw_fd()) };
        let mut fds = [PollFd::new(fd, PollFlags::POLLIN)];
        let n = poll(&mut fds, timeout_ms).map_err(|e| std::io::Error::other(e.to_string()))?;
        if n == 0 {
            return Ok(false);
        }
        if let Some(re) = fds[0].revents() {
            if re.contains(PollFlags::POLLHUP) || re.contains(PollFlags::POLLERR) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::BrokenPipe,
                    "Sony evdev отключён (POLLHUP/POLLERR)",
                ));
            }
        }
        let mut changed = false;
        loop {
            self.events_buf.clear();
            match self.dev.fetch_events() {
                Ok(it) => self.events_buf.extend(it),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(e) => return Err(e),
            }
            if self.events_buf.is_empty() {
                break;
            }
            for idx in 0..self.events_buf.len() {
                let ev = self.events_buf[idx];
                changed |= self.state.apply(ev.event_type().0, ev.code(), ev.value());
            }
        }
        self.drain_motion();
        Ok(changed)
    }

    fn check_evdev_alive(&mut self) -> std::io::Result<()> {
        let _ = self.dev.get_abs_state()?;
        Ok(())
    }

    fn set_evdev_grabbed(&mut self, grab: bool) {
        set_evdev_grabbed_node(
            &mut self.dev,
            &mut self.grabbed,
            &mut self.grab_unsupported,
            grab,
            "Sony gamepad",
        );
        if let Some(mdev) = self.motion.as_mut() {
            set_evdev_grabbed_node(
                mdev,
                &mut self.motion_grabbed,
                &mut self.motion_grab_unsupported,
                grab,
                "Sony Motion Sensors",
            );
        }
    }

    fn set_evdev_rumble(&mut self, cmd: RumbleCommand) -> std::io::Result<()> {
        self.ff.send(&mut self.dev, cmd)
    }
}

impl Drop for SonyPad {
    fn drop(&mut self) {
        self.ff.stop();
        if self.grabbed {
            let _ = self.dev.ungrab();
        }
        if let Some(mdev) = self.motion.as_mut() {
            if self.motion_grabbed {
                let _ = mdev.ungrab();
            }
        }
    }
}

/// Find a Sony gamepad (DS4/DualSense/Edge) among evdev nodes:
/// the gamepad node by VID/PID and capabilities (not Motion Sensors/Touchpad)
/// and a Motion Sensors node with matching VID/PID, if present.
pub fn find_sony_paths() -> Option<(SonyKind, std::path::PathBuf, Option<std::path::PathBuf>)> {
    list_sony_paths().into_iter().next()
}

/// All connected Sony gamepads, each paired with a Motion Sensors node of the
/// same kind when available (Phase 2 multi-gamepad). Motion nodes are consumed
/// greedily so two identical pads get distinct motion nodes if present; with
/// more pads than motion nodes the pairing is best-effort (kind-only).
pub fn list_sony_paths() -> Vec<(SonyKind, std::path::PathBuf, Option<std::path::PathBuf>)> {
    let mut gamepads: Vec<(SonyKind, std::path::PathBuf)> = Vec::new();
    let mut motions: Vec<(SonyKind, std::path::PathBuf)> = Vec::new();
    for (path, dev) in evdev::enumerate() {
        let id = dev.input_id();
        let Some(kind) = SonyKind::from_vid_pid(id.vendor(), id.product()) else {
            continue;
        };
        let name = dev.name().unwrap_or("").to_string();
        if name.contains("Motion Sensors") {
            motions.push((kind, path));
            continue;
        }
        if name.contains("Touchpad") {
            continue;
        }
        let caps_ok = dev
            .supported_keys()
            .map(|keys| keys.contains(KeyCode::BTN_SOUTH))
            .unwrap_or(false)
            && dev
                .supported_absolute_axes()
                .map(|axes| {
                    axes.contains(AbsoluteAxisCode::ABS_X)
                        && axes.contains(AbsoluteAxisCode::ABS_HAT0X)
                })
                .unwrap_or(false);
        if caps_ok {
            gamepads.push((kind, path));
        }
    }
    gamepads
        .into_iter()
        .map(|(kind, path)| {
            let motion_path = motions
                .iter()
                .position(|(k, _)| *k == kind)
                .map(|i| motions.remove(i).1);
            (kind, path, motion_path)
        })
        .collect()
}

/// Mapping of DeviceState flags to evdev buttons (SDL/Xbox layout).
const BUTTON_MAP: [(Buttons, KeyCode); 20] = [
    (Buttons::A, KeyCode::BTN_SOUTH),
    (Buttons::B, KeyCode::BTN_EAST),
    (Buttons::X, KeyCode::BTN_WEST),
    (Buttons::Y, KeyCode::BTN_NORTH),
    (Buttons::LB, KeyCode::BTN_TL),
    (Buttons::RB, KeyCode::BTN_TR),
    (Buttons::LT_DIGITAL, KeyCode::BTN_TL2),
    (Buttons::RT_DIGITAL, KeyCode::BTN_TR2),
    (Buttons::LS, KeyCode::BTN_THUMBL),
    (Buttons::RS, KeyCode::BTN_THUMBR),
    (Buttons::START, KeyCode::BTN_START),
    (Buttons::BACK, KeyCode::BTN_SELECT),
    (Buttons::GUIDE, KeyCode::BTN_MODE),
    (Buttons::M1, KeyCode::BTN_TRIGGER_HAPPY1),
    (Buttons::M2, KeyCode::BTN_TRIGGER_HAPPY2),
    (Buttons::M3, KeyCode::BTN_TRIGGER_HAPPY3),
    (Buttons::M4, KeyCode::BTN_TRIGGER_HAPPY4),
    (Buttons::C, KeyCode::BTN_TRIGGER_HAPPY5),
    (Buttons::Z, KeyCode::BTN_TRIGGER_HAPPY6),
    (Buttons::CAPTURE, KeyCode::BTN_TRIGGER_HAPPY7),
];

/// Rumble watchdog: the physical pad keeps rumbling until it receives a
/// packet of zeros, so a playing effect must stop on its own even if the
/// game/kernel never sent stop or erase. The deadline is the effect duration
/// (replay.length); for infinite effects (length == 0) it is DEFAULT,
/// and in any case no longer than MAX.
pub const FF_WATCHDOG_DEFAULT_MS: u64 = 3_000;
pub const FF_WATCHDOG_MAX_MS: u64 = 10_000;

#[derive(Debug, Clone, Copy)]
struct EffectInfo {
    strong: u16,
    weak: u16,
    length_ms: u16,
    delay_ms: u16,
}

/// Pure FF state (no uinput) — testable without hardware.
#[derive(Debug, Default)]
pub struct FfTracker {
    effects: HashMap<i16, EffectInfo>,
    playing: HashMap<i16, Instant>,
}

impl FfTracker {
    fn current(&self) -> RumbleCommand {
        let mut cmd = RumbleCommand::STOP;
        for id in self.playing.keys() {
            if let Some(e) = self.effects.get(id) {
                cmd.left = cmd.left.max(e.strong);
                cmd.right = cmd.right.max(e.weak);
            }
        }
        cmd
    }

    pub fn upload(&mut self, id: i16, strong: u16, weak: u16, length_ms: u16, delay_ms: u16) {
        self.effects.insert(
            id,
            EffectInfo {
                strong,
                weak,
                length_ms,
                delay_ms,
            },
        );
    }

    /// Erase of a playing effect: if nothing is playing anymore, a mandatory
    /// STOP to the physical pad, otherwise the recomputed current command.
    pub fn erase(&mut self, id: i16) -> Option<RumbleCommand> {
        self.effects.remove(&id);
        self.playing.remove(&id)?;
        if self.playing.is_empty() {
            Some(RumbleCommand::STOP)
        } else {
            Some(self.current())
        }
    }

    /// Deadline of a playing effect: delay + length × repeats.
    /// Audit 2026-12-10: repeats (ev.value) and delay used to be ignored,
    /// and a legitimate long effect went silent prematurely; an infinite one
    /// (length=0 or repeats=0) is still capped at DEFAULT — a deliberate
    /// safety tradeoff against stuck rumble.
    pub fn play(&mut self, id: i16, now: Instant, iterations: u32) -> Option<RumbleCommand> {
        let info = self.effects.get(&id)?;
        let per_play = if info.length_ms == 0 {
            FF_WATCHDOG_DEFAULT_MS
        } else {
            info.length_ms as u64
        };
        let run_ms = if iterations == 0 {
            FF_WATCHDOG_DEFAULT_MS
        } else {
            per_play.saturating_mul(iterations as u64)
        };
        let total_ms = (info.delay_ms as u64)
            .saturating_add(run_ms)
            .min(FF_WATCHDOG_MAX_MS);
        self.playing
            .insert(id, now + Duration::from_millis(total_ms));
        Some(self.current())
    }

    pub fn stop_playing(&mut self, id: i16) -> Option<RumbleCommand> {
        self.playing.remove(&id)?;
        if self.playing.is_empty() {
            Some(RumbleCommand::STOP)
        } else {
            Some(self.current())
        }
    }

    /// Fires when the deadline of at least one playing effect has expired.
    /// ONLY expired effects are stopped; the rest keep playing, and the
    /// recomputed command goes out (or STOP if none remain).
    pub fn poll_watchdog(&mut self, now: Instant) -> Option<RumbleCommand> {
        let expired: Vec<i16> = self
            .playing
            .iter()
            .filter(|(_, deadline)| **deadline <= now)
            .map(|(id, _)| *id)
            .collect();
        if expired.is_empty() {
            return None;
        }
        for id in expired {
            self.playing.remove(&id);
        }
        if self.playing.is_empty() {
            Some(RumbleCommand::STOP)
        } else {
            Some(self.current())
        }
    }
}

/// Hot-path latency metrics: moved to the crate root (OS-independent,
/// shared with the Windows session); re-exported here for compatibility.
pub use crate::LatencyMetrics;

pub struct LinuxPad {
    dev: VirtualDevice,
    last: Buttons,
    /// Last sent axis values [X, Y, RX, RY, Z, RZ, HAT0X, HAT0Y].
    last_axes: [i32; 8],
    ff: FfTracker,
    /// Reusable FF event buffer (audit 2026-12-10: a Vec per poll_ff batch
    /// in the hot path).
    ff_events: Vec<InputEvent>,
}

impl LinuxPad {
    pub fn new() -> std::io::Result<Self> {
        let mut keys = AttributeSet::<KeyCode>::new();
        for (_, code) in BUTTON_MAP {
            keys.insert(code);
        }

        let mut ff = AttributeSet::<FFEffectCode>::new();
        ff.insert(FFEffectCode::FF_RUMBLE);

        let mut builder = VirtualDevice::builder()?
            .name("FlyStation Virtual Pad")
            .input_id(InputId::new(BusType::BUS_VIRTUAL, 0xfeed, 0x0001, 1))
            .with_keys(&keys)?
            .with_ff(&ff)?
            .with_ff_effects_max(8);

        let stick = AbsInfo::new(0, -32768, 32767, 0, 0, 0);
        for axis in [
            AbsoluteAxisCode::ABS_X,
            AbsoluteAxisCode::ABS_Y,
            AbsoluteAxisCode::ABS_RX,
            AbsoluteAxisCode::ABS_RY,
        ] {
            builder = builder.with_absolute_axis(&UinputAbsSetup::new(axis, stick))?;
        }
        let trigger = AbsInfo::new(0, 0, 255, 0, 0, 0);
        for axis in [AbsoluteAxisCode::ABS_Z, AbsoluteAxisCode::ABS_RZ] {
            builder = builder.with_absolute_axis(&UinputAbsSetup::new(axis, trigger))?;
        }
        let hat = AbsInfo::new(0, -1, 1, 0, 0, 0);
        for axis in [AbsoluteAxisCode::ABS_HAT0X, AbsoluteAxisCode::ABS_HAT0Y] {
            builder = builder.with_absolute_axis(&UinputAbsSetup::new(axis, hat))?;
        }

        let dev = builder.build()?;
        // Non-blocking mode: FF events are polled in the main loop without blocking.
        nix::fcntl::fcntl(
            dev.as_raw_fd(),
            nix::fcntl::FcntlArg::F_SETFL(nix::fcntl::OFlag::O_NONBLOCK),
        )
        .map_err(|e| std::io::Error::other(e.to_string()))?;
        tracing::info!("виртуальный пад создан (uinput, FF_RUMBLE)");
        Ok(Self {
            dev,
            last: Buttons::empty(),
            last_axes: [0; 8],
            ff: FfTracker::default(),
            ff_events: Vec::new(),
        })
    }
}

/// Upper bound of events in a single LinuxPad frame: all `BUTTON_MAP` buttons
/// plus 8 axes changed at once. Audit 2026-12-10 (P0): a hardcoded 27 with
/// 20 buttons panicked on the 28th event; the size is derived from the map.
const MAX_PAD_EVENTS: usize = BUTTON_MAP.len() + 8;

/// Pure frame-diff assembly: events only for changed buttons/axes.
/// Extracted separately so batch bounds and contents can be tested without uinput.
fn collect_pad_events(
    s: &DeviceState,
    last_buttons: Buttons,
    last_axes: [i32; 8],
) -> ([InputEvent; MAX_PAD_EVENTS], usize) {
    let mut ev = [InputEvent::new(EventType::KEY.0, 0, 0); MAX_PAD_EVENTS];
    let mut n = 0usize;

    let changed = s.buttons ^ last_buttons;
    for (flag, code) in BUTTON_MAP {
        if changed.contains(flag) {
            let value = i32::from(s.buttons.contains(flag));
            ev[n] = InputEvent::new(EventType::KEY.0, code.0, value);
            n += 1;
        }
    }

    let (hx, hy) = s.hat.xy();
    let axes = [
        (AbsoluteAxisCode::ABS_X, s.lx as i32, 0usize),
        (AbsoluteAxisCode::ABS_Y, s.ly as i32, 1usize),
        (AbsoluteAxisCode::ABS_RX, s.rx as i32, 2usize),
        (AbsoluteAxisCode::ABS_RY, s.ry as i32, 3usize),
        (AbsoluteAxisCode::ABS_Z, s.lt as i32, 4usize),
        (AbsoluteAxisCode::ABS_RZ, s.rt as i32, 5usize),
        (AbsoluteAxisCode::ABS_HAT0X, hx, 6usize),
        (AbsoluteAxisCode::ABS_HAT0Y, hy, 7usize),
    ];
    for (axis, value, slot) in axes {
        if last_axes[slot] != value {
            ev[n] = InputEvent::new(EventType::ABSOLUTE.0, axis.0, value);
            n += 1;
        }
    }
    (ev, n)
}

impl VirtualPad for LinuxPad {
    fn send(&mut self, s: &DeviceState) -> Result<(), PlatformError> {
        // Hot path (up to 1000 Hz): fixed stack buffer, no allocations;
        // events are sent only for what changed since the previous frame.
        let (ev, n) = collect_pad_events(s, self.last, self.last_axes);
        if n == 0 {
            return Ok(());
        }
        // Audit 2026-12-10 (P1): `last`/`last_axes` are updated only after a
        // successful emit — otherwise a write error (EINTR/ENODEV) loses the
        // transition forever and the button/axis gets stuck. On error the next
        // frame resends the same diff.
        self.dev.emit(&ev[..n]).map_err(PlatformError::Io)?;
        self.last = s.buttons;
        let (hx, hy) = s.hat.xy();
        self.last_axes = [
            s.lx as i32,
            s.ly as i32,
            s.rx as i32,
            s.ry as i32,
            s.lt as i32,
            s.rt as i32,
            hx,
            hy,
        ];
        Ok(())
    }

    fn poll_ff(&mut self) -> Result<Option<RumbleCommand>, PlatformError> {
        // Check the watchdog before reading events: STOP must go out even
        // if there are no new FF events.
        let mut result = self.ff.poll_watchdog(Instant::now());
        loop {
            self.ff_events.clear();
            match self.dev.fetch_events() {
                Ok(it) => self.ff_events.extend(it),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(e) => return Err(PlatformError::Io(e)),
            }
            if self.ff_events.is_empty() {
                break;
            }
            for idx in 0..self.ff_events.len() {
                let ev = self.ff_events[idx];
                match ev.event_type() {
                    EventType::UINPUT => {
                        if let EventSummary::UInput(u, code, _) = ev.destructure() {
                            match code {
                                UInputCode::UI_FF_UPLOAD => {
                                    let mut up =
                                        self.dev.process_ff_upload(u).map_err(PlatformError::Io)?;
                                    let effect = up.effect();
                                    if let FFEffectKind::Rumble {
                                        strong_magnitude,
                                        weak_magnitude,
                                    } = effect.kind
                                    {
                                        self.ff.upload(
                                            up.effect_id(),
                                            strong_magnitude,
                                            weak_magnitude,
                                            effect.replay.length,
                                            effect.replay.delay,
                                        );
                                    }
                                    up.set_retval(0);
                                }
                                UInputCode::UI_FF_ERASE => {
                                    let er =
                                        self.dev.process_ff_erase(u).map_err(PlatformError::Io)?;
                                    // Erase of a playing effect = stop: previously
                                    // the effect was just removed from the map while
                                    // the physical pad kept rumbling.
                                    if let Some(cmd) = self.ff.erase(er.effect_id() as i16) {
                                        result = Some(cmd);
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    EventType::FORCEFEEDBACK => {
                        let id = ev.code() as i16;
                        if ev.value() > 0 {
                            // ev.value() is the effect's repeat count (0 means stop
                            // in the else branch; the kernel does not send infinity here).
                            if let Some(cmd) = self.ff.play(id, Instant::now(), ev.value() as u32) {
                                result = Some(cmd);
                            }
                        } else if let Some(cmd) = self.ff.stop_playing(id) {
                            result = Some(cmd);
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(result)
    }
}

/// HID descriptor of the virtual Switch Pro: input reports 0x30/0x21/0x81
/// and output reports 0x01/0x10/0x80 are declared as fixed-length vendor
/// data; parsing is handled by hid-nintendo/SDL via VID/PID 057e:2009.
const SWITCH_REPORT_DESCRIPTOR: &[u8] = &[
    0x05, 0x01, 0x09, 0x05, 0xa1, 0x01, // Generic Desktop, Game Pad, Application
    0x85, 0x30, 0x75, 0x08, 0x95, 0x30, 0x06, 0x00, 0xff, 0x09, 0x01, 0x81, 0x02, 0x85, 0x21, 0x95,
    0x30, 0x09, 0x02, 0x81, 0x02, // subcommand reply
    0x85, 0x81, 0x95, 0x01, 0x09, 0x03, 0x81, 0x02, // USB command reply
    0x85, 0x01, 0x95, 0x30, 0x09, 0x04, 0x91, 0x02, // subcommand + rumble
    0x85, 0x10, 0x95, 0x09, 0x09, 0x05, 0x91, 0x02, // rumble only
    0x85, 0x80, 0x95, 0x01, 0x09, 0x06, 0x91, 0x02, // USB command
    0xc0,
];

const UHID_DESTROY: u32 = 1;
const UHID_OUTPUT: u32 = 6;
const UHID_GET_REPORT: u32 = 9;
const UHID_GET_REPORT_REPLY: u32 = 10;
const UHID_CREATE2: u32 = 11;
const UHID_INPUT2: u32 = 12;
const UHID_SET_REPORT: u32 = 13;
const UHID_SET_REPORT_REPLY: u32 = 14;
const UHID_DATA_MAX: usize = 4096;

/// Virtual Switch Pro Controller via /dev/uhid. The host (hid-nintendo,
/// Steam, SDL hidapi) sends subcommand reports 0x01 and rumble 0x10; replies
/// 0x21 and rumble come back through poll_ff, input is report 0x30.
pub struct LinuxSwitchPad {
    file: std::fs::File,
    timer: u8,
    last_state: DeviceState,
    last_body: [u8; 47],
    last_sent: Option<Instant>,
    pending_rumble: Option<RumbleCommand>,
    last_rumble: Option<(u16, u16)>,
    /// Persistent uhid read buffer (audit 2026-12-10: vec![4116] on every
    /// drain_events — and drain is called from send and poll_ff at up to 1000 Hz).
    read_buf: Vec<u8>,
}

impl LinuxSwitchPad {
    pub fn new() -> std::io::Result<Self> {
        let mut file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/uhid")
            .map_err(|e| {
                std::io::Error::new(
                    e.kind(),
                    format!("открыть /dev/uhid для виртуального Switch Pro: {e}; установите contrib/udev/70-flystation.rules и переподключите сессию"),
                )
            })?;
        // struct uhid_event { u32 type; union { uhid_create2_req } } packed:
        // name[128], phys[64], uniq[64], rd_size u16, bus u16,
        // vendor/product/version/country u32, rd_data[]
        let rd = SWITCH_REPORT_DESCRIPTOR;
        let mut ev = vec![0u8; 4 + 128 + 64 + 64 + 2 + 2 + 16 + rd.len()];
        ev[0..4].copy_from_slice(&UHID_CREATE2.to_le_bytes());
        let name = b"Nintendo Switch Pro Controller";
        ev[4..4 + name.len()].copy_from_slice(name);
        let phys = b"flystation/uhid";
        ev[132..132 + phys.len()].copy_from_slice(phys);
        let uniq = b"flystation-switch-pro";
        ev[196..196 + uniq.len()].copy_from_slice(uniq);
        ev[260..262].copy_from_slice(&(rd.len() as u16).to_le_bytes());
        ev[262..264].copy_from_slice(&3u16.to_le_bytes()); // BUS_USB
        ev[264..268].copy_from_slice(&u32::from(switch::SWITCH_PRO_VID).to_le_bytes());
        ev[268..272].copy_from_slice(&u32::from(switch::SWITCH_PRO_PID).to_le_bytes());
        ev[272..276].copy_from_slice(&0x0100u32.to_le_bytes());
        ev[280..280 + rd.len()].copy_from_slice(rd);
        file.write_all(&ev)?;
        nix::fcntl::fcntl(
            file.as_raw_fd(),
            nix::fcntl::FcntlArg::F_SETFL(nix::fcntl::OFlag::O_NONBLOCK),
        )
        .map_err(|e| std::io::Error::other(e.to_string()))?;
        let mut pad = Self {
            file,
            timer: 0,
            last_state: DeviceState::default(),
            last_body: [0; 47],
            last_sent: None,
            pending_rumble: None,
            last_rumble: None,
            read_buf: vec![0u8; 4 + UHID_DATA_MAX + 16],
        };
        // Let the kernel create the HID device and send START/OPEN.
        for _ in 0..20 {
            pad.drain_events()?;
            std::thread::sleep(Duration::from_millis(5));
        }
        tracing::info!("виртуальный Switch Pro создан (uhid, 057e:2009)");
        Ok(pad)
    }

    fn write_event(&mut self, ev: &[u8]) -> std::io::Result<()> {
        self.file.write_all(ev)
    }

    fn send_input(&mut self, report: &[u8]) -> std::io::Result<()> {
        // uhid_input2_req: size u16, data[4096]. Stack backing instead of a
        // vec per report (Switch hot path up to 1000 Hz during movement).
        debug_assert!(report.len() <= UHID_DATA_MAX);
        let mut ev = [0u8; 4 + 2 + UHID_DATA_MAX];
        ev[0..4].copy_from_slice(&UHID_INPUT2.to_le_bytes());
        ev[4..6].copy_from_slice(&(report.len() as u16).to_le_bytes());
        ev[6..6 + report.len()].copy_from_slice(report);
        // Audit 2026-12-10 (P1): the error is propagated to the caller — otherwise
        // a dead uhid fd silently froze the virtual pad without a reconnect.
        self.write_event(&ev[..6 + report.len()])
    }

    fn note_rumble(&mut self, report: &[u8]) {
        if let Some((left, right)) = switch::parse_output_rumble(report) {
            if self.last_rumble != Some((left, right)) {
                self.last_rumble = Some((left, right));
                self.pending_rumble = Some(RumbleCommand {
                    left,
                    right,
                    left_trigger: 0,
                    right_trigger: 0,
                });
            }
        }
    }

    fn handle_output_report(&mut self, report: &[u8]) -> std::io::Result<()> {
        self.note_rumble(report);
        match report.first() {
            Some(&switch::REPORT_USB_COMMAND) => {
                // Reply to the host's USB initialization: 0x81 + command echo.
                let cmd = report.get(1).copied().unwrap_or(0);
                self.send_input(&[switch::REPORT_USB_REPLY, cmd])?;
            }
            Some(&switch::REPORT_OUTPUT_SUBCOMMAND) if report.len() >= 11 => {
                let sub = report[10];
                let args = &report[11..];
                let (ack, data) = subcommand_reply_data(sub, args);
                self.timer = self.timer.wrapping_add(1);
                let reply =
                    switch::build_subcommand_reply(&self.last_state, self.timer, ack, sub, &data);
                self.send_input(&reply)?;
            }
            _ => {}
        }
        Ok(())
    }

    fn drain_events(&mut self) -> std::io::Result<()> {
        // Take the buffer out of the field for the duration of processing
        // (no per-call allocation), put it back on any exit path.
        let mut buf = std::mem::take(&mut self.read_buf);
        let result = self.drain_events_with_buf(&mut buf);
        self.read_buf = buf;
        result
    }

    fn drain_events_with_buf(&mut self, buf: &mut [u8]) -> std::io::Result<()> {
        // The whole struct uhid_event: type + the largest union member.
        loop {
            let n = match self.file.read(&mut buf[..]) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                // Audit 2026-12-10 (P1): a broken fd is an error to the caller,
                // not an endless warn every frame with a frozen pad.
                Err(e) => return Err(e),
            };
            if n < 4 {
                continue;
            }
            let kind = u32::from_le_bytes(buf[0..4].try_into().unwrap());
            match kind {
                UHID_OUTPUT => {
                    // uhid_output_req: data[4096], size u16, rtype u8
                    let size_off = 4 + UHID_DATA_MAX;
                    if n >= size_off + 2 {
                        let size = usize::from(u16::from_le_bytes(
                            buf[size_off..size_off + 2].try_into().unwrap(),
                        ))
                        .min(UHID_DATA_MAX);
                        let report = buf[4..4 + size].to_vec();
                        self.handle_output_report(&report)?;
                    }
                }
                UHID_GET_REPORT if n >= 10 => {
                    // get_report_req: id u32, rnum u8, rtype u8;
                    // reply: id u32, err u16, size u16, data[]
                    let id = buf[4..8].to_vec();
                    let rnum = buf[8];
                    let mut ev = vec![0u8; 4 + 4 + 2 + 2 + 1];
                    ev[0..4].copy_from_slice(&UHID_GET_REPORT_REPLY.to_le_bytes());
                    ev[4..8].copy_from_slice(&id);
                    ev[10..12].copy_from_slice(&1u16.to_le_bytes());
                    ev[12] = rnum;
                    self.write_event(&ev)?;
                }
                UHID_SET_REPORT if n >= 12 => {
                    // set_report_req: id u32, rnum u8, rtype u8, size u16, data[]
                    let id = buf[4..8].to_vec();
                    let size = usize::from(u16::from_le_bytes(buf[10..12].try_into().unwrap()))
                        .min(UHID_DATA_MAX);
                    if n >= 12 + size {
                        let report = buf[12..12 + size].to_vec();
                        self.handle_output_report(&report)?;
                    }
                    let mut ev = vec![0u8; 4 + 4 + 2];
                    ev[0..4].copy_from_slice(&UHID_SET_REPORT_REPLY.to_le_bytes());
                    ev[4..8].copy_from_slice(&id);
                    self.write_event(&ev)?;
                }
                _ => {} // START/STOP/OPEN/CLOSE — host state, no action required
            }
        }
        Ok(())
    }
}

fn encode_12bit(values: [u16; 6]) -> [u8; 9] {
    let mut out = [0u8; 9];
    for i in 0..3 {
        let (a, b) = (values[i * 2], values[i * 2 + 1]);
        out[i * 3] = (a & 0xff) as u8;
        out[i * 3 + 1] = ((a >> 8) & 0x0f) as u8 | (((b & 0x0f) as u8) << 4);
        out[i * 3 + 2] = (b >> 4) as u8;
    }
    out
}

/// Reply data of the virtual pad to a host subcommand. Stick calibrations
/// use the same center 2048 / travel 1400 hardcoded in pack_stick,
/// otherwise the host would rescale the sticks with a foreign calibration.
fn subcommand_reply_data(sub: u8, args: &[u8]) -> (u8, Vec<u8>) {
    use switch::subcommand;
    match sub {
        subcommand::DEVICE_INFO => (
            0x82,
            vec![0x03, 0x48, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0x02],
        ),
        subcommand::SPI_READ if args.len() >= 5 => {
            let address = u32::from_le_bytes(args[0..4].try_into().unwrap());
            let len = usize::from(args[4]).min(0x1d);
            let mut data = Vec::with_capacity(5 + len);
            data.extend_from_slice(&address.to_le_bytes());
            data.push(len as u8);
            let payload: Vec<u8> = match address {
                switch::SPI_LEFT_STICK_FACTORY_CAL | switch::SPI_LEFT_STICK_USER_CAL => {
                    encode_12bit([1400, 1400, 2048, 2048, 1400, 1400]).to_vec()
                }
                switch::SPI_RIGHT_STICK_FACTORY_CAL | switch::SPI_RIGHT_STICK_USER_CAL => {
                    encode_12bit([2048, 2048, 1400, 1400, 1400, 1400]).to_vec()
                }
                _ => vec![0; len],
            };
            data.extend(payload.iter().take(len));
            data.resize(5 + len, 0);
            (0x90, data)
        }
        subcommand::GET_VOLTAGE => (0xd0, vec![0x70, 0x17]), // ~6000 mV
        _ => (0x80, Vec::new()),
    }
}

impl VirtualPad for LinuxSwitchPad {
    fn send(&mut self, state: &DeviceState) -> Result<(), PlatformError> {
        self.last_state = *state;
        self.drain_events().map_err(PlatformError::Io)?;
        self.timer = self.timer.wrapping_add(1);
        let report = switch::build_standard_report(state, self.timer);
        let body: [u8; 47] = report[2..49].try_into().unwrap();
        // Switch Pro sends at ~60-120 Hz; the daemon may call send at 1000 Hz.
        // Unchanged state is repeated no more than once per 16 ms (heartbeat
        // for the host), changes go out immediately.
        let heartbeat = self
            .last_sent
            .map(|t| t.elapsed() >= Duration::from_millis(16))
            .unwrap_or(true);
        if body == self.last_body && !heartbeat {
            return Ok(());
        }
        // Audit 2026-12-10 (P1): on a write error we do not update
        // `last_body`/`last_sent` and return the error — the session reconnects
        // instead of leaving the host with a frozen pad.
        self.send_input(&report).map_err(PlatformError::Io)?;
        self.last_body = body;
        self.last_sent = Some(Instant::now());
        Ok(())
    }

    fn poll_ff(&mut self) -> Result<Option<RumbleCommand>, PlatformError> {
        self.drain_events().map_err(PlatformError::Io)?;
        Ok(self.pending_rumble.take())
    }
}

impl Drop for LinuxSwitchPad {
    fn drop(&mut self) {
        let _ = self.file.write_all(&UHID_DESTROY.to_le_bytes());
    }
}

/// Direct hidraw backend with exclusive grab — hides the physical device from SDL/Steam
/// while the daemon runs. On Drop the grab is released (the pad is visible to the system again).
pub struct HidRaw {
    file: std::fs::File,
    grabbed: bool,
    /// HIDIOCGRAB is unavailable on this kernel (7.x removed the ioctl):
    /// set_grabbed is called from the hot session loop on every frame,
    /// and without the latch each call kept hitting the ioctl and logging
    /// a warn — the log grew by ~500 lines/s with a live daemon.
    grab_unsupported: bool,
}

const HIDIOCGRAB: libc::c_ulong = 0x4004_4801;

impl HidRaw {
    pub fn open(path: &str) -> std::io::Result<Self> {
        use std::os::fd::AsRawFd;
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)?;
        // Grab is best-effort: on newer kernels (7.x) HIDIOCGRAB was removed,
        // hiding the physical device from SDL/Steam then goes through environment.d.
        // The ioctl argument is an int VALUE (not a pointer): the kernel treats arg
        // as 0/1, a variable's address is always != 0 and ungrab would not work.
        let rc = unsafe { libc::ioctl(file.as_raw_fd(), HIDIOCGRAB, 1 as libc::c_int) };
        let grabbed = rc >= 0;
        if grabbed {
            tracing::info!(path, "hidraw захвачен (exclusive grab)");
        } else {
            tracing::warn!(
                path,
                "HIDIOCGRAB недоступен — работаем без grab; скрытие через environment.d"
            );
        }
        Ok(Self {
            file,
            grabbed,
            grab_unsupported: !grabbed,
        })
    }

    /// Enable/disable the exclusive grab: in native output mode the
    /// physical gamepad must remain visible to games. On 7.x kernels
    /// HIDIOCGRAB is unavailable, so grabbed stays false and the call is a no-op.
    pub fn set_grabbed(&mut self, grab: bool) {
        use std::os::fd::AsRawFd;
        if grab == self.grabbed || self.grab_unsupported {
            return;
        }
        let rc = unsafe {
            libc::ioctl(
                self.file.as_raw_fd(),
                HIDIOCGRAB,
                i32::from(grab) as libc::c_int,
            )
        };
        if rc >= 0 {
            self.grabbed = grab;
            tracing::info!(grabbed = grab, "hidraw grab переключён");
        } else {
            // Latch the unsupported state: without this, grabbed stays
            // false and every session frame repeated the ioctl + warn
            // (509 MB of log per day with a live daemon).
            self.grab_unsupported = true;
            if grab {
                tracing::warn!("HIDIOCGRAB недоступен — физический геймпад останется виден играм");
            }
        }
    }

    /// Read with a timeout via poll. 0 = no data within the timeout.
    pub fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: u16) -> std::io::Result<usize> {
        use nix::poll::{poll, PollFd, PollFlags};
        use std::os::fd::AsFd;
        let mut fds = [PollFd::new(self.file.as_fd(), PollFlags::POLLIN)];
        let n = poll(&mut fds, timeout_ms).map_err(|e| std::io::Error::other(e.to_string()))?;
        if n == 0 {
            return Ok(0);
        }
        // Device disconnect: POLLHUP used to be indistinguishable from
        // "no data", and the loop could spin on a dead fd forever.
        if let Some(re) = fds[0].revents() {
            if re.contains(PollFlags::POLLHUP) || re.contains(PollFlags::POLLERR) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::BrokenPipe,
                    "hidraw отключён (POLLHUP/POLLERR)",
                ));
            }
        }
        use std::io::Read;
        self.file.read(buf)
    }

    pub fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        use std::io::Write;
        // Audit 2026-12-10: a short write (EINTR/partial hidraw write)
        // used to be lost silently; write_all guarantees the whole report.
        self.file.write_all(data)?;
        Ok(data.len())
    }
}

impl Drop for HidRaw {
    fn drop(&mut self) {
        if self.grabbed {
            use std::os::fd::AsRawFd;
            unsafe {
                libc::ioctl(self.file.as_raw_fd(), HIDIOCGRAB, 0 as libc::c_int);
            }
            tracing::info!("hidraw освобождён (ungrab)");
        }
    }
}

/// Parses a HID_ID like `0003:000004B4:00002412` into (vid, pid).
pub fn parse_hid_id(s: &str) -> Option<(u16, u16)> {
    let mut it = s.split(':');
    let _bus = it.next()?;
    let vid = u16::from_str_radix(it.next()?, 16).ok()?;
    let pid = u16::from_str_radix(it.next()?, 16).ok()?;
    Some((vid, pid))
}

/// Extracts (vid, pid) from a syspath segment like `0003:04B4:2412.001C`
/// (fallback when the hidraw udev event has no HID_ID property).
pub fn parse_syspath_ids(path: &std::path::Path) -> Option<(u16, u16)> {
    for comp in path.components() {
        let Some(seg) = comp.as_os_str().to_str() else {
            continue;
        };
        let parts: Vec<&str> = seg.split(':').collect();
        if parts.len() == 3 && parts[0].len() == 4 {
            let pid_str = parts[2].split('.').next().unwrap_or(parts[2]);
            if let (Ok(v), Ok(p)) = (
                u16::from_str_radix(parts[1], 16),
                u16::from_str_radix(pid_str, 16),
            ) {
                return Some((v, p));
            }
        }
    }
    None
}

fn classify_hotplug(connected: bool, vid: u16, pid: u16, path: String) -> Option<HotplugEvent> {
    // Audit 2026-12-10: only devices the daemon session knows how to open
    // (V1/Switch/XInput) — V2 PIDs no longer produce false Connected events.
    if !flydigi_proto::discovery::is_supported_known(vid, pid) {
        return None;
    }
    Some(if connected {
        HotplugEvent::Connected { vid, pid, path }
    } else {
        HotplugEvent::Disconnected { vid, pid, path }
    })
}

/// Dedup of interfaces of the same device: V1 exposes several hidraw nodes with
/// one VID/PID (game/mouse/vendor) — Connected is emitted only when the FIRST
/// interface appears, Disconnected when the LAST one goes away.
fn dedup_hotplug(
    connected: &mut std::collections::HashMap<(u16, u16), std::collections::HashSet<String>>,
    event: HotplugEvent,
) -> Option<HotplugEvent> {
    match event {
        HotplugEvent::Connected { vid, pid, path } => {
            let set = connected.entry((vid, pid)).or_default();
            if set.insert(path.clone()) && set.len() == 1 {
                Some(HotplugEvent::Connected { vid, pid, path })
            } else {
                None
            }
        }
        HotplugEvent::Disconnected { vid, pid, path } => {
            let set = connected.get_mut(&(vid, pid))?;
            set.remove(&path);
            if set.is_empty() {
                connected.remove(&(vid, pid));
                Some(HotplugEvent::Disconnected { vid, pid, path })
            } else {
                None
            }
        }
    }
}

/// udev-based hotplug monitor: hidraw events (add/bind/remove/unbind).
/// Complements polling discovery in the daemon: reconnects of hidraw devices
/// (Flydigi V1, Switch Pro) are visible immediately, not at the next one-second poll.
/// XInput/Sony live in evdev (the input subsystem) and are NOT covered by the monitor:
/// their connection is detected by the one-second polling. Extending the monitor to
/// input would require filtering out our own virtual devices (uinput/uhid also appear
/// in input) and handling remove events when udev unbinds the game iface — deferred
/// (audit 2026-12-13, P3-5).
pub struct UdevHotplug {
    socket: udev::MonitorSocket,
    connected: std::collections::HashMap<(u16, u16), std::collections::HashSet<String>>,
}

impl UdevHotplug {
    pub fn new() -> std::io::Result<Self> {
        let socket = udev::MonitorBuilder::new()?
            .match_subsystem("hidraw")?
            .listen()?;
        tracing::info!("udev-hotplug: монитор hidraw запущен");
        Ok(Self {
            socket,
            connected: std::collections::HashMap::new(),
        })
    }
}

impl HotplugMonitor for UdevHotplug {
    fn next_event(&mut self) -> Option<HotplugEvent> {
        for ev in self.socket.iter() {
            tracing::debug!(
                event = ?ev.event_type(),
                syspath = %ev.syspath().display(),
                "udev: сырое событие hidraw"
            );
            let connected = match ev.event_type() {
                udev::EventType::Add | udev::EventType::Bind => true,
                udev::EventType::Remove | udev::EventType::Unbind => false,
                _ => continue,
            };
            let ids = ev
                .property_value("HID_ID")
                .and_then(|s| s.to_str())
                .and_then(parse_hid_id)
                .or_else(|| parse_syspath_ids(ev.syspath()));
            if let Some((vid, pid)) = ids {
                let path = ev.syspath().to_string_lossy().into_owned();
                if let Some(e) = classify_hotplug(connected, vid, pid, path) {
                    if let Some(e) = dedup_hotplug(&mut self.connected, e) {
                        return Some(e);
                    }
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotplug_parse_hid_id() {
        assert_eq!(
            parse_hid_id("0003:000004B4:00002412"),
            Some((0x04b4, 0x2412))
        );
        assert_eq!(parse_hid_id("junk"), None);
        assert_eq!(parse_hid_id("0003:04B4"), None);
    }

    #[test]
    fn hotplug_parse_syspath() {
        let p = std::path::Path::new(
            "/sys/devices/pci0000:00/usb5/5-1/5-1:1.2/0003:04B4:2412.001C/hidraw/hidraw6",
        );
        assert_eq!(parse_syspath_ids(p), Some((0x04b4, 0x2412)));
        let other = std::path::Path::new("/sys/devices/virtual/input/input0");
        assert_eq!(parse_syspath_ids(other), None);
    }

    #[test]
    fn physical_mouse_excludes_virtual_and_pad_interfaces() {
        // Our virtual mouse and the pad's mouse interface are not sources.
        assert!(is_excluded_mouse_name("FlyStation Virtual Mouse"));
        assert!(is_excluded_mouse_name("Flydigi Flydigi VADER4"));
        assert!(is_excluded_mouse_name("Flydigi Vader 4 Pro"));
        // A real mouse passes (case does not matter).
        assert!(!is_excluded_mouse_name("MCHOSE A7 V2 Ultra"));
        assert!(!is_excluded_mouse_name("Logitech USB Optical Mouse"));
    }

    #[test]
    fn physical_mouse_score_skips_touchpads_and_prefers_real_mice() {
        // A touchpad is not a candidate, even with BTN_LEFT and REL axes.
        assert_eq!(physical_mouse_score("ELAN Touchpad", true), None);
        assert_eq!(physical_mouse_score("Synaptics TrackPad", true), None);
        // Our virtual mouse and the pad interface are excluded too.
        assert_eq!(
            physical_mouse_score("FlyStation Virtual Mouse", false),
            None
        );
        // A real mouse without absolute axes beats a receiver with ABS.
        let mouse = physical_mouse_score("Logitech USB Optical Mouse", false).unwrap();
        let receiver = physical_mouse_score("USB Receiver", true).unwrap();
        assert!(mouse > receiver);
    }

    #[test]
    fn hotplug_classify_filters_foreign_devices() {
        assert!(matches!(
            classify_hotplug(true, 0x04b4, 0x2412, "hidraw6".into()),
            Some(HotplugEvent::Connected {
                vid: 0x04b4,
                pid: 0x2412,
                ..
            })
        ));
        assert!(matches!(
            classify_hotplug(false, 0x04b4, 0x2412, "hidraw6".into()),
            Some(HotplugEvent::Disconnected {
                vid: 0x04b4,
                pid: 0x2412,
                ..
            })
        ));
        // Sony DS4/DualSense via evdev are supported; DS3 is not.
        assert!(classify_hotplug(true, 0x054c, 0x05c4, "hidraw9".into()).is_some());
        assert!(classify_hotplug(true, 0x054c, 0x0ce6, "hidraw9".into()).is_some());
        assert!(classify_hotplug(true, 0x054c, 0x0df2, "hidraw9".into()).is_some());
        assert_eq!(
            classify_hotplug(true, 0x054c, 0x0268, "hidraw9".into()),
            None
        );
        // Flydigi V2 PID: the session cannot open it — no Connected emitted.
        assert_eq!(
            classify_hotplug(true, 0x37d7, 0x2501, "hidraw9".into()),
            None
        );
        // Switch Pro is supported.
        assert!(classify_hotplug(true, 0x057e, 0x2009, "hidraw1".into()).is_some());
    }

    #[test]
    fn hotplug_dedup_emits_once_per_device() {
        // Audit 2026-12-10: multiple hidraw interfaces of one device
        // produced duplicate Connected/Disconnected per interface.
        let mut connected: std::collections::HashMap<
            (u16, u16),
            std::collections::HashSet<String>,
        > = Default::default();
        let conn = |path: &str| HotplugEvent::Connected {
            vid: 0x04b4,
            pid: 0x2412,
            path: path.into(),
        };
        let disc = |path: &str| HotplugEvent::Disconnected {
            vid: 0x04b4,
            pid: 0x2412,
            path: path.into(),
        };
        assert!(dedup_hotplug(&mut connected, conn("hidraw0")).is_some());
        assert!(dedup_hotplug(&mut connected, conn("hidraw1")).is_none());
        assert!(dedup_hotplug(&mut connected, conn("hidraw0")).is_none());
        assert!(dedup_hotplug(&mut connected, disc("hidraw0")).is_none());
        assert!(dedup_hotplug(&mut connected, disc("hidraw1")).is_some());
        assert!(dedup_hotplug(&mut connected, disc("hidraw1")).is_none());
    }

    #[test]
    fn pad_events_all_buttons_and_axes_fit_buffer() {
        // P0 regression from the 2026-12-10 audit: a hardcoded 27-event buffer
        // with a maximum of 20 buttons + 8 axes = 28 panicked on a frame where
        // everything changed at once.
        let all_buttons = BUTTON_MAP
            .iter()
            .fold(Buttons::empty(), |acc, (flag, _)| acc | *flag);
        let state = DeviceState {
            buttons: all_buttons,
            hat: Hat::UpRight,
            lx: 32767,
            ly: -32768,
            rx: 12345,
            ry: -12345,
            lt: 255,
            rt: 128,
            ..DeviceState::default()
        };
        let (_ev, n) = collect_pad_events(&state, Buttons::empty(), [0; 8]);
        assert_eq!(n, MAX_PAD_EVENTS);
        assert_eq!(n, BUTTON_MAP.len() + 8);
    }

    #[test]
    fn pad_events_unchanged_state_is_empty() {
        let state = DeviceState {
            buttons: Buttons::A | Buttons::M1,
            hat: Hat::DownLeft,
            lx: 100,
            lt: 42,
            ..DeviceState::default()
        };
        let last_axes = [100, 0, 0, 0, 42, 0, -1, 1];
        let (_ev, n) = collect_pad_events(&state, state.buttons, last_axes);
        assert_eq!(n, 0);
    }

    #[test]
    fn uinput_evdev_loopback_button_and_axis() {
        use std::thread;

        // Remember existing devices: with the daemon running the system already
        // has a FlyStation Virtual Pad with the same name, and the test must
        // read its own device, not the first one with that name.
        let before: std::collections::HashSet<std::path::PathBuf> =
            evdev::enumerate().map(|(p, _)| p).collect();
        let mut pad = match LinuxPad::new() {
            Ok(pad) => pad,
            Err(e) => {
                // On a CI runner /dev/uinput may be unavailable (root-only
                // or the module is not loaded) — skip, do not fail the run.
                // The CI step grants access, so normally the test does run.
                eprintln!("skipping uinput loopback: /dev/uinput unavailable: {e}");
                return;
            }
        };
        let mut dev = None;
        // udev/sysfs exposure may lag the successful uinput create; on a
        // CI runner udev may be slow or not create the node at all.
        for _ in 0..150 {
            if let Some((_, d)) = evdev::enumerate()
                .find(|(p, d)| d.name() == Some("FlyStation Virtual Pad") && !before.contains(p))
            {
                dev = Some(d);
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let mut dev = match dev {
            Some(d) => d,
            None => {
                eprintln!(
                    "skipping uinput loopback: evdev node did not appear within 3 s \
                     (udev unavailable on this host?)"
                );
                return;
            }
        };
        dev.set_nonblocking(true).expect("set evdev nonblocking");

        let state = DeviceState {
            buttons: Buttons::A,
            lx: 12345,
            hat: Hat::Up,
            ..DeviceState::default()
        };
        pad.send(&state).expect("emit state to uinput");

        // Kernel dispatch from uinput to evdev is asynchronous.
        let mut seen_button = false;
        let mut seen_axis = false;
        let mut seen_hat = false;
        for _ in 0..50 {
            match dev.fetch_events() {
                Ok(events) => {
                    for ev in events {
                        if ev.event_type() == EventType::KEY
                            && ev.code() == KeyCode::BTN_SOUTH.0
                            && ev.value() == 1
                        {
                            seen_button = true;
                        }
                        if ev.event_type() == EventType::ABSOLUTE
                            && ev.code() == AbsoluteAxisCode::ABS_X.0
                            && ev.value() == 12345
                        {
                            seen_axis = true;
                        }
                        if ev.event_type() == EventType::ABSOLUTE
                            && ev.code() == AbsoluteAxisCode::ABS_HAT0Y.0
                            && ev.value() == -1
                        {
                            seen_hat = true;
                        }
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(e) => panic!("read evdev loopback: {e}"),
            }
            if seen_button && seen_axis && seen_hat {
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
        assert!(seen_button, "BTN_SOUTH press returned through evdev");
        assert!(seen_axis, "ABS_X value returned through evdev");
        assert!(seen_hat, "ABS_HAT0Y value returned through evdev");
    }

    #[test]
    fn ff_play_returns_command_without_mirroring_triggers() {
        let mut t = FfTracker::default();
        t.upload(1, 0x8000, 0x4000, 2000, 0);
        let cmd = t.play(1, Instant::now(), 1).unwrap();
        assert_eq!(
            cmd,
            RumbleCommand {
                left: 0x8000,
                right: 0x4000,
                left_trigger: 0,
                right_trigger: 0
            }
        );
        assert_eq!(RumbleCommand::from_ff(0x8000, 0x4000), cmd);
    }

    #[test]
    fn ff_watchdog_stops_after_deadline() {
        let mut t = FfTracker::default();
        let now = Instant::now();
        t.upload(1, 0xFFFF, 0xFFFF, 100, 0);
        assert!(t.play(1, now, 1).is_some());
        assert_eq!(t.poll_watchdog(now + Duration::from_millis(50)), None);
        assert_eq!(
            t.poll_watchdog(now + Duration::from_millis(150)),
            Some(RumbleCommand::STOP)
        );
        // Polling again after the watchdog fired — silence.
        assert_eq!(t.poll_watchdog(now + Duration::from_millis(500)), None);
    }

    #[test]
    fn ff_watchdog_accounts_delay_and_repeats() {
        // Audit 2026-12-10: deadline = delay + length × repeats.
        let mut t = FfTracker::default();
        let now = Instant::now();
        t.upload(1, 0xFFFF, 0xFFFF, 100, 50);
        assert!(t.play(1, now, 3).is_some());
        // 50 + 100*3 = 350 ms: still playing at 349, stopped at 350.
        assert_eq!(t.poll_watchdog(now + Duration::from_millis(349)), None);
        assert_eq!(
            t.poll_watchdog(now + Duration::from_millis(350)),
            Some(RumbleCommand::STOP)
        );
    }

    #[test]
    fn ff_watchdog_uses_default_for_infinite_effect() {
        let mut t = FfTracker::default();
        let now = Instant::now();
        t.upload(1, 0xFFFF, 0, 0, 0);
        assert!(t.play(1, now, 1).is_some());
        assert_eq!(
            t.poll_watchdog(now + Duration::from_millis(FF_WATCHDOG_DEFAULT_MS - 1)),
            None
        );
        assert_eq!(
            t.poll_watchdog(now + Duration::from_millis(FF_WATCHDOG_DEFAULT_MS + 1)),
            Some(RumbleCommand::STOP)
        );
    }

    #[test]
    fn ff_erase_playing_effect_stops() {
        let mut t = FfTracker::default();
        t.upload(1, 0xFFFF, 0xFFFF, 2000, 0);
        assert!(t.play(1, Instant::now(), 1).is_some());
        assert_eq!(t.erase(1), Some(RumbleCommand::STOP));
        // Erase of a non-playing/unknown effect is not an event.
        assert_eq!(t.erase(1), None);
        assert_eq!(t.erase(99), None);
    }

    #[test]
    fn ff_stop_one_of_two_keeps_other_playing() {
        let mut t = FfTracker::default();
        let now = Instant::now();
        t.upload(1, 0x1111, 0x2222, 2000, 0);
        t.upload(2, 0x3333, 0x4444, 2000, 0);
        assert!(t.play(1, now, 1).is_some());
        let both = t.play(2, now, 1).unwrap();
        assert_eq!((both.left, both.right), (0x3333, 0x4444));
        let rest = t.stop_playing(2).unwrap();
        assert_eq!((rest.left, rest.right), (0x1111, 0x2222));
        assert_eq!(t.stop_playing(1), Some(RumbleCommand::STOP));
        assert_eq!(t.stop_playing(1), None);
    }

    #[test]
    fn ff_watchdog_expires_only_deadlined_effect() {
        let mut t = FfTracker::default();
        let now = Instant::now();
        t.upload(1, 0x1111, 0x1111, 100, 0);
        t.upload(2, 0x8000, 0x8000, 5000, 0);
        t.play(1, now, 1);
        t.play(2, now, 1);
        // The short effect expired — the long one keeps playing.
        let cmd = t
            .poll_watchdog(now + Duration::from_millis(150))
            .expect("короткий эффект истёк");
        assert_eq!((cmd.left, cmd.right), (0x8000, 0x8000));
        assert_eq!(t.poll_watchdog(now + Duration::from_millis(200)), None);
        // The long one expired too — STOP.
        assert_eq!(
            t.poll_watchdog(now + Duration::from_millis(6000)),
            Some(RumbleCommand::STOP)
        );
    }

    #[test]
    fn keyboard_codes_cover_canonical_vdev_list() {
        // The canonical vdev list and parse_key_code must not diverge:
        // profile validation relies on vdev, output on parse_key_code.
        for name in vdev::KEY_NAMES {
            assert!(
                parse_key_code(name).is_some(),
                "vdev-клавиша не поддержана parse_key_code: {name}"
            );
        }
        for name in vdev::MOUSE_BUTTON_NAMES {
            // The wheel is the REL_WHEEL axis, not a KeyCode: parse_mouse_button
            // returns None for it, routing goes through wheel_delta.
            if wheel_delta(name, true).is_some() {
                assert!(parse_mouse_button(name).is_none());
                continue;
            }
            assert!(parse_mouse_button(name).is_some());
        }
    }

    #[test]
    fn wheel_pseudo_buttons_scroll_once_on_press() {
        assert_eq!(wheel_delta("BTN_WHEEL_UP", true), Some(1));
        assert_eq!(wheel_delta("BTN_WHEEL_DOWN", true), Some(-1));
        assert_eq!(wheel_delta("BTN_WHEEL_UP", false), Some(0));
        assert_eq!(wheel_delta("BTN_WHEEL_DOWN", false), Some(0));
        assert_eq!(wheel_delta("BTN_LEFT", true), None);
    }
}
