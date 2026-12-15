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

/// Модель V1-геймпада. Определяется по `DeviceType` в ответе `0xEC`;
/// до ответа на device info вызывающий использует [`V1Model::Vader4Pro`],
/// чтобы поведение не менялось (Vader 4 Pro — единственная проверенная
/// на железе модель).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum V1Model {
    Vader4Pro,
    Apex4,
    Vader3Pro,
    Vader2Pro,
    Vader2,
    /// Неизвестный V1-геймпад: сохраняем прежнюю (Vader 4 Pro) логику,
    /// но не обещаем модель-специфичных возможностей в UI.
    Unknown,
}

impl V1Model {
    /// Модель по байту `DeviceType` ответа device info.
    /// 84 = Apex 4, 80/81 = Vader 3 Pro, 85/91/105 = Vader 4 Pro,
    /// 22 = Vader 2 Pro, 20/21/23 = Vader 2
    /// (SDL `SDL_hidapi_flydigi.c`, flydigictl).
    pub fn from_device_type(device_type: u8) -> Self {
        match device_type {
            84 => Self::Apex4,
            80 | 81 => Self::Vader3Pro,
            85 | 91 | 105 => Self::Vader4Pro,
            22 => Self::Vader2Pro,
            20 | 21 | 23 => Self::Vader2,
            _ => Self::Unknown,
        }
    }

