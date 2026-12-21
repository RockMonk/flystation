//! V1 protocol constants (the "old dialect").
//!
//! Button map ✅ confirmed on hardware (Vader 4 Pro, DInput, 2026-12-01):
//! matches SDL `SDL_hidapi_flydigi.c`; the padctl map turned out to be wrong.
//! Gyro scales still need to be measured (Phase 0).

pub const REPORT_ID_INPUT: u8 = 0x04;
pub const INPUT_MARKER: u8 = 0xFE;
pub const REPORT_ID_COMMAND: u8 = 0x05;
pub const CMD_DEVICE_INFO: u8 = 0xEC;
pub const CMD_RUMBLE: u8 = 0x0F;
pub const CMD_DONGLE_VERSION: u8 = 0x11;
/// Phase 5: reading the main config blob (235) and the LED config (229),
/// writing — 234 and 231; the command echo in replies is in byte 15.
pub const CMD_READ_CONFIG: u8 = 235;
pub const CMD_WRITE_CONFIG: u8 = 234;
pub const CMD_READ_LED_CONFIG: u8 = 229;
pub const CMD_WRITE_LED_CONFIG: u8 = 231;

// Offsets in the input report (32 bytes).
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

// Byte 7 bits (extra buttons) — confirmed.
pub const BIT_C: u8 = 0x01;
pub const BIT_Z: u8 = 0x02;
pub const BIT_M1: u8 = 0x04;
pub const BIT_M2: u8 = 0x08;
pub const BIT_M3: u8 = 0x10;
pub const BIT_M4: u8 = 0x20;

// Byte 8 bits — confirmed (Home).
pub const BIT_PLUS: u8 = 0x01;
pub const BIT_HOME: u8 = 0x08;

// Byte 9 bits (face + Back); hat = low nibble — confirmed.
// 0x80 is physical X (SDL_GAMEPAD_BUTTON_WEST), not Y: a live UI test
// showed Y highlighting when X was pressed; cross-checking with SDL_hidapi_flydigi.c
// confirmed the swap.
pub const BIT_A: u8 = 0x10;
pub const BIT_B: u8 = 0x20;
pub const BIT_BACK: u8 = 0x40;
pub const BIT_X: u8 = 0x80;

// Byte 10 bits — confirmed.
pub const BIT_Y: u8 = 0x01;
pub const BIT_START: u8 = 0x02;
pub const BIT_LB: u8 = 0x04;
pub const BIT_RB: u8 = 0x08;
pub const BIT_LT: u8 = 0x10;
pub const BIT_RT: u8 = 0x20;
pub const BIT_LS: u8 = 0x40;
pub const BIT_RS: u8 = 0x80;

/// V1 gamepad model. Determined from `DeviceType` in the `0xEC` reply;
/// until the device info reply arrives the caller uses [`V1Model::Vader4Pro`]
/// so behavior does not change (Vader 4 Pro is the only model verified
/// on hardware).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum V1Model {
    Vader4Pro,
    Apex4,
    Vader3Pro,
    Vader2Pro,
    Vader2,
    /// Unknown V1 gamepad: keep the previous (Vader 4 Pro) logic,
    /// but do not promise model-specific capabilities in the UI.
    Unknown,
}

impl V1Model {
    /// Model from the `DeviceType` byte of the device info reply.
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

    /// Technical model name for logs/CLI.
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

    /// Whether there are physical C/Z buttons (byte 7, bits 0/1).
    /// Apex 4 has none; the other V1 models do (SDL: `has_cz`
    /// for Vader 2/2 Pro/3/3 Pro/4 Pro).
    pub fn has_cz(self) -> bool {
        !matches!(self, Self::Apex4)
    }

    /// Whether the model reports sensors in the usual V4P format (gyro at
    /// offsets 26/18/29 + accel 11..16). Vader 2 / 2 Pro do not have this
    /// format: gyro is packed only ([`V1Model::has_packed_gyro`]),
    /// accel is absent; SDL does not export sensors for V2/V2P
    /// (`sensors_supported = false`). The other V1 models always report them.
    pub fn has_sensors(self) -> bool {
        !matches!(self, Self::Vader2Pro | Self::Vader2)
    }

