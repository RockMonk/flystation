//! Константы протокола V1 («старый диалект»).
//!
//! Карта кнопок ✅ подтверждена на железе (Vader 4 Pro, DInput, 2026-12-01):
//! совпадает с SDL `SDL_hidapi_flydigi.c`; карта padctl оказалась неверной.
//! Масштабы gyro — ещё требуют измерения (Фаза 0).

pub const REPORT_ID_INPUT: u8 = 0x04;
pub const INPUT_MARKER: u8 = 0xFE;
pub const REPORT_ID_COMMAND: u8 = 0x05;
pub const CMD_DEVICE_INFO: u8 = 0xEC;
pub const CMD_RUMBLE: u8 = 0x0F;
pub const CMD_DONGLE_VERSION: u8 = 0x11;
/// Фаза 5: чтение основного config-блоба (235) и LED-конфига (229),
/// запись — 234 и 231, эхо команды в ответах — в байте 15.
pub const CMD_READ_CONFIG: u8 = 235;
pub const CMD_WRITE_CONFIG: u8 = 234;
pub const CMD_READ_LED_CONFIG: u8 = 229;
pub const CMD_WRITE_LED_CONFIG: u8 = 231;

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

// Биты байта 7 (доп. кнопки) — подтверждено.
pub const BIT_C: u8 = 0x01;
pub const BIT_Z: u8 = 0x02;
pub const BIT_M1: u8 = 0x04;
pub const BIT_M2: u8 = 0x08;
pub const BIT_M3: u8 = 0x10;
pub const BIT_M4: u8 = 0x20;

// Биты байта 8 — подтверждено (Home).
pub const BIT_PLUS: u8 = 0x01;
pub const BIT_HOME: u8 = 0x08;

// Биты байта 9 (face + Back); hat = младший ниббл — подтверждено.
// 0x80 — физическая X (SDL_GAMEPAD_BUTTON_WEST), не Y: живой тест UI
// показывал подсветку Y при нажатии X, сверка с SDL_hidapi_flydigi.c
// подтвердила обмен.
pub const BIT_A: u8 = 0x10;
pub const BIT_B: u8 = 0x20;
pub const BIT_BACK: u8 = 0x40;
pub const BIT_X: u8 = 0x80;

// Биты байта 10 — подтверждено.
pub const BIT_Y: u8 = 0x01;
pub const BIT_START: u8 = 0x02;
pub const BIT_LB: u8 = 0x04;
pub const BIT_RB: u8 = 0x08;
pub const BIT_LT: u8 = 0x10;
pub const BIT_RT: u8 = 0x20;
pub const BIT_LS: u8 = 0x40;
pub const BIT_RS: u8 = 0x80;

use crate::state::{remap_stick, Buttons, DeviceState, Hat};

/// Разбирает кнопки из 32-байтового репорта (карта подтверждена на железе).
///
/// Preconditions: `report.len() >= 11`.
pub fn parse_buttons(report: &[u8]) -> Buttons {
    let mut b = Buttons::empty();
    let mut set = |byte: u8, mask: u8, flag: Buttons| {
        if byte & mask != 0 {
            b |= flag;
        }
    };
    let (b7, b8, b9, b10) = (
        report[OFF_EXTRA_BUTTONS],
        report[OFF_HOME],
        report[OFF_FACE_HAT],
        report[OFF_SHOULDER],
    );
    set(b7, BIT_C, Buttons::C);
    set(b7, BIT_Z, Buttons::Z);
    set(b7, BIT_M1, Buttons::M1);
    set(b7, BIT_M2, Buttons::M2);
    set(b7, BIT_M3, Buttons::M3);
    set(b7, BIT_M4, Buttons::M4);
    set(b8, BIT_HOME, Buttons::GUIDE);
    set(b9, BIT_A, Buttons::A);
    set(b9, BIT_B, Buttons::B);
    set(b9, BIT_BACK, Buttons::BACK);
    set(b9, BIT_X, Buttons::X);
    set(b10, BIT_Y, Buttons::Y);
    set(b10, BIT_START, Buttons::START);
    set(b10, BIT_LB, Buttons::LB);
    set(b10, BIT_RB, Buttons::RB);
    set(b10, BIT_LT, Buttons::LT_DIGITAL);
    set(b10, BIT_RT, Buttons::RT_DIGITAL);
    set(b10, BIT_LS, Buttons::LS);
    set(b10, BIT_RS, Buttons::RS);
    b
}