    /// Техническое имя модели для логов/CLI.
    pub fn name(self) -> &'static str {
        match self {
            Self::Vader4Pro => "Vader 4 Pro",
            Self::Apex4 => "Apex 4",
            Self::Vader3Pro => "Vader 3 Pro",
            Self::Vader2Pro => "Vader 2 Pro",
            Self::Vader2 => "Vader 2",
            Self::Unknown => "Unknown Flydigi V1",
        }
    }

    /// Есть ли физические кнопки C/Z (байт 7, биты 0/1).
    /// У Apex 4 их нет; на остальных моделях V1 есть (SDL: `has_cz`
    /// у Vader 2/2 Pro/3/3 Pro/4 Pro).
    pub fn has_cz(self) -> bool {
        !matches!(self, Self::Apex4)
    }

    /// Отдаёт ли модель сенсоры в привычном V4P-формате (gyro по
    /// смещениям 26/18/29 + accel 11..16). У Vader 2 / 2 Pro такого
    /// формата нет: gyro только упакованный ([`V1Model::has_packed_gyro`]),
    /// accel отсутствует; SDL для V2/V2P сенсоры не экспортирует
    /// (`sensors_supported = false`). Остальные V1-модели — отдают всегда.
    pub fn has_sensors(self) -> bool {
        !matches!(self, Self::Vader2Pro | Self::Vader2)
    }

    /// Gyro лежит упакованными 12-битными осями в байтах 4..6
    /// vendor-репорта (см. [`gyro_packed_raw`]), а не по смещениям
    /// V4P (26/18/29 — там у V2 константы), accel нет вовсе (11..16
    /// всегда нули). Подтверждено живыми захватами Vader 2
    /// (DeviceType 20, 2026-12-13): оси активны и в обычном режиме,
    /// и в gyro-mouse; SDL эту упаковку не парсит, поэтому для
    /// V2/V2P `sensors_supported = false`.
    pub fn has_packed_gyro(self) -> bool {
        matches!(self, Self::Vader2Pro | Self::Vader2)
    }

    /// Есть ли отдельный LED-блоб (команды 229/231, как у V4P).
    /// У Vader 2 / 2 Pro его нет (живой пад на 229 молчит): подсветка —
    /// Basic LED в основном конфиге поколения V1 (байты 14..24).
    pub fn has_separate_led_blob(self) -> bool {
        !matches!(self, Self::Vader2Pro | Self::Vader2)
    }

    /// Есть ли отдельная вибрация триггеров. В V1-команде rumble байты
    /// LT/RT есть всегда, но моторы триггеров поддерживает только V4P.
    pub fn has_trigger_rumble(self) -> bool {
        matches!(self, Self::Vader4Pro | Self::Unknown)
    }

    /// Можно ли доверять цифровым битам LT/RT (байт 10, биты 4/5).
    /// На V4P они подтверждены; у Apex 4 это hair-trigger, срабатывающий
    /// при 1–3/255, поэтому биты игнорируются и остаётся аналоговый порог.
    pub fn has_digital_trigger_bits(self) -> bool {
        matches!(self, Self::Vader4Pro | Self::Unknown)
    }

    /// Разрешена ли запись config/LED-блобов. Раскладка Apex 4 и Vader 3 Pro
    /// не проверена на железе — для них только чтение. Vader 2/2 Pro:
    /// полный 520-байтный блоб с read-back проверен на железе LED-патчем
    /// (2026-12-13), раскладка roundtrip-ится побитово — запись разрешена.
    pub fn config_writable(self) -> bool {
        matches!(
            self,
            Self::Vader4Pro | Self::Unknown | Self::Vader2 | Self::Vader2Pro
        )
    }

    /// Accel в g за LSB.
    pub fn accel_scale(self) -> f32 {
        match self {
            Self::Apex4 => 1.0 / 800.0,
            _ => ACCEL_SCALE,
        }
    }

    /// Gyro в °/с за LSB: [pitch, yaw, roll], знаки уже применены.
    /// Для Vader 2 / 2 Pro ([`V1Model::has_packed_gyro`]) — оценка
    /// 2.0 °/с за LSB по обеим упакованным осям (пики ±140 за LSB при
    /// энергичных ручных поворотах ≈ сотни °/с; точная калибровка не
    /// проводилась, чувствительность в профиле настраивается) и roll 0
    /// (третьей оси в упаковке нет). Знаки положительные: ось yaw > 0
    /// двигает курсор вправо, pitch > 0 — вниз, как собственная мышь
    /// пада в gyro-mouse (проверено корреляцией с REL_X/REL_Y, 2026-12-13).
    pub fn gyro_scale(self) -> [f32; 3] {
        match self {
            Self::Apex4 => [12750.0 / 32768.0, 12750.0 / 32768.0, -3500.0 / 32768.0],
            Self::Vader2Pro | Self::Vader2 => [2.0, 2.0, 0.0],
            _ => [
                -GYRO_SCALE_PITCH_YAW,
                -GYRO_SCALE_PITCH_YAW,
                -GYRO_SCALE_ROLL,
            ],
        }
    }
}

use crate::state::{remap_stick, Buttons, DeviceState, Hat};

/// Байт по смещению или 0 за границей: парсеры тотальны на любом входе
/// (аудит 2026-12-10) — короткий репорт даёт нули, а не панику.
fn byte_at(report: &[u8], off: usize) -> u8 {
    report.get(off).copied().unwrap_or(0)
}

fn i16_at(report: &[u8], off: usize) -> i16 {
    i16::from_le_bytes([byte_at(report, off), byte_at(report, off + 1)])
}

/// Разбирает кнопки из 32-байтового репорта (карта подтверждена на V4P).
/// Тотальная функция: отсутствующие байты считаются нулевыми.
pub fn parse_buttons(report: &[u8]) -> Buttons {
    parse_buttons_model(report, V1Model::Vader4Pro)
}

