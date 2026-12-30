//! Virtual gamepad via uinput: FfTracker (pure FF state) and LinuxPad.

use crate::{PlatformError, RumbleCommand, VirtualPad};
use evdev::uinput::VirtualDevice;
use evdev::{
    AbsInfo, AbsoluteAxisCode, AttributeSet, BusType, EventSummary, EventType, FFEffectCode,
    FFEffectKind, InputEvent, InputId, KeyCode, UInputCode, UinputAbsSetup,
};
use flydigi_proto::{Buttons, DeviceState};
use std::collections::HashMap;
use std::os::fd::AsRawFd;
use std::time::{Duration, Instant};

/// Mapping of DeviceState flags to evdev buttons (SDL/Xbox layout).
pub(crate) const BUTTON_MAP: [(Buttons, KeyCode); 20] = [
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
pub(crate) const MAX_PAD_EVENTS: usize = BUTTON_MAP.len() + 8;

/// Pure frame-diff assembly: events only for changed buttons/axes.
/// Extracted separately so batch bounds and contents can be tested without uinput.
pub(crate) fn collect_pad_events(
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
