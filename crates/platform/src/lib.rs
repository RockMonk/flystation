//! Платформенная абстракция (PAL).
//!
//! Всё ОС-специфичное — за этими trait-ами; реализации выбираются через `cfg(target_os)`.
//! Ядро (`flydigi-proto`, `input-engine`, `vdev`) от ОС не зависит.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum PlatformError {
    #[error("platform error: {0}")]
    Other(String),
}

/// Доступ к физическому HID-устройству (чтение/запись/exclusive grab).
pub trait HidDevice: Send {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, PlatformError>;
    fn write(&mut self, data: &[u8]) -> Result<usize, PlatformError>;
    fn set_exclusive(&mut self, exclusive: bool) -> Result<(), PlatformError>;
}

/// Виртуальный геймпад вывода.
pub trait VirtualPad: Send {
    fn send(&mut self, state: &flydigi_proto::DeviceState) -> Result<(), PlatformError>;

    /// Неблокирующий опрос FF-событий. Возвращает последнюю команду вибрации
    /// (strong, weak), (0,0) = стоп, None = событий нет. По умолчанию FF нет.
    fn poll_ff(&mut self) -> Result<Option<(u16, u16)>, PlatformError> {
        Ok(None)
    }
}

/// Фабрика виртуальных устройств вывода.
pub trait OutputBackend: Send + Sync {
    fn create_pad(&self, model: vdev::PadModel) -> Result<Box<dyn VirtualPad>, PlatformError>;
    // Клавиатура/мышь — Фазы 3–4.
}

#[derive(Debug, Clone)]
pub enum HotplugEvent {
    Connected { vid: u16, pid: u16 },
    Disconnected { vid: u16, pid: u16 },
}

/// Мониторинг подключения/отключения устройств.
pub trait HotplugMonitor: Send {
    fn next_event(&mut self) -> Option<HotplugEvent>;
}

/// Активное приложение (для per-app автопрофилей).
pub trait ForegroundApp: Send {
    fn current(&self) -> Option<String>;
}

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "windows")]
pub mod windows;
