//! Platform abstraction layer (PAL).
//!
//! Everything OS-specific lives behind these traits; implementations are selected via `cfg(target_os)`.
//! The core (`flydigi-proto`, `input-engine`, `vdev`) is OS-independent.

use thiserror::Error;

pub mod win_keymap;
pub mod xusb;

#[derive(Debug, Error)]
pub enum PlatformError {
    /// Native io error with ErrorKind preserved (WouldBlock/ENODEV/EACCES
    /// are distinguishable by the caller; audit 2026-12-10: everything used
    /// to be flattened into Other(String), losing the kind).
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("platform error: {0}")]
    Other(String),
}

/// "Operation not implemented by the backend" — Io with ErrorKind::Unsupported,
/// not Other(String): the caller must be able to tell a missing implementation
/// apart from a real error (audit 2026-12-10, stage 6).
fn unsupported_here(message: &str) -> PlatformError {
    PlatformError::Io(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        message.to_string(),
    ))
}

/// Rumble command with SEPARATE channels: the main motors and the triggers
/// do not have to mirror each other. evdev FF_RUMBLE carries only
/// strong/weak for the main motors, so the trigger channels stay zero in
/// `from_ff` rather than copying the main ones (as it used to be:
/// the daemon sent `rumble_packet(l, r, l, r)`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RumbleCommand {
    pub left: u16,
    pub right: u16,
    pub left_trigger: u16,
    pub right_trigger: u16,
}

impl RumbleCommand {
    pub const STOP: Self = Self {
        left: 0,
        right: 0,
        left_trigger: 0,
        right_trigger: 0,
    };

    pub fn from_ff(strong: u16, weak: u16) -> Self {
        Self {
            left: strong,
            right: weak,
            left_trigger: 0,
            right_trigger: 0,
        }
    }

    pub fn is_stop(&self) -> bool {
        *self == Self::STOP
    }

    /// Component-wise maximum of two commands (mixing sources).
    pub fn max(self, other: Self) -> Self {
        Self {
            left: self.left.max(other.left),
            right: self.right.max(other.right),
            left_trigger: self.left_trigger.max(other.left_trigger),
            right_trigger: self.right_trigger.max(other.right_trigger),
        }
    }

    /// Scaling by the overall rumble level (0..=100 %).
    pub fn scaled(self, percent: u8) -> Self {
        let p = u32::from(percent.min(100));
        let s = |v: u16| ((u32::from(v) * p + 50) / 100) as u16;
        Self {
            left: s(self.left),
            right: s(self.right),
            left_trigger: s(self.left_trigger),
            right_trigger: s(self.right_trigger),
        }
    }
}

/// Single rumble arbiter: FF from the game, IPC rumble (CLI/UI) and combo
/// rumble write to the device's single physical channel. The result is the
/// component-wise maximum of active sources; stopping one source does not
/// silence the others (audit 2026-12-04, P1). Pure logic without I/O, time is passed in explicitly.
#[derive(Debug)]
pub struct RumbleMixer {
    ff: RumbleCommand,
    ipc: RumbleCommand,
    ipc_until: Option<std::time::Instant>,
    combo: RumbleCommand,
    combo_until: Option<std::time::Instant>,
    /// Overall rumble level of the profile, 0..=100 %.
    level_percent: u8,
    last_sent: RumbleCommand,
    /// Audit 2026-12-10 (P1): the physical device keeps rumbling until it
    /// receives a zero packet. If the previous daemon died mid-FF, the new
    /// mixer must send STOP once at session start — otherwise the residual
    /// rumble lasts until the next FF from the game.
    stop_pending: bool,
}

impl Default for RumbleMixer {
    fn default() -> Self {
        Self {
            ff: RumbleCommand::STOP,
            ipc: RumbleCommand::STOP,
            ipc_until: None,
            combo: RumbleCommand::STOP,
            combo_until: None,
            level_percent: 100,
            last_sent: RumbleCommand::STOP,
            // The first poll while idle sends a single STOP packet (see poll):
            // the device may have been left rumbling after the previous
            // daemon died in the middle of an FF effect.
            stop_pending: true,
        }
    }
}

impl RumbleMixer {
    /// New command from the FF tracker (play/stop/watchdog/erase).
    pub fn set_ff(&mut self, cmd: RumbleCommand) {
        self.ff = cmd;
    }

    /// IPC rumble with an auto-stop deadline.
    pub fn set_ipc(&mut self, cmd: RumbleCommand, until: std::time::Instant) {
        self.ipc = cmd;
        self.ipc_until = Some(until);
    }

    /// Rumble for a combo step with an auto-stop deadline.
    pub fn set_combo(&mut self, cmd: RumbleCommand, until: std::time::Instant) {
        self.combo = cmd;
        self.combo_until = Some(until);
    }