/// Кнопки с учётом модели: у Apex 4 нет C/Z, а цифровые LT/RT (байт 10
/// биты 4/5) — hair-trigger, их нельзя использовать как полное нажатие.
pub fn parse_buttons_model(report: &[u8], model: V1Model) -> Buttons {
    let mut b = Buttons::empty();
    let mut set = |byte: u8, mask: u8, flag: Buttons| {
        if byte & mask != 0 {
            b |= flag;
        }
    };
    let (b7, b8, b9, b10) = (
        byte_at(report, OFF_EXTRA_BUTTONS),
        byte_at(report, OFF_HOME),
        byte_at(report, OFF_FACE_HAT),
        byte_at(report, OFF_SHOULDER),
    );
    if model.has_cz() {
        set(b7, BIT_C, Buttons::C);
        set(b7, BIT_Z, Buttons::Z);
    }
    set(b7, BIT_M1, Buttons::M1);
    set(b7, BIT_M2, Buttons::M2);
    set(b7, BIT_M3, Buttons::M3);
    set(b7, BIT_M4, Buttons::M4);
    set(b8, BIT_HOME, Buttons::GUIDE);
    // Байт 8 бит 0: отдельным FN (см. Buttons::FN), не START.
    set(b8, BIT_PLUS, Buttons::FN);
    set(b9, BIT_A, Buttons::A);
    set(b9, BIT_B, Buttons::B);
    set(b9, BIT_BACK, Buttons::BACK);
    set(b9, BIT_X, Buttons::X);
    set(b10, BIT_Y, Buttons::Y);
    set(b10, BIT_START, Buttons::START);
    set(b10, BIT_LB, Buttons::LB);
    set(b10, BIT_RB, Buttons::RB);
    if model.has_digital_trigger_bits() {
        set(b10, BIT_LT, Buttons::LT_DIGITAL);
        set(b10, BIT_RT, Buttons::RT_DIGITAL);
    }
    set(b10, BIT_LS, Buttons::LS);
    set(b10, BIT_RS, Buttons::RS);
    b
}

/// Hat (D-pad) из младшего ниббла байта 9. Тотальна на коротком входе.
pub fn parse_hat(report: &[u8]) -> Hat {
    Hat::from_nibble(byte_at(report, OFF_FACE_HAT))
}

/// Собирает «разорванный» yaw: low = байт 18, high = байт 20. Тотальна.
pub fn decode_yaw(report: &[u8]) -> i16 {
    i16::from_le_bytes([
        byte_at(report, OFF_GYRO_YAW_LO),
        byte_at(report, OFF_GYRO_YAW_HI),
    ])
}

/// Сырые значения gyro (pitch, yaw, roll), i16 — для измерения масштаба (Фаза 0).
/// Тотальна на коротком входе (недостающие байты — нули).
pub fn gyro_raw(report: &[u8]) -> [i16; 3] {
    let pitch = i16_at(report, OFF_GYRO_PITCH);
    let yaw = decode_yaw(report);
    let roll = i16_at(report, OFF_GYRO_ROLL);
    [pitch, yaw, roll]
}

/// Упакованные оси gyro Vader 2 / 2 Pro из байтов 4..6 vendor-репорта:
/// две 12-битные знаковые величины — yaw в младших битах
/// (`byte4 | (byte5&0x0F)<<8` — та же упаковка, что 12-битная копия yaw
/// у Apex 4) и pitch в старших (`(byte5>>4) | byte6<<4`). Возврат —
/// [pitch, yaw] в тех же единицах, что [`gyro_raw`], но 12-битные.
/// Подтверждено живым захватом (2026-12-13): yaw-фаза двигает только
/// первую ось (корреляция с REL_X мыши пада 1.00), pitch-фаза — только
/// вторую (REL_Y, 1.00); accel-поля 11..16 при этом всегда нули.
/// Тотальна на коротком входе.
pub fn gyro_packed_raw(report: &[u8]) -> [i16; 2] {
    fn s12(v: u16) -> i16 {
        let v = v & 0x0FFF;
        if v & 0x800 != 0 {
            v as i16 - 0x1000
        } else {
            v as i16
        }
    }
    let b4 = byte_at(report, 4) as u16;
    let b5 = byte_at(report, 5) as u16;
    let b6 = byte_at(report, 6) as u16;
    let yaw = s12(b4 | ((b5 & 0x0F) << 8));
    let pitch = s12((b5 >> 4) | (b6 << 4));
    [pitch, yaw]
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
    parse_gyro_model(report, V1Model::Vader4Pro)
}

