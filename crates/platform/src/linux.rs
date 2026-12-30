//! Linux PAL backend: virtual gamepad via uinput (evdev crate).
//!
//! Xbox-style layout + extra buttons M1–M4/C/Z (BTN_TRIGGER_HAPPY1..6).
//! FF_RUMBLE: upload/erase/play are polled non-blockingly in the main loop.
//! uhid (DS4/Switch) is the next iteration of Phase 2.

use crate::RumbleCommand;
#[cfg(test)]
use crate::{HotplugEvent, VirtualPad};
#[cfg(test)]
use evdev::{AbsoluteAxisCode, EventType, KeyCode};
#[cfg(test)]
use flydigi_proto::Buttons;
use flydigi_proto::DeviceState;
#[cfg(test)]
use flydigi_proto::Hat;
#[cfg(test)]
use std::time::{Duration, Instant};

mod hid_raw;
mod hotplug;
mod linux_pad;
mod output;
mod physical_mouse;
mod sony;
mod switch_pad;
mod xinput_pad;

pub use hid_raw::HidRaw;
pub use hotplug::UdevHotplug;
pub use crate::LatencyMetrics;
#[cfg(test)]
pub(crate) use hotplug::{classify_hotplug, dedup_hotplug, parse_hid_id, parse_syspath_ids};
#[cfg(test)]
pub(crate) use linux_pad::{
    collect_pad_events, BUTTON_MAP, FF_WATCHDOG_DEFAULT_MS, MAX_PAD_EVENTS,
};
pub use linux_pad::{FfTracker, LinuxPad};
pub use physical_mouse::LinuxPhysicalMouse;
#[cfg(test)]
pub(crate) use physical_mouse::{is_excluded_mouse_name, physical_mouse_score};
pub use sony::{find_sony_paths, list_sony_paths, SonyPad};
pub use switch_pad::{grab_switch_evdev, LinuxSwitchPad, SwitchEvdevGrab};
pub use xinput_pad::{find_xinput_path, list_xinput_paths, XInputPad};
pub(crate) use xinput_pad::{grab_evdev_node, set_evdev_grabbed_node, FfRumbleSender};

pub use output::{
    keyboard_codes, parse_key_code, parse_mouse_button, wheel_delta, LinuxKeyboard, LinuxMouse,
    LinuxOutput,
};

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

/// Grab an evdev node with an unsupported latch (see XInputPad):
/// returns (grabbed, grab_unsupported).
mod tests {
    #[allow(unused_imports)]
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
