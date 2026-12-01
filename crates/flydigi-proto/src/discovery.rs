//! Discovery устройств Flydigi через hidapi (кроссплатформенно).

use crate::error::Error;

pub const FLYDIGI_V1_VID: u16 = 0x04b4;
pub const FLYDIGI_V2_VID: u16 = 0x37d7;
pub const V1_GAMEPAD_PID: u16 = 0x2412;
/// Вариант из padctl (37d7:3001) — требует проверки на железе (Фаза 0).
pub const VADER4PRO_ALT_PID: u16 = 0x3001;

#[derive(Debug, Clone)]
pub struct FoundDevice {
    pub vid: u16,
    pub pid: u16,
    pub path: String,
    pub interface: i32,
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

/// Перечисляет подключённые устройства Flydigi.
pub fn list() -> Result<Vec<FoundDevice>, Error> {
    let api = hidapi::HidApi::new()?;
    let mut out = Vec::new();
    for d in api.device_list() {
        let (vid, pid) = (d.vendor_id(), d.product_id());
        if is_flydigi(vid, pid) {
            out.push(FoundDevice {
                vid,
                pid,
                path: d.path().to_string_lossy().into_owned(),
                interface: d.interface_number(),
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
        assert!(!is_flydigi(0x054c, 0x05c4)); // Sony DS4
    }
}
