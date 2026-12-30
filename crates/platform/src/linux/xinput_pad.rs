//! XInput gamepad via evdev/xpad, plus the shared FF rumble sender
//! and evdev grab helpers used by the evdev pads.

use crate::RumbleCommand;
use flydigi_proto::DeviceState;

use super::EvdevGamepad;
use evdev::{
    AbsoluteAxisCode, FFEffect, FFEffectData, FFEffectKind, FFReplay, FFTrigger, InputEvent,
    KeyCode,
};
use flydigi_proto::xinput::{self, XInputState};
use std::os::fd::AsRawFd;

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
pub(crate) struct FfRumbleSender {
    effect: Option<FFEffect>,
    last: RumbleCommand,
}

impl FfRumbleSender {
    pub(crate) fn send(
        &mut self,
        dev: &mut evdev::Device,
        cmd: RumbleCommand,
    ) -> std::io::Result<()> {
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

    pub(crate) fn stop(&mut self) {
        if let Some(effect) = self.effect.as_mut() {
            let _ = effect.stop();
        }
        // FFEffect erases the effect itself on drop (EVIOCRMFF).
        self.effect = None;
    }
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

pub(crate) fn grab_evdev_node(
    dev: &mut evdev::Device,
    path: &std::path::Path,
    label: &str,
) -> (bool, bool) {
    match dev.grab() {
        Ok(()) => (true, false),
        Err(e) => {
            tracing::warn!(error = %e, path = %path.display(), "{label}: evdev grab не удался; узел останется виден играм");
            (false, true)
        }
    }
}

pub(crate) fn set_evdev_grabbed_node(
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
