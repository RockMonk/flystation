//! Точка расширения на новые геймпады: драйвер + реестр.

use crate::state::DeviceState;

/// Драйвер конкретного устройства/поколения протокола.
///
/// Новый геймпад = реализация этого trait + запись в [`registry`];
/// ядро и движок маппинга не меняются.
pub trait DeviceDriver: Send + Sync {
    fn id(&self) -> &'static str;
    fn matches(&self, vid: u16, pid: u16) -> bool;
    fn parse_input(&self, report: &[u8]) -> Option<DeviceState>;
    // Далее (Фаза 1+): команды info/rumble/config, capabilities, калибровка.
}

/// Драйвер «старого диалекта» (V1): Vader 4 Pro и совместимые.
pub struct V1Driver;

impl DeviceDriver for V1Driver {
    fn id(&self) -> &'static str {
        "flydigi-v1"
    }

    fn matches(&self, vid: u16, pid: u16) -> bool {
        crate::discovery::is_flydigi_v1(vid, pid)
    }

    fn parse_input(&self, _report: &[u8]) -> Option<DeviceState> {
        // TODO(Фаза 1): парсер по проверенной карте (docs/PROTOCOL-V4P.md).
        todo!("V1 input parser — Фаза 1")
    }
}

/// Реестр драйверов. Новые устройства добавляются сюда.
pub fn registry() -> Vec<Box<dyn DeviceDriver>> {
    vec![Box::new(V1Driver)]
}