    /// Overall rumble level from the applied profile (0..=100 %).
    pub fn set_level(&mut self, percent: u8) {
        self.level_percent = percent.min(100);
    }

    /// Expired sources are silenced; if the result changed, return the
    /// command to write to the device, otherwise None (no extra packets).
    pub fn poll(&mut self, now: std::time::Instant) -> Option<RumbleCommand> {
        if self.ipc_until.map(|u| now >= u).unwrap_or(false) {
            self.ipc = RumbleCommand::STOP;
            self.ipc_until = None;
        }
        if self.combo_until.map(|u| now >= u).unwrap_or(false) {
            self.combo = RumbleCommand::STOP;
            self.combo_until = None;
        }
        // The profile's overall level scales game FF and combo.
        // The IPC test from the UI is not scaled here: the UI applies the
        // draft level itself so the test reflects the slider before "Apply".
        let mix = self
            .ff
            .scaled(self.level_percent)
            .max(self.ipc)
            .max(self.combo.scaled(self.level_percent));
        // Audit 2026-12-10 (P1): one unconditional STOP packet at startup,
        // only if the mix is silent; active rumble is sent as-is, and any
        // residual rumble from the previous daemon is overridden anyway.
        let initial_stop = self.stop_pending && mix == RumbleCommand::STOP;
        self.stop_pending = false;
        if initial_stop {
            return Some(RumbleCommand::STOP);
        }
        if mix != self.last_sent {
            self.last_sent = mix;
            Some(mix)
        } else {
            None
        }
    }
}

/// Hot-path latency metrics (read → send) without allocations:
/// a fixed sample buffer, sorting only at snapshot time (once per second),
/// after which the buffer is reset. OS-independent: used by the Linux and
/// Windows sessions alike (moved out of `linux` for the Windows port, W1).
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

    pub fn observe(&mut self, d: std::time::Duration) {
        self.frames += 1;
        if self.count < self.samples.len() {
            self.samples[self.count] = d.as_micros() as u64;
            self.count += 1;
        }
    }

    /// Returns (frames in the interval, p50 µs, p95 µs, max µs)
    /// and resets the counters.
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

/// Virtual output gamepad.
pub trait VirtualPad: Send {
    fn send(&mut self, state: &flydigi_proto::DeviceState) -> Result<(), PlatformError>;

    /// Non-blocking poll of FF events. Returns the latest rumble command,
    /// `RumbleCommand::STOP` = stop, None = no events. No FF by default.
    fn poll_ff(&mut self) -> Result<Option<RumbleCommand>, PlatformError> {
        Ok(None)
    }

    /// XInput user index (slot) of this virtual pad, if the backend exposes
    /// one (Windows/ViGEm). The XInput input session must never read its own
    /// output pad — it uses this to detect a stolen slot. None by default.
    fn xinput_user_index(&self) -> Option<u32> {
        None
    }
}

/// Virtual output keyboard (Phase 3: Key/Turbo/Toggle actions from the engine).
/// Codes are evdev-style strings ("KEY_LEFTSHIFT", "KEY_A", ...); an unknown code is an error.
pub trait VirtualKeyboard: Send {
    fn send_key(&mut self, code: &str, pressed: bool) -> Result<(), PlatformError>;
}

/// Virtual output mouse (Phase 3: buttons; movement is Phase 4, gyro/stick->mouse).
/// Button codes are evdev-style strings ("BTN_LEFT", "BTN_RIGHT", "BTN_MIDDLE", ...).
pub trait VirtualMouse: Send {
    fn send_button(&mut self, button: &str, pressed: bool) -> Result<(), PlatformError>;
    // Audit 2026-12-10: a silent Ok by default lost mouse movement on a
    // backend that forgot to override the method. Now it is an explicit error.
    fn move_by(&mut self, _dx: i32, _dy: i32) -> Result<(), PlatformError> {
        Err(unsupported_here(
            "виртуальная мышь бэкенда не поддерживает move_by",
        ))
    }
    fn wheel(&mut self, _delta: i32) -> Result<(), PlatformError> {
        Err(unsupported_here(
            "виртуальная мышь бэкенда не поддерживает wheel",
        ))
    }
}

/// Physical input mouse for mouse→stick (Phase 4).
/// poll_delta non-blockingly returns the accumulated REL_X/REL_Y deltas
/// since the last call; (0, 0) if there was no movement.
pub trait PhysicalMouse: Send {
    fn poll_delta(&mut self) -> Result<(i32, i32), PlatformError>;
}