    /// Gyro is stored as packed 12-bit axes in bytes 4..6 of the vendor
    /// report (see [`gyro_packed_raw`]), not at the V4P offsets
    /// (26/18/29 — those hold constants on V2); accel is absent entirely
    /// (11..16 are always zeros). Confirmed by live Vader 2 captures
    /// (DeviceType 20, 2026-12-13): the axes are active both in normal mode
    /// and in gyro-mouse; SDL does not parse this packing, so for
    /// V2/V2P `sensors_supported = false`.
    pub fn has_packed_gyro(self) -> bool {
        matches!(self, Self::Vader2Pro | Self::Vader2)
    }

    /// Whether there is a separate LED blob (commands 229/231, as on V4P).
    /// Vader 2 / 2 Pro have none (a live pad stays silent on 229): lighting is
    /// Basic LED in the main V1-generation config (bytes 14..24).
    pub fn has_separate_led_blob(self) -> bool {
        !matches!(self, Self::Vader2Pro | Self::Vader2)
    }

    /// Whether there is separate trigger rumble. The V1 rumble command always
    /// has LT/RT bytes, but only V4P supports trigger motors.
    pub fn has_trigger_rumble(self) -> bool {
        matches!(self, Self::Vader4Pro | Self::Unknown)
    }

    /// Whether the digital LT/RT bits can be trusted (byte 10, bits 4/5).
    /// Confirmed on V4P; on Apex 4 they are a hair-trigger that fires
    /// at 1–3/255, so the bits are ignored and only the analog threshold remains.
    pub fn has_digital_trigger_bits(self) -> bool {
        matches!(self, Self::Vader4Pro | Self::Unknown)
    }

    /// Whether writing config/LED blobs is allowed. The Apex 4 and Vader 3 Pro
    /// layouts have not been verified on hardware — read-only for them. Vader 2/2 Pro:
    /// the full 520-byte blob with read-back was verified on hardware by the LED patch
    /// (2026-12-13); the layout roundtrips bit-exactly — writing is allowed.
    pub fn config_writable(self) -> bool {
        matches!(
            self,
            Self::Vader4Pro | Self::Unknown | Self::Vader2 | Self::Vader2Pro
        )
    }

    /// Accel in g per LSB.
    pub fn accel_scale(self) -> f32 {
        match self {
            Self::Apex4 => 1.0 / 800.0,
            _ => ACCEL_SCALE,
        }
    }

    /// Gyro in °/s per LSB: [pitch, yaw, roll], signs already applied.
    /// For Vader 2 / 2 Pro ([`V1Model::has_packed_gyro`]) — an estimate of
    /// 2.0 °/s per LSB on both packed axes (peaks of ±140 LSB during
    /// vigorous manual turns ≈ hundreds of °/s; no precise calibration was
    /// done, sensitivity is adjustable in the profile) and roll 0
    /// (there is no third axis in the packing). Signs are positive: yaw > 0
    /// moves the cursor right, pitch > 0 moves it down, like the pad's own
    /// mouse in gyro-mouse mode (verified by correlation with REL_X/REL_Y, 2026-12-13).
    /// Vader 4 Pro / Unknown use the SAME verified convention (owner live
    /// check 2026-12-21: the historical SDL-inverted signs gave inverted
    /// X/Y; the Switch Pro path of the same pad defines pitch down +,
    /// yaw right +, roll right + — roll aligned to it, not separately
    /// live-checked on V1, `invert_z` remains the escape hatch).
    /// Vader 3 Pro keeps the historical SDL signs until a tester confirms.
    pub fn gyro_scale(self) -> [f32; 3] {
        match self {
            Self::Apex4 => [12750.0 / 32768.0, 12750.0 / 32768.0, -3500.0 / 32768.0],
            Self::Vader2Pro | Self::Vader2 => [2.0, 2.0, 0.0],
            Self::Vader4Pro | Self::Unknown => {
                [GYRO_SCALE_PITCH_YAW, GYRO_SCALE_PITCH_YAW, GYRO_SCALE_ROLL]
            }
            Self::Vader3Pro => [
                -GYRO_SCALE_PITCH_YAW,
                -GYRO_SCALE_PITCH_YAW,
                -GYRO_SCALE_ROLL,
            ],
        }
    }
}

use crate::state::{remap_stick, Buttons, DeviceState, Hat};

