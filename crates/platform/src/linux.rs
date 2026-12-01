//! Linux-бэкенд PAL: виртуальный геймпад через uinput (evdev crate).
//!
//! Раскладка Xbox-типа + доп. кнопки M1–M4/C/Z (BTN_TRIGGER_HAPPY1..6).
//! FF_RUMBLE: upload/erase/play опрашиваются неблокирующе в общем цикле.
//! uhid (DS4/Switch) — следующая итерация Фазы 2.

use crate::{OutputBackend, PlatformError, VirtualPad};
use evdev::uinput::VirtualDevice;
use evdev::{
    AbsInfo, AbsoluteAxisCode, AttributeSet, BusType, EventSummary, EventType, FFEffectCode,
    FFEffectKind, InputEvent, InputId, KeyCode, UInputCode, UinputAbsSetup,
};
use flydigi_proto::{Buttons, DeviceState, Hat};
use std::collections::HashMap;
use std::os::fd::AsRawFd;

pub struct LinuxOutput;

impl OutputBackend for LinuxOutput {
    fn create_pad(&self, _model: vdev::PadModel) -> Result<Box<dyn VirtualPad>, PlatformError> {
        let pad = LinuxPad::new().map_err(|e| PlatformError::Other(e.to_string()))?;
        Ok(Box::new(pad))
    }
}

/// Соответствие флагов DeviceState кнопкам evdev (раскладка SDL/Xbox).
const BUTTON_MAP: [(Buttons, KeyCode); 19] = [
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

pub struct LinuxPad {
    dev: VirtualDevice,
    last: Buttons,
    ff_effects: HashMap<i16, (u16, u16)>,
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
            ff_effects: HashMap::new(),
        })
    }
}

impl VirtualPad for LinuxPad {
    fn send(&mut self, s: &DeviceState) -> Result<(), PlatformError> {
        let mut ev = Vec::with_capacity(27);

        // Кнопки — только изменения.
        let changed = s.buttons ^ self.last;
        for (flag, code) in BUTTON_MAP {
            if changed.contains(flag) {
                let value = i32::from(s.buttons.contains(flag));
                ev.push(InputEvent::new(EventType::KEY.0, code.0, value));
            }
        }
        self.last = s.buttons;

        // Оси.
        let axes = [
            (AbsoluteAxisCode::ABS_X, s.lx as i32),
            (AbsoluteAxisCode::ABS_Y, s.ly as i32),
            (AbsoluteAxisCode::ABS_RX, s.rx as i32),
            (AbsoluteAxisCode::ABS_RY, s.ry as i32),
            (AbsoluteAxisCode::ABS_Z, s.lt as i32),
            (AbsoluteAxisCode::ABS_RZ, s.rt as i32),
        ];
        for (axis, value) in axes {
            ev.push(InputEvent::new(EventType::ABSOLUTE.0, axis.0, value));
        }
        let (hx, hy) = hat_xy(s.hat);
        ev.push(InputEvent::new(
            EventType::ABSOLUTE.0,
            AbsoluteAxisCode::ABS_HAT0X.0,
            hx,
        ));
        ev.push(InputEvent::new(
            EventType::ABSOLUTE.0,
            AbsoluteAxisCode::ABS_HAT0Y.0,
            hy,
        ));

        self.dev
            .emit(&ev)
            .map_err(|e| PlatformError::Other(e.to_string()))?;
        Ok(())
    }

    fn poll_ff(&mut self) -> Result<Option<(u16, u16)>, PlatformError> {
        let mut result = None;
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
                                    if let FFEffectKind::Rumble {
                                        strong_magnitude,
                                        weak_magnitude,
                                    } = up.effect().kind
                                    {
                                        self.ff_effects.insert(
                                            up.effect_id(),
                                            (strong_magnitude, weak_magnitude),
                                        );
                                    }
                                    up.set_retval(0);
                                }
                                UInputCode::UI_FF_ERASE => {
                                    let er = self
                                        .dev
                                        .process_ff_erase(u)
                                        .map_err(|e| PlatformError::Other(e.to_string()))?;
                                    self.ff_effects.remove(&(er.effect_id() as i16));
                                }
                                _ => {}
                            }
                        }
                    }
                    EventType::FORCEFEEDBACK => {
                        let id = ev.code() as i16;
                        if ev.value() > 0 {
                            if let Some(&(s, w)) = self.ff_effects.get(&id) {
                                result = Some((s, w));
                            }
                        } else {
                            result = Some((0, 0));
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(result)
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
        let arg: libc::c_int = 1;
        let rc = unsafe { libc::ioctl(file.as_raw_fd(), HIDIOCGRAB, &arg) };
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

    /// Чтение с таймаутом через poll. 0 = нет данных за таймаут.
    pub fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: u16) -> std::io::Result<usize> {
        use nix::poll::{poll, PollFd, PollFlags};
        use std::os::fd::AsFd;
        let mut fds = [PollFd::new(self.file.as_fd(), PollFlags::POLLIN)];
        let n = poll(&mut fds, timeout_ms).map_err(|e| std::io::Error::other(e.to_string()))?;
        if n == 0 {
            return Ok(0);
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
            let arg: libc::c_int = 0;
            unsafe {
                libc::ioctl(self.file.as_raw_fd(), HIDIOCGRAB, &arg);
            }
            tracing::info!("hidraw освобождён (ungrab)");
        }
    }
}