/// Factory for virtual output devices.
pub trait OutputBackend: Send + Sync {
    fn create_pad(&self, model: vdev::PadModel) -> Result<Box<dyn VirtualPad>, PlatformError>;
    fn create_keyboard(&self) -> Result<Box<dyn VirtualKeyboard>, PlatformError> {
        Err(unsupported_here(
            "виртуальная клавиатура не поддерживается этим бэкендом",
        ))
    }
    fn create_mouse(&self) -> Result<Box<dyn VirtualMouse>, PlatformError> {
        Err(unsupported_here(
            "виртуальная мышь не поддерживается этим бэкендом",
        ))
    }
    fn create_physical_mouse(&self) -> Result<Box<dyn PhysicalMouse>, PlatformError> {
        Err(unsupported_here(
            "физическая мышь не поддерживается этим бэкендом",
        ))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HotplugEvent {
    Connected {
        vid: u16,
        pid: u16,
        /// Syspath of the hidraw interface (distinguishes interfaces of the same device).
        path: String,
    },
    Disconnected {
        vid: u16,
        pid: u16,
        path: String,
    },
}

/// Monitoring of device connect/disconnect.
pub trait HotplugMonitor: Send {
    fn next_event(&mut self) -> Option<HotplugEvent>;
}

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "windows")]
pub mod windows;

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn cmd(left: u16, right: u16) -> RumbleCommand {
        RumbleCommand {
            left,
            right,
            left_trigger: 0,
            right_trigger: 0,
        }
    }

    #[test]
    fn mixer_idle_sends_nothing_after_initial_stop() {
        // Audit 2026-12-10 (P1): the first poll while idle must send one
        // STOP (silences residual rumble left after the previous daemon
        // died); after that, silence produces no packets.
        let mut m = RumbleMixer::default();
        let now = Instant::now();
        assert_eq!(m.poll(now), Some(RumbleCommand::STOP));
        assert_eq!(m.poll(now), None);
    }

    #[test]
    fn mixer_first_poll_with_active_ff_sends_ff_not_stop() {
        let mut m = RumbleMixer::default();
        let now = Instant::now();
        m.set_ff(cmd(0x4000, 0x2000));
        assert_eq!(m.poll(now), Some(cmd(0x4000, 0x2000)));
        assert_eq!(m.poll(now), None);
    }

    #[test]
    fn mixer_level_scales_ff_and_combo_but_not_ipc() {
        let mut m = RumbleMixer::default();
        let now = Instant::now();
        m.set_level(50);
        m.set_ff(cmd(0x8000, 0x4000));
        assert_eq!(m.poll(now), Some(cmd(0x4000, 0x2000)));
        // The IPC test from the UI is already scaled by the draft level.
        m.set_ipc(cmd(0x8000, 0x8000), now + Duration::from_secs(2));
        assert_eq!(m.poll(now), Some(cmd(0x8000, 0x8000)));
        assert_eq!(cmd(0xFFFF, 0x0000).scaled(0), RumbleCommand::STOP);
        assert_eq!(cmd(0x8000, 0x8000).scaled(100), cmd(0x8000, 0x8000));
    }

    #[test]
    fn mixer_ff_stop_does_not_kill_ipc_rumble() {
        let mut m = RumbleMixer::default();
        let now = Instant::now();
        m.set_ipc(cmd(0x8000, 0x8000), now + Duration::from_secs(2));
        assert_eq!(m.poll(now), Some(cmd(0x8000, 0x8000)));
        // The FF watchdog sent STOP while IPC rumble is still active.
        m.set_ff(RumbleCommand::STOP);
        assert_eq!(m.poll(now), None);
        // The FF stop must not have reached the device: the result did not change.
        m.set_ff(cmd(0x1000, 0));
        assert_eq!(m.poll(now), None);
        // IPC expired — only FF remains.
        assert_eq!(m.poll(now + Duration::from_secs(3)), Some(cmd(0x1000, 0)));
    }

    #[test]
    fn mixer_takes_max_and_expires_sources_independently() {
        let mut m = RumbleMixer::default();
        let now = Instant::now();
        m.set_ff(cmd(0x4000, 0x1000));
        m.set_combo(cmd(0x1000, 0x9000), now + Duration::from_millis(100));
        assert_eq!(m.poll(now), Some(cmd(0x4000, 0x9000)));
        // Combo expired — FF remains.
        assert_eq!(
            m.poll(now + Duration::from_millis(150)),
            Some(cmd(0x4000, 0x1000))
        );
        // FF stopped — full stop.
        m.set_ff(RumbleCommand::STOP);
        assert_eq!(
            m.poll(now + Duration::from_millis(200)),
            Some(RumbleCommand::STOP)
        );
        assert_eq!(m.poll(now + Duration::from_millis(300)), None);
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
    fn mixer_ipc_expiry_stops_only_ipc() {
        let mut m = RumbleMixer::default();
        let now = Instant::now();
        m.set_ff(cmd(0x2000, 0x2000));
        m.set_ipc(cmd(0xF000, 0), now + Duration::from_millis(50));
        assert_eq!(m.poll(now), Some(cmd(0xF000, 0x2000)));
        assert_eq!(
            m.poll(now + Duration::from_millis(60)),
            Some(cmd(0x2000, 0x2000))
        );
    }
}
