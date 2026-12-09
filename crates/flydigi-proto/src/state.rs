//! Нормализованное состояние устройства (не зависит от раскладки конкретной модели).

use bitflags::bitflags;

bitflags! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Buttons: u32 {
        const A = 1 << 0;
        const B = 1 << 1;
        const X = 1 << 2;
        const Y = 1 << 3;
        const LB = 1 << 4;
        const RB = 1 << 5;
        const LS = 1 << 6;
        const RS = 1 << 7;
        const START = 1 << 8;
        const BACK = 1 << 9;
        const GUIDE = 1 << 10;
        const M1 = 1 << 11;
        const M2 = 1 << 12;
        const M3 = 1 << 13;
        const M4 = 1 << 14;
        const C = 1 << 15;
        const Z = 1 << 16;
        const LT_DIGITAL = 1 << 17;
        const RT_DIGITAL = 1 << 18;
        const DPAD_UP = 1 << 19;
        const DPAD_DOWN = 1 << 20;
        const DPAD_LEFT = 1 << 21;
        const DPAD_RIGHT = 1 << 22;
        const CAPTURE = 1 << 23;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hat {
    Center,
    Up,
    UpRight,
    Right,
    DownRight,
    Down,
    DownLeft,
    Left,
    UpLeft,
}

impl Hat {
    /// Направления крестовины как флаги кнопок: диагональ даёт два флага,
    /// чтобы каждое направление можно было маппить отдельно.
    pub fn buttons(self) -> Buttons {
        match self {
            Self::Center => Buttons::empty(),
            Self::Up => Buttons::DPAD_UP,
            Self::UpRight => Buttons::DPAD_UP | Buttons::DPAD_RIGHT,
            Self::Right => Buttons::DPAD_RIGHT,
            Self::DownRight => Buttons::DPAD_DOWN | Buttons::DPAD_RIGHT,
            Self::Down => Buttons::DPAD_DOWN,
            Self::DownLeft => Buttons::DPAD_DOWN | Buttons::DPAD_LEFT,
            Self::Left => Buttons::DPAD_LEFT,
            Self::UpLeft => Buttons::DPAD_UP | Buttons::DPAD_LEFT,
        }
    }

    /// Собрать hat из флагов направлений (выход движка после ремапа).
    pub fn from_buttons(buttons: Buttons) -> Self {
        let x = i32::from(buttons.contains(Buttons::DPAD_RIGHT))
            - i32::from(buttons.contains(Buttons::DPAD_LEFT));
        let y = i32::from(buttons.contains(Buttons::DPAD_DOWN))
            - i32::from(buttons.contains(Buttons::DPAD_UP));
        match (x, y) {
            (0, -1) => Self::Up,
            (1, -1) => Self::UpRight,
            (1, 0) => Self::Right,
            (1, 1) => Self::DownRight,
            (0, 1) => Self::Down,
            (-1, 1) => Self::DownLeft,
            (-1, 0) => Self::Left,
            (-1, -1) => Self::UpLeft,
            _ => Self::Center,
        }
    }

    /// Координаты hat: x — вправо +, y — вниз + (как в evdev).
    pub fn xy(self) -> (i32, i32) {
        match self {
            Self::Center => (0, 0),
            Self::Up => (0, -1),
            Self::UpRight => (1, -1),
            Self::Right => (1, 0),
            Self::DownRight => (1, 1),
            Self::Down => (0, 1),
            Self::DownLeft => (-1, 1),
            Self::Left => (-1, 0),
            Self::UpLeft => (-1, -1),
        }
    }
}

impl Hat {
    /// Декодирует 4-битный hat (1=Up, 2=Right, 4=Down, 8=Left).
    pub fn from_nibble(n: u8) -> Hat {
        match n & 0x0F {
            1 => Hat::Up,
            3 => Hat::UpRight,
            2 => Hat::Right,
            6 => Hat::DownRight,
            4 => Hat::Down,
            12 => Hat::DownLeft,
            8 => Hat::Left,
            9 => Hat::UpLeft,
            _ => Hat::Center,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DeviceState {
    pub buttons: Buttons,
    pub hat: Hat,
    pub lx: i16,
    pub ly: i16,
    pub rx: i16,
    pub ry: i16,
    pub lt: u8,
    pub rt: u8,
    /// Гироскоп, °/с (масштабы per-model — калибровка, Фаза 0).
    pub gyro: [f32; 3],
    /// Акселерометр, g.
    pub accel: [f32; 3],
    /// Уровень батареи 0..5 (6 = зарядка), если известен.
    pub battery: Option<u8>,
    pub timestamp_ms: u64,
}

impl Default for DeviceState {
    fn default() -> Self {
        Self {
            buttons: Buttons::empty(),
            hat: Hat::Center,
            lx: 0,
            ly: 0,
            rx: 0,
            ry: 0,
            lt: 0,
            rt: 0,
            gyro: [0.0; 3],
            accel: [0.0; 3],
            battery: None,
            timestamp_ms: 0,
        }
    }
}

/// Нормализует 8-битный стик (центр 0x7f) в i16, как SDL.
pub fn remap_stick(v: u8) -> i16 {
    ((v as i32 * 257) - 32768).clamp(-32768, 32767) as i16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hat_decoding() {
        assert_eq!(Hat::from_nibble(0), Hat::Center);
        assert_eq!(Hat::from_nibble(1), Hat::Up);
        assert_eq!(Hat::from_nibble(2), Hat::Right);
        assert_eq!(Hat::from_nibble(4), Hat::Down);
        assert_eq!(Hat::from_nibble(8), Hat::Left);
        assert_eq!(Hat::from_nibble(3), Hat::UpRight);
        assert_eq!(Hat::from_nibble(15), Hat::Center);
    }

    #[test]
    fn stick_remap_center_and_extremes() {
        assert_eq!(remap_stick(0x7f), -129);
        assert_eq!(remap_stick(0), -32768);
        assert_eq!(remap_stick(255), 32767);
    }
}
