//! Кроссплатформенные модели виртуальных устройств (раскладки, оси, кнопки).
//!
//! Конкретный вывод — через `platform::output` (uinput/uhid на Linux, ViGEm на Windows).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PadModel {
    Xbox360,
    XboxOne,
    DualShock4,
    SwitchPro,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    LeftX,
    LeftY,
    RightX,
    RightY,
    LeftTrigger,
    RightTrigger,
}

// TODO(Фаза 2): HID-дескрипторы и маппинг осей/кнопок для каждой модели.
