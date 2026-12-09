//! Linux-бэкенд PAL: виртуальный геймпад через uinput (evdev crate).
//!
//! Раскладка Xbox-типа + доп. кнопки M1–M4/C/Z (BTN_TRIGGER_HAPPY1..6).
//! FF_RUMBLE: upload/erase/play опрашиваются неблокирующе в общем цикле.
//! uhid (DS4/Switch) — следующая итерация Фазы 2.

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
use flydigi_proto::switch;
use flydigi_proto::xinput::{self, XInputState};
use flydigi_proto::{Buttons, DeviceState, Hat};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::time::{Duration, Instant};

pub struct LinuxOutput;

impl OutputBackend for LinuxOutput {
    fn create_pad(&self, model: vdev::PadModel) -> Result<Box<dyn VirtualPad>, PlatformError> {
        // Xbox360 — uinput, SwitchPro — uhid (057e:2009, репорты 0x30/0x21,
        // subcommand и HD-rumble хоста). Остальные модели не должны молча
        // подменяться реализованными (аудит P2).
        match model {
            vdev::PadModel::Xbox360 => {
                let pad = LinuxPad::new().map_err(|e| PlatformError::Other(e.to_string()))?;
                Ok(Box::new(pad))
            }
            vdev::PadModel::SwitchPro => {
                let pad = LinuxSwitchPad::new().map_err(|e| PlatformError::Other(e.to_string()))?;
                Ok(Box::new(pad))
            }
            other => Err(PlatformError::Other(format!(
                "виртуальный пад {other:?} пока не реализован: доступны Xbox360 и SwitchPro"
            ))),
        }
    }

    fn create_keyboard(&self) -> Result<Box<dyn VirtualKeyboard>, PlatformError> {
        let kb = LinuxKeyboard::new().map_err(|e| PlatformError::Other(e.to_string()))?;
        Ok(Box::new(kb))
    }

    fn create_mouse(&self) -> Result<Box<dyn VirtualMouse>, PlatformError> {
        let mouse = LinuxMouse::new().map_err(|e| PlatformError::Other(e.to_string()))?;
        Ok(Box::new(mouse))
    }

    fn create_physical_mouse(&self) -> Result<Box<dyn PhysicalMouse>, PlatformError> {
        let mouse = LinuxPhysicalMouse::new().map_err(|e| PlatformError::Other(e.to_string()))?;
        Ok(Box::new(mouse))
    }
}

/// Строковый код клавиши движка ("KEY_*") -> evdev KeyCode.
/// Поддерживаются буквы, цифры, F1-F12, модификаторы, стрелки и служебные клавиши.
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
        _ => return None,
    })
}

/// Все коды, которые виртуальная клавиатура объявляет ядру.
/// Список — канонический vdev::KEY_NAMES (общий с валидацией профилей).
fn keyboard_codes() -> Vec<KeyCode> {
    vdev::KEY_NAMES
        .iter()
        .filter_map(|n| parse_key_code(n))
        .collect()
}

/// Строковый код кнопки мыши движка ("BTN_*") -> evdev KeyCode.
/// Колесо (`BTN_WHEEL_*`) — не кнопка, а ось REL_WHEEL: здесь None.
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

/// Pseudo-кнопки колеса: нажатие — один щелчок прокрутки, отпускание —
/// ничего. `None` — обычная кнопка мыши.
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
            .map_err(|e| PlatformError::Other(e.to_string()))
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
            .map_err(|e| PlatformError::Other(e.to_string()))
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
        self.dev
            .emit(&ev[..n])
            .map_err(|e| PlatformError::Other(e.to_string()))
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
            .map_err(|e| PlatformError::Other(e.to_string()))
    }
}

/// Имена, которые не могут быть источником mouse→stick: наша виртуальная
/// мышь и любые интерфейсы самого пада (у Vader 4 Pro есть собственный
/// мышиный интерфейс `Flydigi Flydigi VADER4`, иначе он выбирался первым
/// вместо настоящей мыши).
fn is_excluded_mouse_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("flystation") || lower.contains("flydigi")
}

/// Тачпад/трекпад источником mouse→stick быть не должен: у него есть
/// REL_X/REL_Y и BTN_LEFT, и раньше он мог выиграть перебор первым.
fn is_touchpad_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("touchpad") || lower.contains("trackpad")
}