/// Hat (D-pad) из младшего ниббла байта 9.
pub fn parse_hat(report: &[u8]) -> Hat {
    Hat::from_nibble(report[OFF_FACE_HAT])
}

/// Собирает «разорванный» yaw: low = байт 18, high = байт 20.
pub fn decode_yaw(report: &[u8]) -> i16 {
    i16::from_le_bytes([report[OFF_GYRO_YAW_LO], report[OFF_GYRO_YAW_HI]])
}

/// Сырые значения gyro (pitch, yaw, roll), i16 — для измерения масштаба (Фаза 0).
pub fn gyro_raw(report: &[u8]) -> [i16; 3] {
    let pitch = i16::from_le_bytes([report[OFF_GYRO_PITCH], report[OFF_GYRO_PITCH + 1]]);
    let yaw = decode_yaw(report);
    let roll = i16::from_le_bytes([report[OFF_GYRO_ROLL], report[OFF_GYRO_ROLL + 1]]);
    [pitch, yaw, roll]
}

/// Масштабы gyro (°/с за LSB). Заводские значения SDL, подтверждены на железе
/// (Фаза 0: yaw ~71231, pitch ~67000, roll ~1144 full-scale — в пределах погрешности
/// ручных поворотов). Знаки инвертированы как в SDL.
pub const GYRO_SCALE_PITCH_YAW: f32 = 72000.0 / 32768.0;
pub const GYRO_SCALE_ROLL: f32 = 1200.0 / 32768.0;
/// Масштаб accel (g за LSB): ~256 LSB/g, подтверждён на железе (idle Z≈254≈1g).
pub const ACCEL_SCALE: f32 = 1.0 / 256.0;

// Смещения accel.
pub const OFF_ACCEL_X: usize = 11;
pub const OFF_ACCEL_Y: usize = 13;
pub const OFF_ACCEL_Z: usize = 15;

/// Gyro в °/с: [pitch, yaw, roll]. Знаки — как в SDL (инвертированы).
pub fn parse_gyro(report: &[u8]) -> [f32; 3] {
    let [p, y, r] = gyro_raw(report);
    [
        -(p as f32) * GYRO_SCALE_PITCH_YAW,
        -(y as f32) * GYRO_SCALE_PITCH_YAW,
        -(r as f32) * GYRO_SCALE_ROLL,
    ]
}

/// Сырой accel (X, Y, Z), i16.
pub fn accel_raw(report: &[u8]) -> [i16; 3] {
    [
        i16::from_le_bytes([report[OFF_ACCEL_X], report[OFF_ACCEL_X + 1]]),
        i16::from_le_bytes([report[OFF_ACCEL_Y], report[OFF_ACCEL_Y + 1]]),
        i16::from_le_bytes([report[OFF_ACCEL_Z], report[OFF_ACCEL_Z + 1]]),
    ]
}

/// Accel в g: [X, Y, Z].
pub fn parse_accel(report: &[u8]) -> [f32; 3] {
    let [x, y, z] = accel_raw(report);
    [
        x as f32 * ACCEL_SCALE,
        y as f32 * ACCEL_SCALE,
        z as f32 * ACCEL_SCALE,
    ]
}