/// Byte at an offset, or 0 when out of bounds: the parsers are total on any input
/// (audit 2026-12-10) — a short report yields zeros, not a panic.
fn byte_at(report: &[u8], off: usize) -> u8 {
    report.get(off).copied().unwrap_or(0)
}

fn i16_at(report: &[u8], off: usize) -> i16 {
    i16::from_le_bytes([byte_at(report, off), byte_at(report, off + 1)])
}

/// Parses buttons from a 32-byte report (map confirmed on V4P).
/// Total function: missing bytes are treated as zero.
pub fn parse_buttons(report: &[u8]) -> Buttons {
    parse_buttons_model(report, V1Model::Vader4Pro)
}

/// Model-aware buttons: Apex 4 has no C/Z, and its digital LT/RT (byte 10
/// bits 4/5) are a hair-trigger and must not be used as a full press.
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
    // Byte 8 bit 0: separate FN (see Buttons::FN), not START.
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

/// Hat (D-pad) from the low nibble of byte 9. Total on short input.
pub fn parse_hat(report: &[u8]) -> Hat {
    Hat::from_nibble(byte_at(report, OFF_FACE_HAT))
}

/// Assembles the "split" yaw: low = byte 18, high = byte 20. Total.
pub fn decode_yaw(report: &[u8]) -> i16 {
    i16::from_le_bytes([
        byte_at(report, OFF_GYRO_YAW_LO),
        byte_at(report, OFF_GYRO_YAW_HI),
    ])
}

/// Raw gyro values (pitch, yaw, roll), i16 — for measuring the scale (Phase 0).
/// Total on short input (missing bytes are zeros).
pub fn gyro_raw(report: &[u8]) -> [i16; 3] {
    let pitch = i16_at(report, OFF_GYRO_PITCH);
    let yaw = decode_yaw(report);
    let roll = i16_at(report, OFF_GYRO_ROLL);
    [pitch, yaw, roll]
}

/// Packed gyro axes of Vader 2 / 2 Pro from bytes 4..6 of the vendor report:
/// two 12-bit signed values — yaw in the low bits
/// (`byte4 | (byte5&0x0F)<<8` — the same packing as the 12-bit yaw copy
/// on Apex 4) and pitch in the high bits (`(byte5>>4) | byte6<<4`). Returns
/// [pitch, yaw] in the same units as [`gyro_raw`], but 12-bit.
/// Confirmed by a live capture (2026-12-13): the yaw phase moves only
/// the first axis (correlation with the pad mouse's REL_X is 1.00), the pitch phase only
/// the second (REL_Y, 1.00); the accel fields 11..16 are always zeros meanwhile.
/// Total on short input.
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

/// Gyro scales (°/s per LSB). SDL factory values, confirmed on hardware
/// (Phase 0: yaw ~71231, pitch ~67000, roll ~1144 full-scale — within the error
/// margin of manual turns). Magnitudes only — the signs are per-model in
/// [`V1Model::gyro_scale`] (V4P: hardware-verified convention since 2026-12-21).
pub const GYRO_SCALE_PITCH_YAW: f32 = 72000.0 / 32768.0;
pub const GYRO_SCALE_ROLL: f32 = 1200.0 / 32768.0;
/// Accel scale (g per LSB): ~256 LSB/g, confirmed on hardware (idle Z≈254≈1g).
pub const ACCEL_SCALE: f32 = 1.0 / 256.0;

// Accel offsets.
pub const OFF_ACCEL_X: usize = 11;
pub const OFF_ACCEL_Y: usize = 13;
pub const OFF_ACCEL_Z: usize = 15;

/// Gyro in °/s: [pitch, yaw, roll]. Signs per model — see [`V1Model::gyro_scale`]
/// (V4P: pitch down +, yaw right +, roll right +, verified convention).
pub fn parse_gyro(report: &[u8]) -> [f32; 3] {
    parse_gyro_model(report, V1Model::Vader4Pro)
}

/// Gyro with the scale/signs of a specific model.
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

/// Raw accel (X, Y, Z), i16. Total on short input.
pub fn accel_raw(report: &[u8]) -> [i16; 3] {
    [
        i16_at(report, OFF_ACCEL_X),
        i16_at(report, OFF_ACCEL_Y),
        i16_at(report, OFF_ACCEL_Z),
    ]
}

