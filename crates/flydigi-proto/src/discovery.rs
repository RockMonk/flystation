//! Discovery устройств Flydigi через hidapi (кроссплатформенно).

use crate::error::Error;

pub const FLYDIGI_V1_VID: u16 = 0x04b4;
pub const FLYDIGI_V2_VID: u16 = 0x37d7;
pub const V1_GAMEPAD_PID: u16 = 0x2412;
/// Вариант из padctl (37d7:3001) — требует проверки на железе (Фаза 0).
pub const VADER4PRO_ALT_PID: u16 = 0x3001;
/// Usage page vendor-интерфейса V1 (протокол: input 0x04, команды 0x05).
/// Именно по ней, а не по номеру интерфейса, нужно выбирать устройство:
/// номер интерфейса не гарантирован на других ОС/прошивках, а usage page
/// зашита в HID-дескриптор (на железе 2026-12-01: hidraw6, дескриптор
/// начинается с 06 a0 ff; остальные интерфейсы — 0x01 и 0xFFEE).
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

/// «Старый диалект» (V1): Vader 4 Pro и совместимые.
pub fn is_flydigi_v1(vid: u16, pid: u16) -> bool {
    (vid == FLYDIGI_V1_VID && pid == V1_GAMEPAD_PID)
        || (vid == FLYDIGI_V2_VID && pid == VADER4PRO_ALT_PID)
}

/// Все известные Flydigi (V1 + новое поколение V2).
pub fn is_flydigi(vid: u16, pid: u16) -> bool {
    is_flydigi_v1(vid, pid) || (vid == FLYDIGI_V2_VID && matches!(pid, 0x2501 | 0x2502 | 0x2401))
}

/// Устройство, которое реально умеет открыть одна из сессий демона:
/// Flydigi V1, Switch Pro, XInput-пад или Sony (evdev). Аудит 2026-12-10: hotplug
/// раньше слал Connected для V2-PID, которые ни одна сессия открыть
/// не может (discovery шире драйверов).
pub fn is_supported_known(vid: u16, pid: u16) -> bool {
    is_flydigi_v1(vid, pid)
        || crate::switch::is_switch_pro(vid, pid)
        || crate::xinput::is_xinput(vid, pid)
        || crate::sony::sony_kind(vid, pid).is_some()
}

/// Устройство — vendor-интерфейс V1: совпал VID/PID и usage page 0xFFA0.
pub fn is_vendor_device(d: &FoundDevice) -> bool {
    is_flydigi_v1(d.vid, d.pid) && d.usage_page == VENDOR_USAGE_PAGE
}

/// Выбирает vendor-интерфейс из списка найденных устройств.
///
/// Основной критерий — usage page 0xFFA0. Fallback на interface == 2
/// нужен только для бэкендов hidapi, где usage page недоступна и
/// возвращается 0 (linux libusb): там номер интерфейса — единственное,
/// что осталось, и для V1 он стабильно равен 2.
pub fn vendor_device(devices: &[FoundDevice]) -> Option<&FoundDevice> {
    devices.iter().find(|d| is_vendor_device(d)).or_else(|| {
        devices
            .iter()
            .find(|d| is_flydigi_v1(d.vid, d.pid) && d.usage_page == 0 && d.interface == 2)
    })
}

/// Путь к vendor-интерфейсу первого V1-устройства, если оно подключено.
pub fn vendor_path(devices: &[FoundDevice]) -> Option<String> {
    vendor_device(devices).map(|d| d.path.clone())
}

/// Путь к hidraw Nintendo Switch Pro Controller, если он подключён.
pub fn switch_path(devices: &[FoundDevice]) -> Option<String> {
    devices
        .iter()
        .find(|d| crate::switch::is_switch_pro(d.vid, d.pid))
        .map(|d| d.path.clone())
}

/// Перечисляет подключённые устройства Flydigi и Switch Pro Controller.
pub fn list() -> Result<Vec<FoundDevice>, Error> {
    let api = hidapi::HidApi::new()?;
    let mut out = Vec::new();
    for d in api.device_list() {
        let (vid, pid) = (d.vendor_id(), d.product_id());
        if is_flydigi(vid, pid) || crate::switch::is_switch_pro(vid, pid) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter() {
        assert!(is_flydigi(0x04b4, 0x2412));
        assert!(is_flydigi(0x37d7, 0x3001));
        assert!(is_flydigi(0x37d7, 0x2401));
        assert!(!is_flydigi(0x054c, 0x05c4)); // Sony DS4 — не Flydigi
        assert!(is_supported_known(0x054c, 0x05c4)); // но сессия Sony его открывает
        assert!(is_supported_known(0x054c, 0x0ce6));
        assert!(is_supported_known(0x054c, 0x0df2));
        assert!(!is_supported_known(0x054c, 0x0268)); // DualShock 3 не поддерживаем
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
        // Как на реальном железе: gamepad 0x01, mouse 0x01, vendor 0xFFA0, OTA 0xFFEE.
        let devices = vec![
            dev(0, 0x0001, "gamepad"),
            dev(1, 0x0001, "mouse"),
            dev(2, VENDOR_USAGE_PAGE, "vendor"),
            dev(3, 0xFFEE, "ota"),
        ];
        assert_eq!(vendor_path(&devices).as_deref(), Some("vendor"));
        // Usage page важнее номера: vendor на «нестандартном» интерфейсе всё равно находится.
        let shifted = vec![
            dev(0, 0x0001, "gamepad"),
            dev(5, VENDOR_USAGE_PAGE, "vendor5"),
        ];
        assert_eq!(vendor_path(&shifted).as_deref(), Some("vendor5"));
    }

    #[test]
    fn vendor_selection_fallback_only_when_usage_page_unknown() {
        // Бэкенд без usage page (0) — fallback на interface == 2.
        let unknown = vec![dev(0, 0, "gamepad"), dev(2, 0, "iface2")];
        assert_eq!(vendor_path(&unknown).as_deref(), Some("iface2"));
        // Но если usage page известна и это не 0xFFA0 — interface == 2 не помогает.
        let known_other = vec![dev(2, 0xFFEE, "ota")];
        assert_eq!(vendor_path(&known_other), None);
        assert_eq!(vendor_path(&[]), None);
    }
}
