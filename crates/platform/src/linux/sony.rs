//! Sony controllers (DS4/DualSense/Edge) via hid-playstation evdev nodes.

use crate::RumbleCommand;
use flydigi_proto::xinput;
use flydigi_proto::DeviceState;

use super::EvdevGamepad;
use evdev::{AbsoluteAxisCode, InputEvent, KeyCode};
use flydigi_proto::sony::{SonyKind, SonyRanges, SonyState};
use std::os::fd::AsRawFd;

use super::{grab_evdev_node, set_evdev_grabbed_node, FfRumbleSender};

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
        // SAFETY: `self.dev` is a live `File` owned by `self` for the
        // duration of the poll; the borrowed fd is not closed here.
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