/// Gyro с масштабом/знаками конкретной модели.
pub fn parse_gyro_model(report: &[u8], model: V1Model) -> [f32; 3] {
    if model.has_packed_gyro() {
        let [p, y] = gyro_packed_raw(report);
        let scale = model.gyro_scale();
        return [p as f32 * scale[0], y as f32 * scale[1], 0.0];
    }
    let [p, y, r] = gyro_raw(report);
    let scale = model.gyro_scale();
    [
        p as f32 * scale[0],
        y as f32 * scale[1],
        r as f32 * scale[2],
    ]
}

/// Сырой accel (X, Y, Z), i16. Тотальна на коротком входе.
pub fn accel_raw(report: &[u8]) -> [i16; 3] {
    [
        i16_at(report, OFF_ACCEL_X),
        i16_at(report, OFF_ACCEL_Y),
        i16_at(report, OFF_ACCEL_Z),
    ]
}

/// Accel в g: [X, Y, Z].
pub fn parse_accel(report: &[u8]) -> [f32; 3] {
    parse_accel_model(report, V1Model::Vader4Pro)
}

/// Accel с масштабом конкретной модели. Оси не переставляются: для Apex 4
/// ориентация осей на железе не проверялась (только масштаб из SDL).
pub fn parse_accel_model(report: &[u8], model: V1Model) -> [f32; 3] {
    let [x, y, z] = accel_raw(report);
    let scale = model.accel_scale();
    [x as f32 * scale, y as f32 * scale, z as f32 * scale]
}

/// Полный разбор входного репорта V1 в [`DeviceState`].
///
/// `None`, если репорт не входной (длина < 32, id != 0x04 или маркер != 0xFE).
/// Батарея приходит в ответе `0xEC`, не во входном репорте — здесь `None`.
/// `timestamp_ms` проставляет вызывающий (демон).
pub fn parse_input(report: &[u8]) -> Option<DeviceState> {
    parse_input_model(report, V1Model::Vader4Pro)
}

