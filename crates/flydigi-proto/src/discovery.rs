//! Flydigi device discovery via hidapi (cross-platform).

use crate::error::Error;

pub const FLYDIGI_V1_VID: u16 = 0x04b4;
pub const FLYDIGI_V2_VID: u16 = 0x37d7;
pub const V1_GAMEPAD_PID: u16 = 0x2412;
/// Variant from padctl (37d7:3001) — needs hardware verification (Phase 0).
pub const VADER4PRO_ALT_PID: u16 = 0x3001;
/// Usage page of the V1 vendor interface (protocol: input 0x04, commands 0x05).
/// The device must be selected by this, not by the interface number:
/// the interface number is not guaranteed on other OSes/firmwares, while the usage page
/// is baked into the HID descriptor (hardware, 2026-12-01: hidraw6, descriptor
/// starts with 06 a0 ff; the other interfaces are 0x01 and 0xFFEE).
pub const VENDOR_USAGE_PAGE: u16 = 0xFFA0;

#[derive(Debug, Clone)]
pub struct FoundDevice {
    pub vid: u16,
    pub pid: u16,
    pub path: String,
    pub interface: i32,
    pub usage_page: u16,
    pub usage: u16,
    pub product: Option<String>,
}

/// The "old dialect" (V1): Vader 4 Pro and compatible pads.
pub fn is_flydigi_v1(vid: u16, pid: u16) -> bool {
    (vid == FLYDIGI_V1_VID && pid == V1_GAMEPAD_PID)
        || (vid == FLYDIGI_V2_VID && pid == VADER4PRO_ALT_PID)
}

/// All known Flydigi devices (V1 + the new V2 generation).
pub fn is_flydigi(vid: u16, pid: u16) -> bool {
    is_flydigi_v1(vid, pid) || (vid == FLYDIGI_V2_VID && matches!(pid, 0x2501 | 0x2502 | 0x2401))
}

/// A device that one of the daemon sessions can actually open:
/// Flydigi V1, Switch Pro, an XInput pad, or Sony (evdev). Audit 2026-12-10: hotplug
/// used to send Connected for V2 PIDs that no session can open
/// (discovery is broader than the drivers).
pub fn is_supported_known(vid: u16, pid: u16) -> bool {
    is_flydigi_v1(vid, pid)
        || crate::switch::is_switch_pro(vid, pid)
        || crate::xinput::is_xinput(vid, pid)
        || crate::sony::sony_kind(vid, pid).is_some()
}

/// The device is a V1 vendor interface: VID/PID matched and usage page is 0xFFA0.
pub fn is_vendor_device(d: &FoundDevice) -> bool {
    is_flydigi_v1(d.vid, d.pid) && d.usage_page == VENDOR_USAGE_PAGE
}

/// Picks the vendor interface from the list of found devices.
///
/// The primary criterion is usage page 0xFFA0. The fallback to interface == 2
/// is only needed for hidapi backends where the usage page is unavailable and
/// returns 0 (linux libusb): there the interface number is all that is left,
/// and for V1 it is consistently 2.
pub fn vendor_device(devices: &[FoundDevice]) -> Option<&FoundDevice> {
    devices.iter().find(|d| is_vendor_device(d)).or_else(|| {
        devices
            .iter()
            .find(|d| is_flydigi_v1(d.vid, d.pid) && d.usage_page == 0 && d.interface == 2)
    })
}

/// Path to the vendor interface of the first V1 device, if one is connected.
pub fn vendor_path(devices: &[FoundDevice]) -> Option<String> {
    vendor_device(devices).map(|d| d.path.clone())
}

/// Every V1 vendor interface (one per physical pad) for the multi-gamepad
/// switcher (Phase 2). Prefers usage page 0xFFA0 globally; only when no device
/// reports it (hidapi backend without usage pages) falls back to interface == 2.
pub fn vendor_devices(devices: &[FoundDevice]) -> Vec<&FoundDevice> {
    let by_page: Vec<&FoundDevice> = devices.iter().filter(|d| is_vendor_device(d)).collect();
    if !by_page.is_empty() {
        return by_page;
    }
    devices
        .iter()
        .filter(|d| is_flydigi_v1(d.vid, d.pid) && d.usage_page == 0 && d.interface == 2)
        .collect()
}

/// Every Nintendo Switch Pro Controller hidraw node (one per physical pad).
pub fn switch_devices(devices: &[FoundDevice]) -> Vec<&FoundDevice> {
    devices
        .iter()
        .filter(|d| crate::switch::is_switch_pro(d.vid, d.pid))
        .collect()
}

/// Path to the Nintendo Switch Pro Controller hidraw node, if it is connected.
pub fn switch_path(devices: &[FoundDevice]) -> Option<String> {
    devices
        .iter()
        .find(|d| crate::switch::is_switch_pro(d.vid, d.pid))
        .map(|d| d.path.clone())
}