/// Полный разбор входного репорта V1 в [`DeviceState`].
///
/// `None`, если репорт не входной (длина < 32, id != 0x04 или маркер != 0xFE).
/// Батарея приходит в ответе `0xEC`, не во входном репорте — здесь `None`.
/// `timestamp_ms` проставляет вызывающий (демон).
pub fn parse_input(report: &[u8]) -> Option<DeviceState> {
    if report.len() < 32 || report[0] != REPORT_ID_INPUT || report[1] != INPUT_MARKER {
        return None;
    }
    let mut buttons = parse_buttons(report);
    // Цифровые LT/RT для маппинга: аппаратный бит ставится только при
    // полном нажатии, а аналоговый ход уже даёт порог с середины.
    if report[OFF_LT] >= 128 {
        buttons.insert(Buttons::LT_DIGITAL);
    }
    if report[OFF_RT] >= 128 {
        buttons.insert(Buttons::RT_DIGITAL);
    }
    let hat = parse_hat(report);
    buttons.insert(hat.buttons());
    Some(DeviceState {
        buttons,
        hat,
        lx: remap_stick(report[OFF_LX]),
        ly: remap_stick(report[OFF_LY]),
        rx: remap_stick(report[OFF_RX]),
        ry: remap_stick(report[OFF_RY]),
        lt: report[OFF_LT],
        rt: report[OFF_RT],
        gyro: parse_gyro(report),
        accel: parse_accel(report),
        battery: None,
        timestamp_ms: 0,
    })
}

/// Запрос device info (V1): 12 байт `[05 EC 00…]`.
pub fn device_info_request() -> [u8; 12] {
    let mut p = [0u8; 12];
    p[0] = REPORT_ID_COMMAND;
    p[1] = CMD_DEVICE_INFO;
    p
}

/// Пакет вибрации (V1): `[05 0F left right lt rt]` (0..255).
pub fn rumble_packet(left: u8, right: u8, lt: u8, rt: u8) -> [u8; 6] {
    [REPORT_ID_COMMAND, CMD_RUMBLE, left, right, lt, rt]
}

/// Ответ на device info (поля измерены на Apex 4; для V4P сверяется в Фазе 0).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceInfo {
    /// 85/91/105 = Vader 4 Pro.
    pub device_type: u8,
    pub mac: [u8; 4],
    pub firmware: u16,
    /// Уровень 0..5, 6 = зарядка (НЕ проценты).
    pub battery: u8,
    pub cpu: u8,
    /// 0 = донгл, 1 = провод.
    pub connection: u8,
    pub sensor: u8,
}

/// Репорт является ответом на device info (эхо `0xEC` в байте 15).
///
/// Обычный входной репорт отличается маркером `0xFE` в байте 1, а в ответах
/// на команды его нет — без этой проверки входной репорт, у которого младший
/// байт accel Z (байт 15) случайно равен `0xEC`, принимался за ответ info.
pub fn is_info_response(report: &[u8]) -> bool {
    report.len() >= 16
        && report[0] == REPORT_ID_INPUT
        && report[1] != INPUT_MARKER
        && report[15] == CMD_DEVICE_INFO
}