/// Полный разбор входного репорта с учётом модели.
pub fn parse_input_model(report: &[u8], model: V1Model) -> Option<DeviceState> {
    if report.len() < 32 || report[0] != REPORT_ID_INPUT || report[1] != INPUT_MARKER {
        return None;
    }
    let mut buttons = parse_buttons_model(report, model);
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
        gyro: parse_gyro_model(report, model),
        accel: parse_accel_model(report, model),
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

/// Пакет вибрации (V1): `[05 0F left right lt rt 00×6]` (0..255).
/// Командный канал V1 — 12-байтные репорты (как device-info и config);
/// SDL шлёт 6 байт, V4P принимает оба варианта (проверено на железе).
/// Нулевой паддинг до полного размера канала — единая конвенция.
/// NB: короткая слабая вибрация Vader 2 при любых силе/длительности —
/// НЕ паддинг и НЕ лимиты моторов: моторы авто-останавливаются, поэтому
/// команду нужно периодически освежать (~50 мс), пока вибрация активна.
/// Подтверждено на железе 2026-12-15: одиночный пакет даёт короткий
/// импульс, освежение — непрерывную сильную вибрацию (6/12 байт оба).
/// Освежение реализовано в V1-сессии демона (rumble_refresh_due).
pub fn rumble_packet(left: u8, right: u8, lt: u8, rt: u8) -> [u8; 12] {
    let mut p = [0u8; 12];
    p[0] = REPORT_ID_COMMAND;
    p[1] = CMD_RUMBLE;
    p[2] = left;
    p[3] = right;
    p[4] = lt;
    p[5] = rt;
    p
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

/// Разбирает ответ device info. Тотальна: короткий вход даёт нули
/// (нормальный путь — [`is_info_response`], но паниковать не будет).
pub fn parse_device_info(report: &[u8]) -> DeviceInfo {
    DeviceInfo {
        device_type: byte_at(report, 3),
        mac: [
            byte_at(report, 5),
            byte_at(report, 6),
            byte_at(report, 7),
            byte_at(report, 8),
        ],
        firmware: i16_at(report, 9) as u16,
        battery: byte_at(report, 11),
        cpu: byte_at(report, 12),
        connection: byte_at(report, 13),
        sensor: byte_at(report, 14),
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
        // Rumble — полный 12-байтный репорт командного канала (Vader 2/2 Pro
        // не разбирает короткий 6-байтный, жалоба владельца 2026-12-13).
        assert_eq!(
            rumble_packet(1, 2, 3, 4),
            [0x05, 0x0F, 1, 2, 3, 4, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(
            rumble_packet(0, 0, 0, 0),
            [0x05, 0x0F, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
        );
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
    fn short_reports_are_total() {
        // Аудит 2026-12-10: публичные парсеры не должны паниковать на
        // коротком/пустом входе (раньше — индексация без проверок).
        assert_eq!(parse_buttons(&[]), Buttons::empty());
        assert_eq!(parse_hat(&[]), Hat::Center);
        assert_eq!(decode_yaw(&[]), 0);
        assert_eq!(gyro_raw(&[0xFF; 4]), [0, 0, 0]);
        assert!(accel_raw(&[]).iter().all(|v| *v == 0));
        assert!(parse_gyro(&[]).iter().all(|v| v.is_finite()));
        assert!(parse_accel(&[1, 2]).iter().all(|v| v.is_finite()));
        let info = parse_device_info(&[]);
        assert_eq!(info.device_type, 0);
        assert_eq!(info.firmware, 0);
    }

    #[test]
    fn plus_bit_maps_to_fn_not_start() {
        // Байт 8 бит 0 не верифицирован как START (START — байт 10):
        // сохраняем отдельным FN, чтобы не жать Start от Fn/gyro-кнопки.
        let mut r = [0u8; 32];
        r[OFF_HOME] = BIT_PLUS;
        let b = parse_buttons(&r);
        assert!(b.contains(Buttons::FN));
        assert!(!b.contains(Buttons::START));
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

    #[test]
    fn v1_model_from_device_type() {
        assert_eq!(V1Model::from_device_type(84), V1Model::Apex4);
        assert_eq!(V1Model::from_device_type(80), V1Model::Vader3Pro);
        assert_eq!(V1Model::from_device_type(81), V1Model::Vader3Pro);
        for t in [85, 91, 105] {
            assert_eq!(V1Model::from_device_type(t), V1Model::Vader4Pro);
        }
        assert_eq!(V1Model::from_device_type(22), V1Model::Vader2Pro);
        for t in [20, 21, 23] {
            assert_eq!(V1Model::from_device_type(t), V1Model::Vader2);
        }
        assert_eq!(V1Model::from_device_type(28), V1Model::Unknown);
        assert_eq!(V1Model::from_device_type(0), V1Model::Unknown);
    }

    #[test]
    fn v1_model_capabilities() {
        // C/Z: нет только у Apex 4.
        assert!(!V1Model::Apex4.has_cz());
        assert!(V1Model::Vader3Pro.has_cz());
        assert!(V1Model::Vader4Pro.has_cz());
        // Триггерная вибрация: только у V4P.
        assert!(!V1Model::Apex4.has_trigger_rumble());
        assert!(!V1Model::Vader3Pro.has_trigger_rumble());
        assert!(V1Model::Vader4Pro.has_trigger_rumble());
        // Запись конфига для новых моделей не разрешена до проверки на железе.
        assert!(!V1Model::Apex4.config_writable());
        assert!(!V1Model::Vader3Pro.config_writable());
        assert!(V1Model::Vader4Pro.config_writable());
        // Vader 2 / 2 Pro: тот же V1-протокол и C/Z, но без триггерных
        // моторов и без сенсоров в обычном режиме (SDL: sensors_supported
        // только при gyro-mouse на самом паде). Запись конфига разрешена:
        // полный блоб с read-back проверен LED-патчем на железе (2026-12-13).
        for m in [V1Model::Vader2Pro, V1Model::Vader2] {
            assert!(m.has_cz(), "{m:?}");
            assert!(!m.has_trigger_rumble(), "{m:?}");
            assert!(!m.has_digital_trigger_bits(), "{m:?}");
            assert!(m.config_writable(), "{m:?}");
            assert!(!m.has_sensors(), "{m:?}");
            assert!(m.has_packed_gyro(), "{m:?}");
            assert!(!m.has_separate_led_blob(), "{m:?}");
        }
        assert!(!V1Model::Vader4Pro.has_packed_gyro());
        assert!(V1Model::Vader4Pro.has_separate_led_blob());
        assert!(V1Model::Vader4Pro.has_sensors());
        assert!(V1Model::Apex4.has_sensors() && V1Model::Vader3Pro.has_sensors());
    }

    #[test]
    fn vader2_packed_gyro_axes_decode_from_bytes_4_to_6() {
        // Упаковка живого захвата: yaw=100 (0x064), pitch=-50 (0xFCE).
        // byte4=yaw.lo, byte5=(pitch.lo<<4)|(yaw.hi), byte6=pitch>>4.
        let mut r = [0u8; 32];
        r[4] = 0x64;
        r[5] = 0xE0;
        r[6] = 0xFC;
        assert_eq!(gyro_packed_raw(&r), [-50, 100]);
        // Модель V2: масштаб 2.0 °/с за LSB, roll отсутствует.
        assert_eq!(parse_gyro_model(&r, V1Model::Vader2), [-100.0, 200.0, 0.0]);
        // Экстремумы 12-битных диапазонов и тотальность на коротком входе.
        let mut r = [0u8; 32];
        r[4] = 0xFF;
        r[5] = 0xFF;
        r[6] = 0xFF;
        assert_eq!(gyro_packed_raw(&r), [-1, -1]);
        assert_eq!(gyro_packed_raw(&[]), [0, 0]);
        assert!(parse_gyro_model(&[0x04], V1Model::Vader2Pro)
            .iter()
            .all(|v| v.is_finite()));
    }

    #[test]
    fn vader2pro_buttons_use_same_v1_map_without_trigger_bits() {
        let mut r = [0u8; 32];
        r[OFF_EXTRA_BUTTONS] = BIT_C | BIT_Z | BIT_M1 | BIT_M4;
        r[OFF_SHOULDER] = BIT_LT | BIT_RT | BIT_LB;
        let b = parse_buttons_model(&r, V1Model::Vader2Pro);
        assert!(b.contains(Buttons::C | Buttons::Z | Buttons::M1 | Buttons::M4 | Buttons::LB));
        // Аппаратные биты триггеров для V2P не используются (как у Apex 4):
        // остаётся только аналоговый порог в parse_input_model.
        assert!(!b.intersects(Buttons::LT_DIGITAL | Buttons::RT_DIGITAL));
    }

    #[test]
    fn apex4_buttons_have_no_cz_and_no_hair_trigger_bits() {
        let mut r = [0u8; 32];
        r[OFF_EXTRA_BUTTONS] = BIT_C | BIT_Z | BIT_M1 | BIT_M2 | BIT_M3 | BIT_M4;
        r[OFF_SHOULDER] = BIT_LT | BIT_RT;
        let b = parse_buttons_model(&r, V1Model::Apex4);
        assert_eq!(b, Buttons::M1 | Buttons::M2 | Buttons::M3 | Buttons::M4);
        // На V3P те же байты дают C/Z и цифровые LT/RT.
        let b = parse_buttons_model(&r, V1Model::Vader3Pro);
        assert!(b.contains(Buttons::C | Buttons::Z));
        assert!(!b.intersects(Buttons::LT_DIGITAL | Buttons::RT_DIGITAL));
        // V4P сохраняет прежнюю карту.
        let b = parse_buttons_model(&r, V1Model::Vader4Pro);
        assert!(b.contains(Buttons::C | Buttons::Z | Buttons::LT_DIGITAL | Buttons::RT_DIGITAL));
    }

    #[test]
    fn apex4_ignores_trigger_bits_but_keeps_analog_threshold() {
        let mut r = [0u8; 32];
        r[0] = REPORT_ID_INPUT;
        r[1] = INPUT_MARKER;
        r[OFF_SHOULDER] = BIT_LT | BIT_RT;
        let s = parse_input_model(&r, V1Model::Apex4).unwrap();
        assert!(!s
            .buttons
            .contains(Buttons::LT_DIGITAL | Buttons::RT_DIGITAL));
        // Аналоговый ход всё равно даёт цифровые LT/RT на пороге 128.
        r[OFF_LT] = 128;
        let s = parse_input_model(&r, V1Model::Apex4).unwrap();
        assert!(s.buttons.contains(Buttons::LT_DIGITAL));
        assert!(!s.buttons.contains(Buttons::RT_DIGITAL));
    }

    #[test]
    fn apex4_sensor_scales() {
        let mut r = [0u8; 32];
        // pitch = 1000, yaw = 1000, roll = 1000.
        r[OFF_GYRO_PITCH] = 0xE8;
        r[OFF_GYRO_PITCH + 1] = 0x03;
        r[OFF_GYRO_YAW_LO] = 0xE8;
        r[OFF_GYRO_YAW_HI] = 0x03;
        r[OFF_GYRO_ROLL] = 0xE8;
        r[OFF_GYRO_ROLL + 1] = 0x03;
        let g = parse_gyro_model(&r, V1Model::Apex4);
        assert!((g[0] - 1000.0 * 12750.0 / 32768.0).abs() < 0.01);
        assert!((g[1] - 1000.0 * 12750.0 / 32768.0).abs() < 0.01);
        assert!((g[2] + 1000.0 * 3500.0 / 32768.0).abs() < 0.01);
        // V4P остаётся с прежними знаками.
        let g = parse_gyro_model(&r, V1Model::Vader4Pro);
        assert!(g[0] < 0.0 && g[1] < 0.0 && g[2] < 0.0);

        let mut a = [0u8; 32];
        a[OFF_ACCEL_Z] = 0x20;
        a[OFF_ACCEL_Z + 1] = 0x03; // 800
        let v = parse_accel_model(&a, V1Model::Apex4);
        assert!((v[2] - 1.0).abs() < 1e-6);
        let v = parse_accel_model(&a, V1Model::Vader3Pro);
        assert!((v[2] - 800.0 / 256.0).abs() < 1e-6);
    }

    #[test]
    fn model_wrappers_match_legacy_v4p_parsing() {
        let mut r = [0u8; 32];
        r[0] = REPORT_ID_INPUT;
        r[1] = INPUT_MARKER;
        r[OFF_EXTRA_BUTTONS] = BIT_C | BIT_M4;
        r[OFF_SHOULDER] = BIT_LT | BIT_LB;
        r[OFF_GYRO_PITCH] = 0x10;
        r[OFF_ACCEL_X] = 0x40;
        let legacy = parse_input(&r).unwrap();
        let explicit = parse_input_model(&r, V1Model::Vader4Pro).unwrap();
        assert_eq!(legacy, explicit);
        assert_eq!(
            parse_buttons(&r),
            parse_buttons_model(&r, V1Model::Vader4Pro)
        );
        assert_eq!(parse_gyro(&r), parse_gyro_model(&r, V1Model::Vader4Pro));
        assert_eq!(parse_accel(&r), parse_accel_model(&r, V1Model::Vader4Pro));
    }
}
