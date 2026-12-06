//! Кроссплатформенные модели виртуальных устройств (раскладки, оси, кнопки).
//!
//! Конкретный вывод — через `platform::output` (uinput/uhid на Linux, ViGEm на Windows).

/// Модель виртуального пада. Реализована только Xbox360 (uinput,
/// evdev-раскладка Xbox). Остальные варианты зарезервированы под
/// будущие uhid-бэкенды (DS4/Switch Pro с gyro — отдельная задача
/// ядра): бэкенды обязаны возвращать ошибку для нереализованной
/// модели, а не молча подменять её Xbox360 (аудит P2, этап 3).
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

// HID-дескрипторы и маппинг осей/кнопок для моделей кроме Xbox360
// появятся вместе с их uhid-бэкендами; до тех пор create_pad для них
// возвращает ошибку (см. PadModel).

/// Канонический список клавиш, поддерживаемых виртуальной клавиатурой.
/// Единственный источник правды для валидации профилей (input-engine),
/// объявленных кодов uinput (platform) и списков UI. Коды — строки evdev.
pub const KEY_NAMES: &[&str] = &[
    "KEY_ESC",
    "KEY_1",
    "KEY_2",
    "KEY_3",
    "KEY_4",
    "KEY_5",
    "KEY_6",
    "KEY_7",
    "KEY_8",
    "KEY_9",
    "KEY_0",
    "KEY_MINUS",
    "KEY_EQUAL",
    "KEY_BACKSPACE",
    "KEY_TAB",
    "KEY_Q",
    "KEY_W",
    "KEY_E",
    "KEY_R",
    "KEY_T",
    "KEY_Y",
    "KEY_U",
    "KEY_I",
    "KEY_O",
    "KEY_P",
    "KEY_LEFTBRACE",
    "KEY_RIGHTBRACE",
    "KEY_ENTER",
    "KEY_LEFTCTRL",
    "KEY_A",
    "KEY_S",
    "KEY_D",
    "KEY_F",
    "KEY_G",
    "KEY_H",
    "KEY_J",
    "KEY_K",
    "KEY_L",
    "KEY_SEMICOLON",
    "KEY_APOSTROPHE",
    "KEY_GRAVE",
    "KEY_LEFTSHIFT",
    "KEY_BACKSLASH",
    "KEY_Z",
    "KEY_X",
    "KEY_C",
    "KEY_V",
    "KEY_B",
    "KEY_N",
    "KEY_M",
    "KEY_COMMA",
    "KEY_DOT",
    "KEY_SLASH",
    "KEY_RIGHTSHIFT",
    "KEY_LEFTALT",
    "KEY_SPACE",
    "KEY_CAPSLOCK",
    "KEY_F1",
    "KEY_F2",
    "KEY_F3",
    "KEY_F4",
    "KEY_F5",
    "KEY_F6",
    "KEY_F7",
    "KEY_F8",
    "KEY_F9",
    "KEY_F10",
    "KEY_F11",
    "KEY_F12",
    "KEY_RIGHTCTRL",
    "KEY_RIGHTALT",
    "KEY_HOME",
    "KEY_UP",
    "KEY_PAGEUP",
    "KEY_LEFT",
    "KEY_RIGHT",
    "KEY_END",
    "KEY_DOWN",
    "KEY_PAGEDOWN",
    "KEY_INSERT",
    "KEY_DELETE",
    "KEY_LEFTMETA",
    "KEY_RIGHTMETA",
];

/// Канонический список кнопок мыши, поддерживаемых виртуальной мышью.
/// `BTN_WHEEL_UP`/`BTN_WHEEL_DOWN` — pseudo-кнопки прокрутки: нажатие
/// даёт один щелчок колеса (REL_WHEEL ±1), отпускание ничего не шлёт.
pub const MOUSE_BUTTON_NAMES: &[&str] = &[
    "BTN_LEFT",
    "BTN_RIGHT",
    "BTN_MIDDLE",
    "BTN_SIDE",
    "BTN_EXTRA",
    "BTN_WHEEL_UP",
    "BTN_WHEEL_DOWN",
];

pub fn is_supported_key(name: &str) -> bool {
    KEY_NAMES.contains(&name)
}

pub fn is_supported_mouse_button(name: &str) -> bool {
    MOUSE_BUTTON_NAMES.contains(&name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_and_mouse_lists_are_unique() {
        let mut keys: Vec<&str> = KEY_NAMES.to_vec();
        keys.sort_unstable();
        let before = keys.len();
        keys.dedup();
        assert_eq!(before, keys.len());
        assert!(is_supported_key("KEY_A"));
        assert!(!is_supported_key("KEY_VOLUMEUP"));
        assert!(is_supported_mouse_button("BTN_LEFT"));
        assert!(is_supported_mouse_button("BTN_WHEEL_UP"));
        assert!(is_supported_mouse_button("BTN_WHEEL_DOWN"));
        assert!(!is_supported_mouse_button("BTN_FOO"));
    }
}