/// Разбирает ответ device info. Preconditions: [`is_info_response`].
pub fn parse_device_info(report: &[u8]) -> DeviceInfo {
    DeviceInfo {
        device_type: report[3],
        mac: [report[5], report[6], report[7], report[8]],
        firmware: u16::from_le_bytes([report[9], report[10]]),
        battery: report[11],
        cpu: report[12],
        connection: report[13],
        sensor: report[14],
    }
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

    // Значения сняты с реального Vader 4 Pro (Фаза 0, интерактивный тест).
    #[test]
    fn buttons_confirmed_map() {
        let cases: [(usize, u8, Buttons); 19] = [
            (7, 0x01, Buttons::C),
            (7, 0x02, Buttons::Z),
            (7, 0x04, Buttons::M1),
            (7, 0x08, Buttons::M2),
            (7, 0x10, Buttons::M3),
            (7, 0x20, Buttons::M4),
            (8, 0x08, Buttons::GUIDE),
            (9, 0x10, Buttons::A),
            (9, 0x20, Buttons::B),
            (9, 0x40, Buttons::BACK),
            (9, 0x80, Buttons::X),
            (10, 0x01, Buttons::Y),
            (10, 0x02, Buttons::START),
            (10, 0x04, Buttons::LB),
            (10, 0x08, Buttons::RB),
            (10, 0x10, Buttons::LT_DIGITAL),
            (10, 0x20, Buttons::RT_DIGITAL),
            (10, 0x40, Buttons::LS),
            (10, 0x80, Buttons::RS),
        ];
        for (off, mask, flag) in cases {
            let mut r = [0u8; 32];
            r[off] = mask;
            assert_eq!(parse_buttons(&r), flag, "byte {off} mask {mask:02x}");
        }
    }

    #[test]
    fn hat_confirmed() {
        let mut r = [0u8; 32];
        for (n, expected) in [
            (1, Hat::Up),
            (2, Hat::Right),
            (4, Hat::Down),
            (8, Hat::Left),
        ] {
            r[9] = n;
            assert_eq!(parse_hat(&r), expected);
        }
    }

    #[test]
    fn device_info_parse() {
        let mut r = [0u8; 32];
        r[0] = REPORT_ID_INPUT;
        r[15] = CMD_DEVICE_INFO;
        r[3] = 85;
        r[9] = 0x34;
        r[10] = 0x12;
        r[11] = 3;
        r[13] = 0;
        assert!(is_info_response(&r));
        let info = parse_device_info(&r);
        assert_eq!(info.device_type, 85);
        assert_eq!(info.firmware, 0x1234);
        assert_eq!(info.battery, 3);
        assert_eq!(info.connection, 0);
    }

    #[test]
    fn info_response_rejects_input_report() {
        // Входной репорт: маркер 0xFE в байте 1, а байт 15 (младший байт accel Z)
        // случайно равен 0xEC — это НЕ ответ на device info.
        let mut r = [0u8; 32];
        r[0] = REPORT_ID_INPUT;
        r[1] = INPUT_MARKER;
        r[15] = CMD_DEVICE_INFO;
        assert!(!is_info_response(&r));
        // Тот же репорт без маркера 0xFE — настоящий ответ info.
        r[1] = 0x00;
        assert!(is_info_response(&r));
    }

    #[test]
    fn packets() {
        assert_eq!(device_info_request()[0..2], [0x05, 0xEC]);
        assert_eq!(rumble_packet(1, 2, 3, 4), [0x05, 0x0F, 1, 2, 3, 4]);
    }

    #[test]
    fn gyro_scale() {
        let mut r = [0u8; 32];
        r[26] = 0xE8;
        r[27] = 0x03; // pitch raw = 1000
        let g = parse_gyro(&r);
        assert!((g[0] + 1000.0 * GYRO_SCALE_PITCH_YAW).abs() < 0.01);
        assert_eq!(g[1], 0.0);
    }

    #[test]
    fn accel_scale() {
        let mut r = [0u8; 32];
        r[15] = 0x00;
        r[16] = 0x01; // Z raw = 256
        let a = parse_accel(&r);
        assert!((a[2] - 1.0).abs() < 1e-6);
    }

    #[test]
    fn parse_input_idle_fixture() {
        let data = include_str!("../tests/fixtures/vader4pro_idle.txt");
        let line = data.lines().next().unwrap();
        let bytes: Vec<u8> = line
            .split_whitespace()
            .map(|h| u8::from_str_radix(h, 16).unwrap())
            .collect();
        let s = parse_input(&bytes).unwrap();
        assert!(s.buttons.is_empty());
        assert_eq!(s.hat, Hat::Center);
        assert_eq!(s.lx, -129);
        assert_eq!(s.lt, 0);
        assert!((s.accel[2] - 1.0).abs() < 0.1);
    }

    #[test]
    fn parse_input_rejects_non_input() {
        assert!(parse_input(&[0u8; 32]).is_none());
        assert!(parse_input(&[0x04, 0xFE]).is_none());
    }

    #[test]
    fn parse_input_button_and_stick() {
        let mut r = [0u8; 32];
        r[0] = REPORT_ID_INPUT;
        r[1] = INPUT_MARKER;
        r[7] = BIT_M1;
        r[OFF_LX] = 0xFF;
        let s = parse_input(&r).unwrap();
        assert_eq!(s.buttons, Buttons::M1);
        assert_eq!(s.lx, 32767);
    }
}