/// Оценка кандидата в физические мыши для mouse→stick (P1): None —
/// не кандидат (наша виртуальная мышь, интерфейс пада, тачпад),
/// иначе очки: настоящая мышь (нет абсолютных осей, «mouse» в имени)
/// выигрывает у безымянных приёмников и прочих REL-устройств.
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

/// Физическая мышь для mouse→stick: лучшее по оценке evdev-устройство
/// с REL_X/REL_Y и BTN_LEFT, кроме нашей виртуальной мыши, интерфейсов
/// пада и тачпадов. Открывается без grab: чтение из evdev не отбирает
/// события у других читателей.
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

/// Сумма REL_X/REL_Y из пачки событий — чистая функция для тестов.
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
                Err(e) => return Err(PlatformError::Other(e.to_string())),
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

/// Найти evdev-устройство Vader 4 Pro в XInput-режиме (045e:028e).
/// Наш виртуальный пад имеет другой VID/PID и сюда не попадает.
pub fn find_xinput_path() -> Option<std::path::PathBuf> {
    evdev::enumerate().find_map(|(path, dev)| {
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
                axes.contains(AbsoluteAxisCode::ABS_X) && axes.contains(AbsoluteAxisCode::ABS_HAT0X)
            })
            .unwrap_or(false);
        (has_buttons && has_axes).then_some(path)
    })
}

/// Найти evdev-устройство Nintendo Switch Pro Controller (057e:2009),
/// которое создаёт hid-nintendo параллельно с hidraw. Наш виртуальный
/// пад имеет VID/PID Xbox 360 и сюда не попадает.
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

/// Grab физического evdev Switch Pro на время сессии демона.
/// hidraw grab (HIDIOCGRAB) на ядрах 7.x недоступен и evdev не скрывает,
/// поэтому без этого grab игры получали бы ввод дважды: напрямую от
/// hid-nintendo и через виртуальный пад демона. События grabbed-устройства
/// не читаются — ввод идёт только из hidraw; держатель просто живёт
/// до конца сессии, Drop снимает grab.
pub struct SwitchEvdevGrab {
    dev: evdev::Device,
    grabbed: bool,
}

impl SwitchEvdevGrab {
    pub fn open(path: &std::path::Path) -> std::io::Result<Self> {
        let mut dev = evdev::Device::open(path)?;
        dev.set_nonblocking(true)?;
        let grabbed = match dev.grab() {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!(error = %e, path = %path.display(), "evdev grab Switch Pro не удался; физический пад останется виден играм");
                false
            }
        };
        tracing::info!(path = %path.display(), grabbed, "физический evdev Switch Pro открыт для grab");
        Ok(Self { dev, grabbed })
    }
}

