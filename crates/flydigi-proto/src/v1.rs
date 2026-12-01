//! Константы протокола V1 («старый диалект»).
//!
//! Гипотеза карты — по SDL `SDL_hidapi_flydigi.c`; верификация на железе в Фазе 0.

pub const REPORT_ID_INPUT: u8 = 0x04;
pub const INPUT_MARKER: u8 = 0xFE;
pub const REPORT_ID_COMMAND: u8 = 0x05;
pub const CMD_DEVICE_INFO: u8 = 0xEC;
pub const CMD_RUMBLE: u8 = 0x0F;
pub const CMD_DONGLE_VERSION: u8 = 0x11;

// Смещения во входном репорте (32 байта).
pub const OFF_EXTRA_BUTTONS: usize = 7;
pub const OFF_HOME: usize = 8;
pub const OFF_FACE_HAT: usize = 9;
pub const OFF_SHOULDER: usize = 10;
pub const OFF_LX: usize = 17;
pub const OFF_LY: usize = 19;
pub const OFF_RX: usize = 21;
pub const OFF_RY: usize = 22;
pub const OFF_LT: usize = 23;
pub const OFF_RT: usize = 24;
pub const OFF_GYRO_PITCH: usize = 26;
pub const OFF_GYRO_ROLL: usize = 29;
pub const OFF_GYRO_YAW_LO: usize = 18;
pub const OFF_GYRO_YAW_HI: usize = 20;

// Биты байта 7 (гипотеза SDL).
pub const BIT_C: u8 = 0x01;
pub const BIT_Z: u8 = 0x02;
pub const BIT_M1: u8 = 0x04;
pub const BIT_M2: u8 = 0x08;
pub const BIT_M3: u8 = 0x10;
pub const BIT_M4: u8 = 0x20;

/// Собирает «разорванный» yaw: low = байт 18, high = байт 20.
pub fn decode_yaw(report: &[u8]) -> i16 {
    i16::from_le_bytes([report[OFF_GYRO_YAW_LO], report[OFF_GYRO_YAW_HI]])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yaw_split() {
        let mut r = [0u8; 32];
        r[OFF_GYRO_YAW_LO] = 0x34;
        r[OFF_GYRO_YAW_HI] = 0x12;
        assert_eq!(decode_yaw(&r), 0x1234);
    }
}
