//! Physical mouse: evdev device discovery and relative-delta polling.

use crate::{PhysicalMouse, PlatformError};
use evdev::{AbsoluteAxisCode, EventType, InputEvent, KeyCode, RelativeAxisCode};

/// Names that cannot be a mouse→stick source: our virtual mouse and any
/// interfaces of the pad itself (the Vader 4 Pro has its own mouse
/// interface `Flydigi Flydigi VADER4`, which otherwise got picked first
/// instead of a real mouse).
pub(crate) fn is_excluded_mouse_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("flystation") || lower.contains("flydigi")
}

/// A touchpad/trackpad must not be a mouse→stick source: it has
/// REL_X/REL_Y and BTN_LEFT, and it used to win the enumeration first.
pub(crate) fn is_touchpad_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("touchpad") || lower.contains("trackpad")
}

/// Scoring of physical mouse candidates for mouse→stick (P1): None means
/// not a candidate (our virtual mouse, a pad interface, a touchpad),
/// otherwise a score: a real mouse (no absolute axes, "mouse" in the name)
/// beats unnamed receivers and other REL devices.
pub(crate) fn physical_mouse_score(name: &str, has_abs_axes: bool) -> Option<i32> {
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