/// Accel in g: [X, Y, Z].
pub fn parse_accel(report: &[u8]) -> [f32; 3] {
    parse_accel_model(report, V1Model::Vader4Pro)
}

/// Accel with the scale of a specific model. Axes are not reordered: for Apex 4
/// the axis orientation was not verified on hardware (only the scale from SDL).
pub fn parse_accel_model(report: &[u8], model: V1Model) -> [f32; 3] {
    let [x, y, z] = accel_raw(report);
    let scale = model.accel_scale();
    [x as f32 * scale, y as f32 * scale, z as f32 * scale]
}

/// Full parse of a V1 input report into [`DeviceState`].
///
/// `None` if the report is not an input report (length < 32, id != 0x04, or marker != 0xFE).
/// Battery arrives in the `0xEC` reply, not in the input report — `None` here.
/// `timestamp_ms` is set by the caller (the daemon).
pub fn parse_input(report: &[u8]) -> Option<DeviceState> {
    parse_input_model(report, V1Model::Vader4Pro)
}

/// Full parse of an input report, model-aware.
pub fn parse_input_model(report: &[u8], model: V1Model) -> Option<DeviceState> {
    if report.len() < 32 || report[0] != REPORT_ID_INPUT || report[1] != INPUT_MARKER {
        return None;
    }
    let mut buttons = parse_buttons_model(report, model);
    // Digital LT/RT for mapping: the hardware bit is set only on a full
    // press, while the analog travel already crosses the threshold at midpoint.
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

/// Device info request (V1): 12 bytes `[05 EC 00…]`.
pub fn device_info_request() -> [u8; 12] {
    let mut p = [0u8; 12];
    p[0] = REPORT_ID_COMMAND;
    p[1] = CMD_DEVICE_INFO;
    p
}

/// Rumble packet (V1): `[05 0F left right lt rt 00×6]` (0..255).
/// The V1 command channel uses 12-byte reports (like device-info and config);
/// SDL sends 6 bytes, V4P accepts both variants (verified on hardware).
/// Zero-padding to the full channel size is the single convention.
/// NB: the short weak rumble on Vader 2 at any strength/duration is
/// NOT padding and NOT motor limits: the motors auto-stop, so the command
/// must be refreshed periodically (~50 ms) while rumble is active.
/// Confirmed on hardware 2026-12-15: a single packet gives a short
/// pulse, refreshing gives continuous strong rumble (both 6- and 12-byte).
/// Refreshing is implemented in the daemon's V1 session (rumble_refresh_due).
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

/// Device info reply (fields measured on Apex 4; for V4P being cross-checked in Phase 0).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceInfo {
    /// 85/91/105 = Vader 4 Pro.
    pub device_type: u8,
    pub mac: [u8; 4],
    pub firmware: u16,
    /// Level 0..5, 6 = charging (NOT percent).
    pub battery: u8,
    pub cpu: u8,
    /// 0 = dongle, 1 = wired.
    pub connection: u8,
    pub sensor: u8,
}

/// Whether the report is a device info reply (`0xEC` echo in byte 15).
///
/// A regular input report is distinguished by the `0xFE` marker in byte 1, which command
/// replies lack — without this check an input report whose low byte of accel Z
/// (byte 15) happened to equal `0xEC` was mistaken for an info reply.
pub fn is_info_response(report: &[u8]) -> bool {
    report.len() >= 16
        && report[0] == REPORT_ID_INPUT
        && report[1] != INPUT_MARKER
        && report[15] == CMD_DEVICE_INFO
}

