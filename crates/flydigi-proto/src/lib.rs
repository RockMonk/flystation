//! Протокольный слой Flydigi (кроссплатформенный).
//!
//! Не содержит ОС-зависимостей: HID-доступ через `hidapi` (Linux/macOS/Windows).
//! Точка расширения на новые геймпады — [`driver::DeviceDriver`] + реестр.

pub mod config;
pub mod discovery;
pub mod driver;
pub mod error;
pub mod state;
pub mod switch;
pub mod v1;
pub mod xinput;

pub use error::Error;
pub use state::{remap_stick, Buttons, DeviceState, Hat};
