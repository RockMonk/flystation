//! udev-based hotplug monitor for hidraw devices.

use crate::{HotplugEvent, HotplugMonitor};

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

pub(crate) fn classify_hotplug(
    connected: bool,
    vid: u16,
    pid: u16,
    path: String,
) -> Option<HotplugEvent> {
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
pub(crate) fn dedup_hotplug(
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