/// Parses a device info reply. Total: short input yields zeros
/// (the normal path is [`is_info_response`], but it will not panic).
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

    // Values taken from a real Vader 4 Pro (Phase 0, interactive test).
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
        // Input report: marker 0xFE in byte 1, while byte 15 (low byte of accel Z)
        // happens to equal 0xEC — this is NOT a device info reply.
        let mut r = [0u8; 32];
        r[0] = REPORT_ID_INPUT;
        r[1] = INPUT_MARKER;
        r[15] = CMD_DEVICE_INFO;
        assert!(!is_info_response(&r));
        // The same report without the 0xFE marker is a genuine info reply.
        r[1] = 0x00;
        assert!(is_info_response(&r));
    }

    #[test]
    fn packets() {
        assert_eq!(device_info_request()[0..2], [0x05, 0xEC]);
        // Rumble is a full 12-byte command-channel report (Vader 2/2 Pro
        // does not parse the short 6-byte one, owner complaint 2026-12-13).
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
        // V4P signs aligned with the verified convention (2026-12-21):
        // pitch raw+ → pitch+ (down), not the historical SDL inversion.
        assert!((g[0] - 1000.0 * GYRO_SCALE_PITCH_YAW).abs() < 0.01);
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
        // Audit 2026-12-10: public parsers must not panic on short/empty
        // input (previously — unchecked indexing).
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
        // Byte 8 bit 0 is not verified as START (START is byte 10):
        // keep it as a separate FN so the Fn/gyro button does not press Start.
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
        // C/Z: absent only on Apex 4.
        assert!(!V1Model::Apex4.has_cz());
        assert!(V1Model::Vader3Pro.has_cz());
        assert!(V1Model::Vader4Pro.has_cz());
        // Trigger rumble: V4P only.
        assert!(!V1Model::Apex4.has_trigger_rumble());
        assert!(!V1Model::Vader3Pro.has_trigger_rumble());
        assert!(V1Model::Vader4Pro.has_trigger_rumble());
        // Config writing for new models is not allowed until verified on hardware.
        assert!(!V1Model::Apex4.config_writable());
        assert!(!V1Model::Vader3Pro.config_writable());
        assert!(V1Model::Vader4Pro.config_writable());
        // Vader 2 / 2 Pro: same V1 protocol and C/Z, but no trigger
        // motors and no sensors in normal mode (SDL: sensors_supported
        // only in gyro-mouse on the pad itself). Config writing is allowed:
        // the full blob with read-back was verified by the LED patch on hardware (2026-12-13).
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
        // Packing from a live capture: yaw=100 (0x064), pitch=-50 (0xFCE).
        // byte4=yaw.lo, byte5=(pitch.lo<<4)|(yaw.hi), byte6=pitch>>4.
        let mut r = [0u8; 32];
        r[4] = 0x64;
        r[5] = 0xE0;
        r[6] = 0xFC;
        assert_eq!(gyro_packed_raw(&r), [-50, 100]);
        // V2 model: scale 2.0 °/s per LSB, roll absent.
        assert_eq!(parse_gyro_model(&r, V1Model::Vader2), [-100.0, 200.0, 0.0]);
        // Extremes of the 12-bit ranges and totality on short input.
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
        // Hardware trigger bits are not used for V2P (as on Apex 4):
        // only the analog threshold in parse_input_model remains.
        assert!(!b.intersects(Buttons::LT_DIGITAL | Buttons::RT_DIGITAL));
    }

    #[test]
    fn apex4_buttons_have_no_cz_and_no_hair_trigger_bits() {
        let mut r = [0u8; 32];
        r[OFF_EXTRA_BUTTONS] = BIT_C | BIT_Z | BIT_M1 | BIT_M2 | BIT_M3 | BIT_M4;
        r[OFF_SHOULDER] = BIT_LT | BIT_RT;
        let b = parse_buttons_model(&r, V1Model::Apex4);
        assert_eq!(b, Buttons::M1 | Buttons::M2 | Buttons::M3 | Buttons::M4);
        // On V3P the same bytes give C/Z and digital LT/RT.
        let b = parse_buttons_model(&r, V1Model::Vader3Pro);
        assert!(b.contains(Buttons::C | Buttons::Z));
        assert!(!b.intersects(Buttons::LT_DIGITAL | Buttons::RT_DIGITAL));
        // V4P keeps the previous map.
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
        // Analog travel still yields digital LT/RT at the 128 threshold.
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
        // V4P uses the verified positive convention (owner live check
        // 2026-12-21); Vader 3 Pro keeps the historical SDL signs until verified.
        let g = parse_gyro_model(&r, V1Model::Vader4Pro);
        assert!(g[0] > 0.0 && g[1] > 0.0 && g[2] > 0.0);
        let g = parse_gyro_model(&r, V1Model::Vader3Pro);
        assert!(g[0] < 0.0 && g[1] < 0.0 && g[2] < 0.0);
        let g = parse_gyro_model(&r, V1Model::Unknown);
        assert!(g[0] > 0.0 && g[1] > 0.0 && g[2] > 0.0);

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
