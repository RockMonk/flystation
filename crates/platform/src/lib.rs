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

/// Команда вибрации с РАЗДЕЛЬНЫМИ каналами: основные моторы и триггеры
/// не обязаны зеркалить друг друга. evdev FF_RUMBLE несёт только
/// strong/weak для основных моторов, поэтому триггерные каналы при
/// `from_ff` остаются нулевыми, а не копией основных (как было раньше:
/// демон слал `rumble_packet(l, r, l, r)`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RumbleCommand {
    pub left: u16,
    pub right: u16,
    pub left_trigger: u16,
    pub right_trigger: u16,
}

impl RumbleCommand {
    pub const STOP: Self = Self {
        left: 0,
        right: 0,
        left_trigger: 0,
        right_trigger: 0,
    };

    pub fn from_ff(strong: u16, weak: u16) -> Self {
        Self {
            left: strong,
            right: weak,
            left_trigger: 0,
            right_trigger: 0,
        }
    }

    pub fn is_stop(&self) -> bool {
        *self == Self::STOP
    }
}

/// Виртуальный геймпад вывода.
pub trait VirtualPad: Send {
    fn send(&mut self, state: &flydigi_proto::DeviceState) -> Result<(), PlatformError>;

    /// Неблокирующий опрос FF-событий. Возвращает последнюю команду вибрации,
    /// `RumbleCommand::STOP` = стоп, None = событий нет. По умолчанию FF нет.
    fn poll_ff(&mut self) -> Result<Option<RumbleCommand>, PlatformError> {
        Ok(None)
    }
}

/// Виртуальная клавиатура вывода (Фаза 3: действия Key/Turbo/Toggle из движка).
/// Коды — строки evdev-вида ("KEY_LEFTSHIFT", "KEY_A", ...); неизвестный код — ошибка.
pub trait VirtualKeyboard: Send {
    fn send_key(&mut self, code: &str, pressed: bool) -> Result<(), PlatformError>;
}

/// Виртуальная мышь вывода (Фаза 3: кнопки; движение — Фаза 4, gyro/stick->mouse).
/// Коды кнопок — строки evdev-вида ("BTN_LEFT", "BTN_RIGHT", "BTN_MIDDLE", ...).
pub trait VirtualMouse: Send {
    fn send_button(&mut self, button: &str, pressed: bool) -> Result<(), PlatformError>;
    fn move_by(&mut self, _dx: i32, _dy: i32) -> Result<(), PlatformError> {
        Ok(())
    }
    fn wheel(&mut self, _delta: i32) -> Result<(), PlatformError> {
        Ok(())
    }
}

/// Физическая мышь ввода для mouse→stick (Фаза 4).
/// poll_delta неблокирующе возвращает суммарные дельты REL_X/REL_Y
/// с прошлого вызова; (0, 0), если движения не было.
pub trait PhysicalMouse: Send {
    fn poll_delta(&mut self) -> Result<(i32, i32), PlatformError>;
}

/// Фабрика виртуальных устройств вывода.
pub trait OutputBackend: Send + Sync {
    fn create_pad(&self, model: vdev::PadModel) -> Result<Box<dyn VirtualPad>, PlatformError>;
    fn create_keyboard(&self) -> Result<Box<dyn VirtualKeyboard>, PlatformError> {
        Err(PlatformError::Other(
            "виртуальная клавиатура не поддерживается этим бэкендом".into(),
        ))
    }
    fn create_mouse(&self) -> Result<Box<dyn VirtualMouse>, PlatformError> {
        Err(PlatformError::Other(
            "виртуальная мышь не поддерживается этим бэкендом".into(),
        ))
    }
    fn create_physical_mouse(&self) -> Result<Box<dyn PhysicalMouse>, PlatformError> {
        Err(PlatformError::Other(
            "физическая мышь не поддерживается этим бэкендом".into(),
        ))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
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
