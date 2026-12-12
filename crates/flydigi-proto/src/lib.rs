//! Протокольный слой Flydigi (кроссплатформенный).
//!
//! Не содержит ОС-зависимостей: HID-доступ через `hidapi` (Linux/macOS/Windows).
//! Поддерживаемые протоколы — отдельные модули ([`v1`], [`switch`], [`xinput`]);
//! новый пад добавляется модулем протокола и сессией демона, без общего реестра.

pub mod config;
pub mod discovery;
pub mod error;
pub mod sony;
pub mod state;
pub mod switch;
pub mod v1;
pub mod xinput;

pub use error::Error;
pub use state::{remap_stick, Buttons, DeviceState, Hat};