impl SwitchEvdevGrab {
    /// Включить/выключить захват: в родном режиме вывода физический
    /// пад должен остаться виден играм, захват снимается.
    pub fn set_grabbed(&mut self, grab: bool) {
        if grab == self.grabbed {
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

/// Найти и захватить физический evdev Switch Pro, если он есть.
/// None — не найден или не открылся: сессия hidraw всё равно работает,
/// скрытие тогда остаётся только на SDL ignore в environment.d.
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

/// Физический XInput-пад через evdev/xpad: grab скрывает его от игр,
/// события складываются в DeviceState чистым парсером flydigi-proto.
pub struct XInputPad {
    dev: evdev::Device,
    state: XInputState,
    grabbed: bool,
    ff_effect: Option<FFEffect>,
    last_rumble: RumbleCommand,
}

impl XInputPad {
    pub fn open(path: &std::path::Path) -> std::io::Result<Self> {
        let mut dev = evdev::Device::open(path)?;
        dev.set_nonblocking(true)?;
        let grabbed = match dev.grab() {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!(error = %e, path = %path.display(), "evdev grab XInput не удался; физический пад останется виден играм");
                false
            }
        };
        let mut state = XInputState::new();
        if let Ok(keys) = dev.get_key_state() {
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
        if let Ok(abs) = dev.get_abs_state() {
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
        tracing::info!(path = %path.display(), grabbed, "XInput-геймпад открыт через evdev");
        Ok(Self {
            dev,
            state,
            grabbed,
            ff_effect: None,
            last_rumble: RumbleCommand::STOP,
        })
    }

    pub fn state(&self) -> DeviceState {
        self.state.state()
    }

    /// Включить/выключить захват: в родном режиме вывода физический
    /// XInput-пад должен остаться виден играм, захват снимается;
    /// события при этом продолжают читаться для маппинга клавиатуры.
    pub fn set_grabbed(&mut self, grab: bool) {
        if grab == self.grabbed {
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
                tracing::warn!(error = %e, grab, "не удалось переключить evdev grab XInput");
            }
        }
    }

    /// Ждать события до timeout_ms и применить их к состоянию.
    /// Ok(false) — таймаут без событий; отключение — BrokenPipe.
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
            let events: Vec<InputEvent> = match self.dev.fetch_events() {
                Ok(it) => it.collect(),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(e) => return Err(e),
            };
            if events.is_empty() {
                break;
            }
            for ev in events {
                changed |= self.state.apply(ev.event_type().0, ev.code(), ev.value());
            }
        }
        Ok(changed)
    }

    /// Проверка живости устройства: evdev в простое событий не шлёт,
    /// поэтому молчание — норма, а не stall (в отличие от V1, который
    /// стримит ~1000 Гц). Периодический ioctl EVIOCGABS подтверждает,
    /// что fd ещё привязан к устройству; после отключения он вернёт
    /// ENODEV, и сессия переоткроется.
    pub fn check_alive(&mut self) -> std::io::Result<()> {
        let _ = self.dev.get_abs_state()?;
        Ok(())
    }

    /// Вибрация через evdev FF_RUMBLE. Отдельных моторов триггеров
    /// у XInput нет, поэтому LT добавляется к левому мотору, а RT —
    /// к правому: иначе проверка триггеров молчала (при left=right=0
    /// код сразу уходил в стоп). Эффект загружается один раз и
    /// переиспользуется через update().
    pub fn set_rumble(&mut self, cmd: RumbleCommand) -> std::io::Result<()> {
        let cmd = RumbleCommand {
            left: cmd.left.max(cmd.left_trigger),
            right: cmd.right.max(cmd.right_trigger),
            left_trigger: 0,
            right_trigger: 0,
        };
        if cmd == self.last_rumble {
            return Ok(());
        }
        if cmd.left == 0 && cmd.right == 0 {
            if let Some(effect) = self.ff_effect.as_mut() {
                effect.stop()?;
            }
            self.last_rumble = cmd;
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
        match self.ff_effect.as_mut() {
            Some(effect) => effect.update(data)?,
            None => self.ff_effect = Some(self.dev.upload_ff_effect(data)?),
        }
        if let Some(effect) = self.ff_effect.as_mut() {
            effect.play(1)?;
        }
        self.last_rumble = cmd;
        Ok(())
    }
}

impl Drop for XInputPad {
    fn drop(&mut self) {
        if let Some(effect) = self.ff_effect.as_mut() {
            let _ = effect.stop();
        }
        // FFEffect при drop сам стирает эффект (EVIOCRMFF).
        self.ff_effect = None;
        if self.grabbed {
            let _ = self.dev.ungrab();
        }
    }
}

/// Соответствие флагов DeviceState кнопкам evdev (раскладка SDL/Xbox).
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

fn hat_xy(h: Hat) -> (i32, i32) {
    match h {
        Hat::Up => (0, -1),
        Hat::UpRight => (1, -1),
        Hat::Right => (1, 0),
        Hat::DownRight => (1, 1),
        Hat::Down => (0, 1),
        Hat::DownLeft => (-1, 1),
        Hat::Left => (-1, 0),
        Hat::UpLeft => (-1, -1),
        Hat::Center => (0, 0),
    }
}

/// Watchdog вибрации: физический пад вибрирует, пока не получит пакет с
/// нулями, поэтому играющий эффект обязан остановиться сам, даже если
/// игра/ядро не прислали stop или erase. Дедлайн — длительность эффекта
/// (replay.length); для бесконечных эффектов (length == 0) — DEFAULT,
/// и в любом случае не дольше MAX.
pub const FF_WATCHDOG_DEFAULT_MS: u64 = 3_000;
pub const FF_WATCHDOG_MAX_MS: u64 = 10_000;

#[derive(Debug, Clone, Copy)]
struct EffectInfo {
    strong: u16,
    weak: u16,
    length_ms: u16,
}

/// Чистое состояние FF (без uinput) — тестируется без железа.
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

    pub fn upload(&mut self, id: i16, strong: u16, weak: u16, length_ms: u16) {
        self.effects.insert(
            id,
            EffectInfo {
                strong,
                weak,
                length_ms,
            },
        );
    }

    /// Erase играющего эффекта: если играющих не осталось — обязательный
    /// STOP на физический пад, иначе — пересчитанная текущая команда.
    pub fn erase(&mut self, id: i16) -> Option<RumbleCommand> {
        self.effects.remove(&id);
        self.playing.remove(&id)?;
        if self.playing.is_empty() {
            Some(RumbleCommand::STOP)
        } else {
            Some(self.current())
        }
    }

    pub fn play(&mut self, id: i16, now: Instant) -> Option<RumbleCommand> {
        let info = self.effects.get(&id)?;
        let ms = if info.length_ms == 0 {
            FF_WATCHDOG_DEFAULT_MS
        } else {
            (info.length_ms as u64).min(FF_WATCHDOG_MAX_MS)
        };
        self.playing.insert(id, now + Duration::from_millis(ms));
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

    /// Срабатывает, когда дедлайн хотя бы одного играющего эффекта истёк.
    /// Останавливаются ТОЛЬКО истёкшие эффекты; остальные продолжают
    /// играть, наружу — пересчитанная команда (или STOP, если не осталось).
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

/// Метрики латентности горячего пути (read → send) без аллокаций:
/// фиксированный буфер сэмплов, сортировка — только при снапшоте
/// (раз в секунду), после чего буфер сбрасывается.
#[derive(Debug)]
pub struct LatencyMetrics {
    samples: [u64; 2048],
    count: usize,
    frames: u64,
}

impl Default for LatencyMetrics {
    fn default() -> Self {
        Self {
            samples: [0; 2048],
            count: 0,
            frames: 0,
        }
    }
}

impl LatencyMetrics {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn observe(&mut self, d: Duration) {
        self.frames += 1;
        if self.count < self.samples.len() {
            self.samples[self.count] = d.as_micros() as u64;
            self.count += 1;
        }
    }

    /// Возвращает (кадров за интервал, p50 мкс, p95 мкс, max мкс)
    /// и сбрасывает счётчики.
    pub fn snapshot_and_reset(&mut self) -> (u64, u64, u64, u64) {
        let hz = self.frames;
        let (mut p50, mut p95, mut max) = (0, 0, 0);
        if self.count > 0 {
            self.samples[..self.count].sort_unstable();
            p50 = self.samples[self.count / 2];
            p95 = self.samples[self.count * 95 / 100];
            max = self.samples[self.count - 1];
        }
        self.count = 0;
        self.frames = 0;
        (hz, p50, p95, max)
    }
}

pub struct LinuxPad {
    dev: VirtualDevice,
    last: Buttons,
    /// Последние отправленные значения осей [X, Y, RX, RY, Z, RZ, HAT0X, HAT0Y].
    last_axes: [i32; 8],
    ff: FfTracker,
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
        // Неблокирующий режим: FF-события опрашиваются в общем цикле без блокировки.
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
        })
    }
}

