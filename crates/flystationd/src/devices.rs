//! Multi-gamepad enumeration and selection (Phase 2, user request 2026-12-20).
//!
//! Lists every connected pad the daemon can configure — one row per physical
//! pad, keyed by the path/handle the session opens. One pad is active at a time;
//! the UI switcher (ListDevices/SelectDevice) chooses it. With no explicit
//! selection the historical priority applies: V1 > Switch > XInput > Sony.

use flystation_ipc::DeviceSummary;

/// A connected pad the daemon can open. `id` is the session-openable handle:
/// hidraw/evdev path on Linux; hidraw path or `xinput:N` on Windows.
#[derive(Debug, Clone)]
pub struct ConnectedPad {
    pub id: String,
    pub kind: String,
    pub label: String,
    pub vid: u16,
    pub pid: u16,
    /// Sony Motion Sensors node (Linux), paired by kind. On Windows gyro/accel
    /// arrive in the same HID input report, so the field is unread there.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub motion_path: Option<String>,
}

impl ConnectedPad {
    pub fn summary(&self, active: bool) -> DeviceSummary {
        DeviceSummary {
            id: self.id.clone(),
            kind: self.kind.clone(),
            label: self.label.clone(),
            vid: self.vid,
            pid: self.pid,
            active,
        }
    }
}

/// Enumerate all connected pads in priority order (V1 > Switch > XInput > Sony).
/// hidapi covers Flydigi V1 and Switch Pro cross-platform; XInput/Sony come from
/// the platform's evdev (Linux) or XInput slots + hidapi (Windows).
///
/// `exclude_xinput_slot` is the XInput slot occupied by the daemon's OWN
/// virtual ViGEm pad while a session is active: it must never be listed (or
/// auto-selected) as a physical pad. Windows-only; ignored on Linux.
pub fn list_connected_pads(exclude_xinput_slot: Option<u32>) -> Vec<ConnectedPad> {
    #[cfg(not(target_os = "windows"))]
    let _ = exclude_xinput_slot;
    let mut pads = Vec::new();
    let hid = flydigi_proto::discovery::list().unwrap_or_default();
    for d in flydigi_proto::discovery::vendor_devices(&hid) {
        pads.push(ConnectedPad {
            id: d.path.clone(),
            kind: "flydigi-v1".into(),
            label: d.product.clone().unwrap_or_else(|| "Flydigi Vader".into()),
            vid: d.vid,
            pid: d.pid,
            motion_path: None,
        });
    }
    for d in flydigi_proto::discovery::switch_devices(&hid) {
        pads.push(ConnectedPad {
            id: d.path.clone(),
            kind: "switch-pro".into(),
            label: d
                .product
                .clone()
                .unwrap_or_else(|| "Switch Pro Controller".into()),
            vid: d.vid,
            pid: d.pid,
            motion_path: None,
        });
    }
    #[cfg(target_os = "linux")]
    {
        for path in platform::linux::list_xinput_paths() {
            pads.push(ConnectedPad {
                id: path.to_string_lossy().into_owned(),
                kind: "xinput".into(),
                label: "XInput Controller".into(),
                vid: flydigi_proto::xinput::XINPUT_VID,
                pid: flydigi_proto::xinput::XINPUT_PID,
                motion_path: None,
            });
        }
        for (kind, path, motion) in platform::linux::list_sony_paths() {
            pads.push(ConnectedPad {
                id: path.to_string_lossy().into_owned(),
                kind: kind.connected_kind().into(),
                label: kind.name().into(),
                vid: flydigi_proto::sony::SONY_VID,
                pid: sony_representative_pid(kind),
                motion_path: motion.map(|p| p.to_string_lossy().into_owned()),
            });
        }
    }
    #[cfg(target_os = "windows")]
    {
        for slot in platform::windows::xinput::list_connected_slots(exclude_xinput_slot) {
            pads.push(ConnectedPad {
                // Matches the Windows session's device_path ("xinput:{slot}").
                id: format!("xinput:{slot}"),
                kind: "xinput".into(),
                label: format!("XInput Controller (slot {slot})"),
                vid: flydigi_proto::xinput::XINPUT_VID,
                pid: flydigi_proto::xinput::XINPUT_PID,
                motion_path: None,
            });
        }
        // Sony pads are read directly over HID on Windows (no hid-playstation
        // kernel driver), so they come from the same hidapi enumeration.
        for d in flydigi_proto::discovery::sony_devices(&hid) {
            let Some(kind) = flydigi_proto::sony::sony_kind(d.vid, d.pid) else {
                continue;
            };
            pads.push(ConnectedPad {
                id: d.path.clone(),
                kind: kind.connected_kind().into(),
                label: kind.name().into(),
                vid: d.vid,
                pid: d.pid,
                motion_path: None,
            });
        }
    }
    pads
}

#[cfg(target_os = "linux")]
fn sony_representative_pid(kind: flydigi_proto::sony::SonyKind) -> u16 {
    use flydigi_proto::sony::{SonyKind, DS4_PID, DUALSENSE_EDGE_PID, DUALSENSE_PID};
    match kind {
        SonyKind::DualShock4 => DS4_PID,
        SonyKind::DualSense => DUALSENSE_PID,
        SonyKind::DualSenseEdge => DUALSENSE_EDGE_PID,
    }
}

/// Choose the pad to configure: the explicitly selected one if present, else the
/// first in priority order (auto). A selection whose pad is unplugged falls back
/// to auto until it returns. Pure — testable without hardware.
pub fn choose_pad<'a>(
    pads: &'a [ConnectedPad],
    selected: Option<&str>,
) -> Option<&'a ConnectedPad> {
    if let Some(id) = selected {
        if let Some(p) = pads.iter().find(|p| p.id == id) {
            return Some(p);
        }
    }
    pads.first()
}

/// Build the ListDevices response payload: every pad with the active one marked.
pub fn device_summaries(pads: &[ConnectedPad], active_id: Option<&str>) -> Vec<DeviceSummary> {
    pads.iter()
        .map(|p| p.summary(active_id == Some(p.id.as_str())))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pad(id: &str, kind: &str) -> ConnectedPad {
        ConnectedPad {
            id: id.into(),
            kind: kind.into(),
            label: kind.into(),
            vid: 0,
            pid: 0,
            motion_path: None,
        }
    }

    #[test]
    fn choose_pad_auto_takes_priority_first() {
        let pads = vec![pad("v1", "flydigi-v1"), pad("xi", "xinput")];
        assert_eq!(choose_pad(&pads, None).unwrap().id, "v1");
    }

    #[test]
    fn choose_pad_honors_selection() {
        let pads = vec![pad("v1", "flydigi-v1"), pad("xi", "xinput")];
        assert_eq!(choose_pad(&pads, Some("xi")).unwrap().id, "xi");
    }

    #[test]
    fn choose_pad_unplugged_selection_falls_back_to_auto() {
        let pads = vec![pad("v1", "flydigi-v1")];
        assert_eq!(choose_pad(&pads, Some("gone")).unwrap().id, "v1");
        assert!(choose_pad(&[], Some("v1")).is_none());
        assert!(choose_pad(&[], None).is_none());
    }

    #[test]
    fn summaries_mark_only_the_active_pad() {
        let pads = vec![pad("v1", "flydigi-v1"), pad("xi", "xinput")];
        let s = device_summaries(&pads, Some("xi"));
        assert!(!s[0].active);
        assert!(s[1].active);
        let none = device_summaries(&pads, None);
        assert!(none.iter().all(|d| !d.active));
    }
}