/// Sony controllers expose several HID interfaces (gamepad, audio, touchpad).
/// Pick the gamepad collection: Generic Desktop / Game Pad (0x0001/0x0005),
/// falling back to any Generic Desktop collection when the backend reports a
/// non-standard usage, and finally to all candidates if usage pages are
/// unavailable (Linux libusb backends).
pub fn sony_devices(devices: &[FoundDevice]) -> Vec<&FoundDevice> {
    let all: Vec<&FoundDevice> = devices
        .iter()
        .filter(|d| crate::sony::sony_kind(d.vid, d.pid).is_some())
        .collect();
    let gamepad: Vec<&FoundDevice> = all
        .iter()
        .copied()
        .filter(|d| d.usage_page == 0x0001 && d.usage == 0x0005)
        .collect();
    if !gamepad.is_empty() {
        return gamepad;
    }
    let generic: Vec<&FoundDevice> = all
        .iter()
        .copied()
        .filter(|d| d.usage_page == 0x0001)
        .collect();
    if !generic.is_empty() {
        return generic;
    }
    all
}

/// Every HID interface of connected Sony controllers (gamepad, audio and
/// touchpad collections alike). Used by HidHide on Windows to hide the whole
/// physical pad while a virtual one is active.
pub fn list_sony_interfaces() -> Result<Vec<FoundDevice>, Error> {
    let api = hidapi::HidApi::new()?;
    let mut out = Vec::new();
    for d in api.device_list() {
        let (vid, pid) = (d.vendor_id(), d.product_id());
        if crate::sony::sony_kind(vid, pid).is_some() {
            out.push(FoundDevice {
                vid,
                pid,
                path: d.path().to_string_lossy().into_owned(),
                interface: d.interface_number(),
                usage_page: d.usage_page(),
                usage: d.usage(),
                product: d.product_string().map(|s| s.to_owned()),
            });
        }
    }
    Ok(out)
}

/// Enumerates connected Flydigi devices, Switch Pro Controllers and the
/// gamepad HID interface of Sony controllers (DS4/DualSense/Edge).
pub fn list() -> Result<Vec<FoundDevice>, Error> {
    let api = hidapi::HidApi::new()?;
    let mut out = Vec::new();
    let mut sony = Vec::new();
    for d in api.device_list() {
        let (vid, pid) = (d.vendor_id(), d.product_id());
        let dev = FoundDevice {
            vid,
            pid,
            path: d.path().to_string_lossy().into_owned(),
            interface: d.interface_number(),
            usage_page: d.usage_page(),
            usage: d.usage(),
            product: d.product_string().map(|s| s.to_owned()),
        };
        if is_flydigi(vid, pid) || crate::switch::is_switch_pro(vid, pid) {
            out.push(dev);
        } else if crate::sony::sony_kind(vid, pid).is_some() {
            sony.push(dev);
        }
    }
    let filtered: Vec<FoundDevice> = sony_devices(&sony).into_iter().cloned().collect();
    out.extend(filtered);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter() {
        assert!(is_flydigi(0x04b4, 0x2412));
        assert!(is_flydigi(0x37d7, 0x3001));
        assert!(is_flydigi(0x37d7, 0x2401));
        assert!(!is_flydigi(0x054c, 0x05c4)); // Sony DS4 — not Flydigi
        assert!(is_supported_known(0x054c, 0x05c4)); // but the Sony session opens it
        assert!(is_supported_known(0x054c, 0x0ce6));
        assert!(is_supported_known(0x054c, 0x0df2));
        assert!(!is_supported_known(0x054c, 0x0268)); // DualShock 3 is not supported
    }

    fn dev(interface: i32, usage_page: u16, path: &str) -> FoundDevice {
        FoundDevice {
            vid: 0x04b4,
            pid: 0x2412,
            path: path.into(),
            interface,
            usage_page,
            usage: 0,
            product: None,
        }
    }

    #[test]
    fn vendor_selection_prefers_usage_page_over_interface_number() {
        // As on real hardware: gamepad 0x01, mouse 0x01, vendor 0xFFA0, OTA 0xFFEE.
        let devices = vec![
            dev(0, 0x0001, "gamepad"),
            dev(1, 0x0001, "mouse"),
            dev(2, VENDOR_USAGE_PAGE, "vendor"),
            dev(3, 0xFFEE, "ota"),
        ];
        assert_eq!(vendor_path(&devices).as_deref(), Some("vendor"));
        // Usage page matters more than the number: a vendor interface on a "non-standard" interface is still found.
        let shifted = vec![
            dev(0, 0x0001, "gamepad"),
            dev(5, VENDOR_USAGE_PAGE, "vendor5"),
        ];
        assert_eq!(vendor_path(&shifted).as_deref(), Some("vendor5"));
    }

    #[test]
    fn vendor_selection_fallback_only_when_usage_page_unknown() {
        // Backend without a usage page (0) — fall back to interface == 2.
        let unknown = vec![dev(0, 0, "gamepad"), dev(2, 0, "iface2")];
        assert_eq!(vendor_path(&unknown).as_deref(), Some("iface2"));
        // But if the usage page is known and it is not 0xFFA0, interface == 2 does not help.
        let known_other = vec![dev(2, 0xFFEE, "ota")];
        assert_eq!(vendor_path(&known_other), None);
        assert_eq!(vendor_path(&[]), None);
    }
}