impl VirtualPad for LinuxPad {
    fn send(&mut self, s: &DeviceState) -> Result<(), PlatformError> {
        // Горячий путь (до 1000 Гц): фиксированный буфер на стеке, без аллокаций;
        // события шлём только для того, что изменилось с прошлого кадра.
        let mut ev = [InputEvent::new(EventType::KEY.0, 0, 0); 27];
        let mut n = 0usize;

        // Кнопки — только изменения.
        let changed = s.buttons ^ self.last;
        for (flag, code) in BUTTON_MAP {
            if changed.contains(flag) {
                let value = i32::from(s.buttons.contains(flag));
                ev[n] = InputEvent::new(EventType::KEY.0, code.0, value);
                n += 1;
            }
        }
        self.last = s.buttons;

        // Оси — только изменения.
        let (hx, hy) = hat_xy(s.hat);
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
            if self.last_axes[slot] != value {
                self.last_axes[slot] = value;
                ev[n] = InputEvent::new(EventType::ABSOLUTE.0, axis.0, value);
                n += 1;
            }
        }

        if n == 0 {
            return Ok(());
        }
        self.dev
            .emit(&ev[..n])
            .map_err(|e| PlatformError::Other(e.to_string()))?;
        Ok(())
    }

    fn poll_ff(&mut self) -> Result<Option<RumbleCommand>, PlatformError> {
        // Watchdog проверяем до чтения событий: STOP должен уйти, даже
        // если новых FF-событий нет.
        let mut result = self.ff.poll_watchdog(Instant::now());
        loop {
            let events: Vec<InputEvent> = match self.dev.fetch_events() {
                Ok(it) => it.collect(),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(e) => return Err(PlatformError::Other(e.to_string())),
            };
            if events.is_empty() {
                break;
            }
            for ev in events {
                match ev.event_type() {
                    EventType::UINPUT => {
                        if let EventSummary::UInput(u, code, _) = ev.destructure() {
                            match code {
                                UInputCode::UI_FF_UPLOAD => {
                                    let mut up = self
                                        .dev
                                        .process_ff_upload(u)
                                        .map_err(|e| PlatformError::Other(e.to_string()))?;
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
                                        );
                                    }
                                    up.set_retval(0);
                                }
                                UInputCode::UI_FF_ERASE => {
                                    let er = self
                                        .dev
                                        .process_ff_erase(u)
                                        .map_err(|e| PlatformError::Other(e.to_string()))?;
                                    // Erase играющего эффекта = stop: раньше
                                    // эффект просто удалялся из map, а физический
                                    // пад продолжал вибрировать.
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
                            if let Some(cmd) = self.ff.play(id, Instant::now()) {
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

/// HID-дескриптор виртуального Switch Pro: входные репорты 0x30/0x21/0x81
/// и выходные 0x01/0x10/0x80 объявлены как vendor-данные фиксированной
/// длины; разбором занимается hid-nintendo/SDL по VID/PID 057e:2009.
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

/// Виртуальный Switch Pro Controller через /dev/uhid. Хост (hid-nintendo,
/// Steam, SDL hidapi) шлёт subcommand-репорты 0x01 и rumble 0x10; ответы
/// 0x21 и вибрация возвращаются через poll_ff, вход — репорт 0x30.
pub struct LinuxSwitchPad {
    file: std::fs::File,
    timer: u8,
    last_state: DeviceState,
    last_body: [u8; 47],
    last_sent: Option<Instant>,
    pending_rumble: Option<RumbleCommand>,
    last_rumble: Option<(u16, u16)>,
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
        };
        // Дать ядру создать HID-устройство и прислать START/OPEN.
        for _ in 0..20 {
            pad.drain_events();
            std::thread::sleep(Duration::from_millis(5));
        }
        tracing::info!("виртуальный Switch Pro создан (uhid, 057e:2009)");
        Ok(pad)
    }

    fn write_event(&mut self, ev: &[u8]) -> std::io::Result<()> {
        self.file.write_all(ev)
    }

    fn send_input(&mut self, report: &[u8]) {
        // uhid_input2_req: size u16, data[4096]
        let mut ev = vec![0u8; 4 + 2 + report.len()];
        ev[0..4].copy_from_slice(&UHID_INPUT2.to_le_bytes());
        ev[4..6].copy_from_slice(&(report.len() as u16).to_le_bytes());
        ev[6..].copy_from_slice(report);
        if let Err(e) = self.write_event(&ev) {
            tracing::warn!(error = %e, "uhid: не удалось отправить входной репорт Switch Pro");
        }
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

    fn handle_output_report(&mut self, report: &[u8]) {
        self.note_rumble(report);
        match report.first() {
            Some(&switch::REPORT_USB_COMMAND) => {
                // Ответ на USB-инициализацию хоста: 0x81 + эхо команды.
                let cmd = report.get(1).copied().unwrap_or(0);
                self.send_input(&[switch::REPORT_USB_REPLY, cmd]);
            }
            Some(&switch::REPORT_OUTPUT_SUBCOMMAND) if report.len() >= 11 => {
                let sub = report[10];
                let args = &report[11..];
                let (ack, data) = subcommand_reply_data(sub, args);
                self.timer = self.timer.wrapping_add(1);
                let reply =
                    switch::build_subcommand_reply(&self.last_state, self.timer, ack, sub, &data);
                self.send_input(&reply);
            }
            _ => {}
        }
    }

    fn drain_events(&mut self) {
        // struct uhid_event целиком: type + самый большой union-член.
        let mut buf = vec![0u8; 4 + UHID_DATA_MAX + 16];
        loop {
            let n = match self.file.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(e) => {
                    tracing::warn!(error = %e, "uhid: чтение событий виртуального Switch Pro");
                    break;
                }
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
                        self.handle_output_report(&report);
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
                    let _ = self.write_event(&ev);
                }
                UHID_SET_REPORT if n >= 12 => {
                    // set_report_req: id u32, rnum u8, rtype u8, size u16, data[]
                    let id = buf[4..8].to_vec();
                    let size = usize::from(u16::from_le_bytes(buf[10..12].try_into().unwrap()))
                        .min(UHID_DATA_MAX);
                    if n >= 12 + size {
                        let report = buf[12..12 + size].to_vec();
                        self.handle_output_report(&report);
                    }
                    let mut ev = vec![0u8; 4 + 4 + 2];
                    ev[0..4].copy_from_slice(&UHID_SET_REPORT_REPLY.to_le_bytes());
                    ev[4..8].copy_from_slice(&id);
                    let _ = self.write_event(&ev);
                }
                _ => {} // START/STOP/OPEN/CLOSE — состояние хоста, действий не требует
            }
        }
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

/// Данные ответа виртуального пада на subcommand хоста. Калибровки
/// стиков — те же центр 2048 / ход 1400, что зашиты в pack_stick,
/// иначе хост пересчитает стики по чужой калибровке.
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
        subcommand::GET_VOLTAGE => (0xd0, vec![0x70, 0x17]), // ~6000 мВ
        _ => (0x80, Vec::new()),
    }
}

impl VirtualPad for LinuxSwitchPad {
    fn send(&mut self, state: &DeviceState) -> Result<(), PlatformError> {
        self.last_state = *state;
        self.drain_events();
        self.timer = self.timer.wrapping_add(1);
        let report = switch::build_standard_report(state, self.timer);
        let body: [u8; 47] = report[2..49].try_into().unwrap();
        // Switch Pro шлёт ~60-120 Гц; демон может звать send на 1000 Гц.
        // Неизменное состояние повторяем не чаще раза в 16 мс (heartbeat
        // для хоста), изменения — сразу.
        let heartbeat = self
            .last_sent
            .map(|t| t.elapsed() >= Duration::from_millis(16))
            .unwrap_or(true);
        if body == self.last_body && !heartbeat {
            return Ok(());
        }
        self.last_body = body;
        self.last_sent = Some(Instant::now());
        self.send_input(&report);
        Ok(())
    }

    fn poll_ff(&mut self) -> Result<Option<RumbleCommand>, PlatformError> {
        self.drain_events();
        Ok(self.pending_rumble.take())
    }
}

impl Drop for LinuxSwitchPad {
    fn drop(&mut self) {
        let _ = self.file.write_all(&UHID_DESTROY.to_le_bytes());
    }
}

/// Прямой hidraw-бэкенд с exclusive grab — скрывает физическое устройство от SDL/Steam,
/// пока демон работает. При Drop захват снимается (пад снова виден системе).
pub struct HidRaw {
    file: std::fs::File,
    grabbed: bool,
}

const HIDIOCGRAB: libc::c_ulong = 0x4004_4801;

impl HidRaw {
    pub fn open(path: &str) -> std::io::Result<Self> {
        use std::os::fd::AsRawFd;
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)?;
        // Grab — best-effort: в новых ядрах (7.x) HIDIOCGRAB удалён, скрытие
        // физического устройства от SDL/Steam тогда через environment.d.
        // Аргумент ioctl — ЗНАЧЕНИЕ int (не указатель): ядро трактует arg
        // как 0/1, адрес переменной всегда != 0 и ungrab не работал бы.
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
        Ok(Self { file, grabbed })
    }

    /// Включить/выключить exclusive grab: в родном режиме вывода
    /// физический геймпад должен остаться виден играм. На ядрах 7.x
    /// HIDIOCGRAB недоступен, тогда grabbed остаётся false и вызов — no-op.
    pub fn set_grabbed(&mut self, grab: bool) {
        use std::os::fd::AsRawFd;
        if grab == self.grabbed {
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
        } else if grab {
            tracing::warn!("HIDIOCGRAB недоступен — физический геймпад останется виден играм");
        }
    }

    /// Чтение с таймаутом через poll. 0 = нет данных за таймаут.
    pub fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: u16) -> std::io::Result<usize> {
        use nix::poll::{poll, PollFd, PollFlags};
        use std::os::fd::AsFd;
        let mut fds = [PollFd::new(self.file.as_fd(), PollFlags::POLLIN)];
        let n = poll(&mut fds, timeout_ms).map_err(|e| std::io::Error::other(e.to_string()))?;
        if n == 0 {
            return Ok(0);
        }
        // Отключение устройства: раньше POLLHUP никак не отличался от
        // «нет данных», и цикл мог крутиться на мёртвом fd вечно.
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
        self.file.write(data)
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

/// Разбирает HID_ID вида `0003:000004B4:00002412` в (vid, pid).
pub fn parse_hid_id(s: &str) -> Option<(u16, u16)> {
    let mut it = s.split(':');
    let _bus = it.next()?;
    let vid = u16::from_str_radix(it.next()?, 16).ok()?;
    let pid = u16::from_str_radix(it.next()?, 16).ok()?;
    Some((vid, pid))
}

/// Достаёт (vid, pid) из сегмента syspath вида `0003:04B4:2412.001C`
/// (fallback, если у udev-события hidraw нет свойства HID_ID).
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

fn classify_hotplug(connected: bool, vid: u16, pid: u16) -> Option<HotplugEvent> {
    if !flydigi_proto::discovery::is_flydigi(vid, pid) {
        return None;
    }
    Some(if connected {
        HotplugEvent::Connected { vid, pid }
    } else {
        HotplugEvent::Disconnected { vid, pid }
    })
}

/// Hotplug-монитор на udev: события hidraw (add/bind/remove/unbind).
/// Дополняет polling discovery в демоне: переподключение видно сразу,
/// а не на следующем секундном опросе.
pub struct UdevHotplug {
    socket: udev::MonitorSocket,
}

impl UdevHotplug {
    pub fn new() -> std::io::Result<Self> {
        let socket = udev::MonitorBuilder::new()?
            .match_subsystem("hidraw")?
            .listen()?;
        tracing::info!("udev-hotplug: монитор hidraw запущен");
        Ok(Self { socket })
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
                if let Some(e) = classify_hotplug(connected, vid, pid) {
                    return Some(e);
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
        // Наша виртуальная мышь и мышиный интерфейс пада — не источники.
        assert!(is_excluded_mouse_name("FlyStation Virtual Mouse"));
        assert!(is_excluded_mouse_name("Flydigi Flydigi VADER4"));
        assert!(is_excluded_mouse_name("Flydigi Vader 4 Pro"));
        // Реальная мышь проходит (регистр не важен).
        assert!(!is_excluded_mouse_name("MCHOSE A7 V2 Ultra"));
        assert!(!is_excluded_mouse_name("Logitech USB Optical Mouse"));
    }

    #[test]
    fn physical_mouse_score_skips_touchpads_and_prefers_real_mice() {
        // Тачпад — не кандидат, даже с BTN_LEFT и REL-осями.
        assert_eq!(physical_mouse_score("ELAN Touchpad", true), None);
        assert_eq!(physical_mouse_score("Synaptics TrackPad", true), None);
        // Наша виртуальная мышь и интерфейс пада — тоже мимо.
        assert_eq!(
            physical_mouse_score("FlyStation Virtual Mouse", false),
            None
        );
        // Настоящая мышь без абсолютных осей выигрывает у приёмника с ABS.
        let mouse = physical_mouse_score("Logitech USB Optical Mouse", false).unwrap();
        let receiver = physical_mouse_score("USB Receiver", true).unwrap();
        assert!(mouse > receiver);
    }

    #[test]
    fn hotplug_classify_filters_foreign_devices() {
        assert!(matches!(
            classify_hotplug(true, 0x04b4, 0x2412),
            Some(HotplugEvent::Connected {
                vid: 0x04b4,
                pid: 0x2412
            })
        ));
        assert!(matches!(
            classify_hotplug(false, 0x04b4, 0x2412),
            Some(HotplugEvent::Disconnected {
                vid: 0x04b4,
                pid: 0x2412
            })
        ));
        // Sony DS4 и прочие чужие устройства монитор игнорирует.
        assert_eq!(classify_hotplug(true, 0x054c, 0x05c4), None);
    }

    #[test]
    fn uinput_evdev_loopback_button_and_axis() {
        use std::thread;

        // Запоминаем существующие устройства: при запущенном демоне в системе
        // уже есть FlyStation Virtual Pad с тем же именем, и тест должен
        // читать именно своё устройство, а не первое с этим именем.
        let before: std::collections::HashSet<std::path::PathBuf> =
            evdev::enumerate().map(|(p, _)| p).collect();
        let mut pad = LinuxPad::new().expect("create uinput pad (test needs /dev/uinput)");
        let mut dev = None;
        // udev/sysfs exposure may lag the successful uinput create by a few ms.
        for _ in 0..50 {
            if let Some((_, d)) = evdev::enumerate()
                .find(|(p, d)| d.name() == Some("FlyStation Virtual Pad") && !before.contains(p))
            {
                dev = Some(d);
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let mut dev = dev.expect("enumerate the newly created virtual pad");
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
    fn latency_metrics_report_percentiles_and_reset() {
        let mut m = LatencyMetrics::new();
        for us in [10, 40, 20, 30, 50] {
            m.observe(Duration::from_micros(us));
        }
        assert_eq!(m.snapshot_and_reset(), (5, 30, 50, 50));
        assert_eq!(m.snapshot_and_reset(), (0, 0, 0, 0));
    }

    #[test]
    fn ff_play_returns_command_without_mirroring_triggers() {
        let mut t = FfTracker::default();
        t.upload(1, 0x8000, 0x4000, 2000);
        let cmd = t.play(1, Instant::now()).unwrap();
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
        t.upload(1, 0xFFFF, 0xFFFF, 100);
        assert!(t.play(1, now).is_some());
        assert_eq!(t.poll_watchdog(now + Duration::from_millis(50)), None);
        assert_eq!(
            t.poll_watchdog(now + Duration::from_millis(150)),
            Some(RumbleCommand::STOP)
        );
        // Повторный опрос после срабатывания watchdog — тишина.
        assert_eq!(t.poll_watchdog(now + Duration::from_millis(500)), None);
    }

    #[test]
    fn ff_watchdog_uses_default_for_infinite_effect() {
        let mut t = FfTracker::default();
        let now = Instant::now();
        t.upload(1, 0xFFFF, 0, 0);
        assert!(t.play(1, now).is_some());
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
        t.upload(1, 0xFFFF, 0xFFFF, 2000);
        assert!(t.play(1, Instant::now()).is_some());
        assert_eq!(t.erase(1), Some(RumbleCommand::STOP));
        // Erase неиграющего/неизвестного эффекта — не событие.
        assert_eq!(t.erase(1), None);
        assert_eq!(t.erase(99), None);
    }

    #[test]
    fn ff_stop_one_of_two_keeps_other_playing() {
        let mut t = FfTracker::default();
        let now = Instant::now();
        t.upload(1, 0x1111, 0x2222, 2000);
        t.upload(2, 0x3333, 0x4444, 2000);
        assert!(t.play(1, now).is_some());
        let both = t.play(2, now).unwrap();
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
        t.upload(1, 0x1111, 0x1111, 100);
        t.upload(2, 0x8000, 0x8000, 5000);
        t.play(1, now);
        t.play(2, now);
        // Истёк короткий эффект — длинный продолжает играть.
        let cmd = t
            .poll_watchdog(now + Duration::from_millis(150))
            .expect("короткий эффект истёк");
        assert_eq!((cmd.left, cmd.right), (0x8000, 0x8000));
        assert_eq!(t.poll_watchdog(now + Duration::from_millis(200)), None);
        // Истёк и длинный — STOP.
        assert_eq!(
            t.poll_watchdog(now + Duration::from_millis(6000)),
            Some(RumbleCommand::STOP)
        );
    }

    #[test]
    fn keyboard_codes_cover_canonical_vdev_list() {
        // Канонический список vdev и parse_key_code не должны расходиться:
        // валидация профилей опирается на vdev, вывод — на parse_key_code.
        for name in vdev::KEY_NAMES {
            assert!(
                parse_key_code(name).is_some(),
                "vdev-клавиша не поддержана parse_key_code: {name}"
            );
        }
        for name in vdev::MOUSE_BUTTON_NAMES {
            // Колесо — ось REL_WHEEL, а не KeyCode: parse_mouse_button
            // для него None, маршрутизация — через wheel_delta.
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
