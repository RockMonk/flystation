//! Nintendo Switch Pro Controller protocol (057e:2009) over USB HID.
//! Pure logic with no I/O: handshake, subcommands, report parsing,
//! stick calibration, IMU, and HD-rumble. The hidraw transport lives in the daemon.
//! A/B/X/Y buttons are mapped by position, as in SDL: physical
//! B (down) → Buttons::A, A (right) → B, Y (left) → X, X (up) → Y.

use crate::state::{Buttons, DeviceState, Hat};

pub const SWITCH_PRO_VID: u16 = 0x057e;
pub const SWITCH_PRO_PID: u16 = 0x2009;

pub fn is_switch_pro(vid: u16, pid: u16) -> bool {
    vid == SWITCH_PRO_VID && pid == SWITCH_PRO_PID
}

pub const REPORT_STANDARD: u8 = 0x30;
pub const REPORT_SUBCOMMAND_REPLY: u8 = 0x21;
pub const REPORT_SIMPLE: u8 = 0x3f;
pub const REPORT_OUTPUT_SUBCOMMAND: u8 = 0x01;
pub const REPORT_OUTPUT_RUMBLE: u8 = 0x10;
pub const REPORT_USB_COMMAND: u8 = 0x80;
pub const REPORT_USB_REPLY: u8 = 0x81;

pub mod subcommand {
    pub const DEVICE_INFO: u8 = 0x02;
    pub const SET_REPORT_MODE: u8 = 0x03;
    pub const SPI_READ: u8 = 0x10;
    pub const SPI_WRITE: u8 = 0x11;
    pub const SET_PLAYER_LIGHTS: u8 = 0x30;
    pub const SET_HOME_LIGHT: u8 = 0x38;
    pub const ENABLE_IMU: u8 = 0x40;
    pub const SET_IMU_SENSITIVITY: u8 = 0x41;
    pub const ENABLE_VIBRATION: u8 = 0x48;
    pub const GET_VOLTAGE: u8 = 0x50;
}

pub mod usb_command {
    pub const HANDSHAKE: u8 = 0x01;
    pub const BAUD_RATE_3M: u8 = 0x02;
    pub const DISABLE_TIMEOUT: u8 = 0x04;
    pub const ENABLE_TIMEOUT: u8 = 0x05;
}

/// SPI addresses of the stick calibrations (9 bytes each).
pub const SPI_LEFT_STICK_FACTORY_CAL: u32 = 0x603d;
pub const SPI_RIGHT_STICK_FACTORY_CAL: u32 = 0x6046;
pub const SPI_LEFT_STICK_USER_CAL: u32 = 0x8012;
pub const SPI_RIGHT_STICK_USER_CAL: u32 = 0x801d;
pub const SPI_IMU_FACTORY_CAL: u32 = 0x6020;

/// USB initialization before subcommands: handshake, 3 Mbit/s baud rate,
/// repeated handshake at the new rate, disabling the USB timeout.
/// The device answers each command with a 0x81 report.
pub fn usb_init_sequence() -> [[u8; 2]; 4] {
    [
        [REPORT_USB_COMMAND, usb_command::HANDSHAKE],
        [REPORT_USB_COMMAND, usb_command::BAUD_RATE_3M],
        [REPORT_USB_COMMAND, usb_command::HANDSHAKE],
        [REPORT_USB_COMMAND, usb_command::DISABLE_TIMEOUT],
    ]
}

/// Calibration of one stick: center and travel below/above center per axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StickCalibration {
    pub center: [u16; 2],
    pub below: [u16; 2],
    pub above: [u16; 2],
}

impl Default for StickCalibration {
    fn default() -> Self {
        Self {
            center: [2048, 2048],
            below: [1400, 1400],
            above: [1400, 1400],
        }
    }
}

fn decode_12bit(data: &[u8]) -> Option<[u16; 6]> {
    if data.len() < 9 {
        return None;
    }
    let mut out = [0u16; 6];
    for i in 0..3 {
        let b = &data[i * 3..i * 3 + 3];
        out[i * 2] = u16::from(b[0]) | ((u16::from(b[1]) & 0x0f) << 8);
        out[i * 2 + 1] = (u16::from(b[1]) >> 4) | (u16::from(b[2]) << 4);
    }
    Some(out)
}

fn valid_calibration(cal: StickCalibration) -> Option<StickCalibration> {
    if cal.below.contains(&0) || cal.above.contains(&0) {
        None
    } else {
        Some(cal)
    }
}

/// Factory/user calibration of the left stick from SPI:
/// value order — travel above center, center, travel below center.
pub fn parse_left_stick_calibration(data: &[u8]) -> Option<StickCalibration> {
    let v = decode_12bit(data)?;
    valid_calibration(StickCalibration {
        above: [v[0], v[1]],
        center: [v[2], v[3]],
        below: [v[4], v[5]],
    })
}

/// Right stick calibration: order — center, travel below, travel above.
pub fn parse_right_stick_calibration(data: &[u8]) -> Option<StickCalibration> {
    let v = decode_12bit(data)?;
    valid_calibration(StickCalibration {
        center: [v[0], v[1]],
        below: [v[2], v[3]],
        above: [v[4], v[5]],
    })
}

fn normalize_axis(raw: u16, center: u16, below: u16, above: u16) -> i16 {
    let delta = i32::from(raw) - i32::from(center);
    let extent = if delta >= 0 { above } else { below };
    if extent == 0 {
        return 0;
    }
    (delta.saturating_mul(32767) / i32::from(extent)).clamp(-32768, 32767) as i16
}

/// Raw 12-bit stick to i16. The Y axis is inverted: on Switch, up means
/// increasing raw value; in DeviceState down is positive, as in evdev.
pub fn normalize_stick(raw: (u16, u16), cal: &StickCalibration) -> (i16, i16) {
    let x = normalize_axis(raw.0, cal.center[0], cal.below[0], cal.above[0]);
    let y = normalize_axis(raw.1, cal.center[1], cal.below[1], cal.above[1]);
    (x, y.saturating_neg())
}

fn stick_raw(data: &[u8]) -> (u16, u16) {
    let b0 = u16::from(data.first().copied().unwrap_or(0));
    let b1 = u16::from(data.get(1).copied().unwrap_or(0));
    let b2 = u16::from(data.get(2).copied().unwrap_or(0));
    let x = b0 | ((b1 & 0x0f) << 8);
    let y = (b1 >> 4) | (b2 << 4);
    (x, y)
}

/// Accelerometer scale, g per LSB (+-8 g range).
pub const ACCEL_SCALE: f32 = 1.0 / 4096.0;
/// Gyroscope scale, deg/s per LSB (+-2000 deg/s range).
pub const GYRO_SCALE: f32 = 2000.0 / 32768.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImuSample {
    pub accel: [f32; 3],
    pub gyro: [f32; 3],
}

fn i16_le(data: &[u8], offset: usize) -> i16 {
    i16::from_le_bytes([
        data.get(offset).copied().unwrap_or(0),
        data.get(offset + 1).copied().unwrap_or(0),
    ])
}

/// The three IMU samples of a standard 0x30 report (bytes 13..49):
/// each has accel XYZ and gyro XYZ, i16 little-endian.
pub fn parse_imu_samples(report: &[u8]) -> Option<[ImuSample; 3]> {
    if report.len() < 49 || report[0] != REPORT_STANDARD {
        return None;
    }
    let mut samples = [ImuSample {
        accel: [0.0; 3],
        gyro: [0.0; 3],
    }; 3];
    for (i, sample) in samples.iter_mut().enumerate() {
        let base = 13 + i * 12;
        for axis in 0..3 {
            sample.accel[axis] = f32::from(i16_le(report, base + axis * 2)) * ACCEL_SCALE;
            sample.gyro[axis] = f32::from(i16_le(report, base + 6 + axis * 2)) * GYRO_SCALE;
        }
    }
    Some(samples)
}

/// Converts Switch IMU to the DeviceState convention. Raw report axes:
/// X — back, Y — left, Z — down (confirmed by a live test on
/// 2026-12-09 with a Vader 4 Pro in Switch Pro mode: pitch went into the
/// horizontal mouse channel, roll into the vertical one, yaw did not reach
/// the mouse). DeviceState: gyro — [pitch, yaw, roll] (pitch down +,
/// yaw right +, roll right +), accel — [right, forward, up].
/// Result: pitch=Y, yaw=-Z, roll=-X; the yaw sign was refined by a repeated live
/// test on 2026-12-09 — left/right turn had been swapped.
fn remap_imu(sample: ImuSample) -> ([f32; 3], [f32; 3]) {
    let [ax, ay, az] = sample.accel;
    let [gx, gy, gz] = sample.gyro;
    ([-ay, -ax, -az], [gy, -gz, -gx])
}

fn battery_level(report: &[u8]) -> Option<u8> {
    let level = report.get(2).copied().unwrap_or(0) >> 4;
    if level % 2 == 1 {
        // Odd level means charging; DeviceState convention: 6.
        return Some(6);
    }
    Some(((u16::from(level) * 5 + 4) / 8).min(5) as u8)
}

/// Parse a standard 0x30 report with default calibration.
pub fn parse_input(report: &[u8]) -> Option<DeviceState> {
    parse_input_calibrated(
        report,
        &StickCalibration::default(),
        &StickCalibration::default(),
    )
}

/// Parse a 0x30 report: buttons, D-pad, sticks, digital
/// ZL/ZR triggers, battery, and the latest IMU sample.
/// Audit 2026-12-10: a report shorter than the standard 49 bytes is rejected
/// entirely (previously accepted with silently zeroed IMU at 12..49).
pub fn parse_input_calibrated(
    report: &[u8],
    left_cal: &StickCalibration,
    right_cal: &StickCalibration,
) -> Option<DeviceState> {
    if report.len() < 49 || report[0] != REPORT_STANDARD {
        return None;
    }
    let (right, shared, left) = (report[3], report[4], report[5]);
    let mut buttons = Buttons::empty();
    let mut set = |byte: u8, mask: u8, flag: Buttons| {
        if byte & mask != 0 {
            buttons |= flag;
        }
    };
    // Right block: Y X B A, R, ZR. Positional mapping, see the module header.
    set(right, 0x01, Buttons::X);
    set(right, 0x02, Buttons::Y);
    set(right, 0x04, Buttons::A);
    set(right, 0x08, Buttons::B);
    set(right, 0x40, Buttons::RB);
    set(right, 0x80, Buttons::RT_DIGITAL);
    // Shared block: Minus, Plus, stick clicks, Home, Capture.
    set(shared, 0x01, Buttons::BACK);
    set(shared, 0x02, Buttons::START);
    set(shared, 0x04, Buttons::RS);
    set(shared, 0x08, Buttons::LS);
    set(shared, 0x10, Buttons::GUIDE);
    set(shared, 0x20, Buttons::CAPTURE);
    // Left block: D-pad, L, ZL.
    set(left, 0x40, Buttons::LB);
    set(left, 0x80, Buttons::LT_DIGITAL);
    let hat_x = i32::from(left & 0x04 != 0) - i32::from(left & 0x08 != 0);
    let hat_y = i32::from(left & 0x01 != 0) - i32::from(left & 0x02 != 0);
    let hat = match (hat_x, hat_y) {
        (0, -1) => Hat::Up,
        (1, -1) => Hat::UpRight,
        (1, 0) => Hat::Right,
        (1, 1) => Hat::DownRight,
        (0, 1) => Hat::Down,
        (-1, 1) => Hat::DownLeft,
        (-1, 0) => Hat::Left,
        (-1, -1) => Hat::UpLeft,
        _ => Hat::Center,
    };
    buttons |= hat.buttons();
    let (lx, ly) = normalize_stick(stick_raw(&report[6..9]), left_cal);
    let (rx, ry) = normalize_stick(stick_raw(&report[9..12]), right_cal);
    // Take only the last (freshest) of the three samples — like SDL:
    // averaging would add filtering/latency to the gyro→mouse path,
    // and the 60 Hz angle integrators get a sample every ~16 ms.
    let (accel, gyro) = parse_imu_samples(report)
        .map(|samples| remap_imu(samples[2]))
        .unwrap_or(([0.0; 3], [0.0; 3]));
    Some(DeviceState {
        buttons,
        hat,
        lx,
        ly,
        rx,
        ry,
        lt: if buttons.contains(Buttons::LT_DIGITAL) {
            255
        } else {
            0
        },
        rt: if buttons.contains(Buttons::RT_DIGITAL) {
            255
        } else {
            0
        },
        gyro,
        accel,
        battery: battery_level(report),
        timestamp_ms: 0,
    })
}

/// Subcommand reply, report 0x21: ACK in byte 13, subcommand echo
/// in byte 14, reply data from byte 15.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SubcommandReply<'a> {
    pub ack: u8,
    pub subcommand: u8,
    pub data: &'a [u8],
}

impl SubcommandReply<'_> {
    pub fn is_success(&self) -> bool {
        self.ack & 0x80 != 0
    }
}

pub fn parse_subcommand_reply(report: &[u8]) -> Option<SubcommandReply<'_>> {
    if report.len() < 15 || report[0] != REPORT_SUBCOMMAND_REPLY {
        return None;
    }
    Some(SubcommandReply {
        ack: report[13],
        subcommand: report[14],
        data: &report[15..],
    })
}

/// SPI read reply: u32 LE address, length, then data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpiReadReply<'a> {
    pub address: u32,
    pub data: &'a [u8],
}

pub fn parse_spi_read_reply<'a>(reply: &SubcommandReply<'a>) -> Option<SpiReadReply<'a>> {
    if reply.subcommand != subcommand::SPI_READ || reply.data.len() < 5 {
        return None;
    }
    let address = u32::from_le_bytes(reply.data[0..4].try_into().ok()?);
    let len = usize::from(reply.data[4]);
    let data = reply.data.get(5..5 + len)?;
    Some(SpiReadReply { address, data })
}

/// Neutral HD-rumble data for one side (motor off).
pub const NEUTRAL_RUMBLE_SIDE: [u8; 4] = [0x00, 0x01, 0x40, 0x40];

fn encode_rumble_side(amplitude: u16) -> [u8; 4] {
    if amplitude == 0 {
        return NEUTRAL_RUMBLE_SIDE;
    }
    // HD-rumble amplitude is encoded logarithmically in 0..=63;
    // frequencies are left neutral. Needs hardware verification.
    let amp = f32::from(amplitude) / 65535.0;
    let encoded = (63.0 + 16.0 * amp.log2()).clamp(1.0, 63.0) as u8;
    [0x00, (encoded << 1) | 0x01, 0x40, 0x40 | encoded]
}

/// HD-rumble data for both sides from left/right motor amplitudes.
pub fn rumble_data(left: u16, right: u16) -> [u8; 8] {
    let l = encode_rumble_side(left);
    let r = encode_rumble_side(right);
    [l[0], l[1], l[2], l[3], r[0], r[1], r[2], r[3]]
}

/// Output report 0x10: rumble only.
pub fn rumble_packet(counter: u8, left: u16, right: u16) -> [u8; 10] {
    let data = rumble_data(left, right);
    [
        REPORT_OUTPUT_RUMBLE,
        counter,
        data[0],
        data[1],
        data[2],
        data[3],
        data[4],
        data[5],
        data[6],
        data[7],
    ]
}

/// Output report 0x01: rumble plus a subcommand with arguments,
/// zero-padded to 49 bytes.
pub fn subcommand_packet(counter: u8, rumble: [u8; 8], subcommand_id: u8, args: &[u8]) -> Vec<u8> {
    let mut packet = vec![0u8; 49];
    packet[0] = REPORT_OUTPUT_SUBCOMMAND;
    packet[1] = counter;
    packet[2..10].copy_from_slice(&rumble);
    packet[10] = subcommand_id;
    let args_len = args.len().min(49 - 11);
    packet[11..11 + args_len].copy_from_slice(&args[..args_len]);
    packet
}

fn neutral_subcommand(counter: u8, subcommand_id: u8, args: &[u8]) -> Vec<u8> {
    subcommand_packet(counter, rumble_data(0, 0), subcommand_id, args)
}

pub fn device_info_packet(counter: u8) -> Vec<u8> {
    neutral_subcommand(counter, subcommand::DEVICE_INFO, &[])
}

/// Input report mode: 0x30 — standard full report with IMU.
pub fn set_report_mode_packet(counter: u8, mode: u8) -> Vec<u8> {
    neutral_subcommand(counter, subcommand::SET_REPORT_MODE, &[mode])
}

pub fn enable_imu_packet(counter: u8, enabled: bool) -> Vec<u8> {
    neutral_subcommand(counter, subcommand::ENABLE_IMU, &[u8::from(enabled)])
}

pub fn enable_vibration_packet(counter: u8, enabled: bool) -> Vec<u8> {
    neutral_subcommand(counter, subcommand::ENABLE_VIBRATION, &[u8::from(enabled)])
}

/// Player LED mask, low 4 bits.
pub fn set_player_lights_packet(counter: u8, mask: u8) -> Vec<u8> {
    neutral_subcommand(counter, subcommand::SET_PLAYER_LIGHTS, &[mask & 0x0f])
}

/// SPI flash read: u32 LE address and length (at most 0x1d at a time).
pub fn spi_read_packet(counter: u8, address: u32, len: u8) -> Vec<u8> {
    let mut args = [0u8; 5];
    args[0..4].copy_from_slice(&address.to_le_bytes());
    args[4] = len.min(0x1d);
    neutral_subcommand(counter, subcommand::SPI_READ, &args)
}

fn pack_stick(x: i16, y: i16) -> [u8; 3] {
    // Inverse of normalize_stick with default calibration:
    // center 2048, travel 1400, raw Y increases upward.
    let raw_x = (2048.0 + f32::from(x) / 32767.0 * 1400.0)
        .round()
        .clamp(0.0, 4095.0) as u16;
    let raw_y = (2048.0 - f32::from(y) / 32767.0 * 1400.0)
        .round()
        .clamp(0.0, 4095.0) as u16;
    [
        (raw_x & 0xff) as u8,
        ((raw_x >> 8) & 0x0f) as u8 | (((raw_y & 0x0f) as u8) << 4),
        (raw_y >> 4) as u8,
    ]
}

fn button_bytes(state: &DeviceState) -> (u8, u8, u8) {
    let b = state.buttons;
    let mut right = 0u8;
    let mut shared = 0u8;
    let mut left = 0u8;
    // Positional mapping, the inverse of parse_input_calibrated.
    if b.contains(Buttons::X) {
        right |= 0x01;
    }
    if b.contains(Buttons::Y) {
        right |= 0x02;
    }
    if b.contains(Buttons::A) {
        right |= 0x04;
    }
    if b.contains(Buttons::B) {
        right |= 0x08;
    }
    if b.contains(Buttons::RB) {
        right |= 0x40;
    }
    if b.contains(Buttons::RT_DIGITAL) || state.rt >= 128 {
        right |= 0x80;
    }
    if b.contains(Buttons::BACK) {
        shared |= 0x01;
    }
    if b.contains(Buttons::START) {
        shared |= 0x02;
    }
    if b.contains(Buttons::RS) {
        shared |= 0x04;
    }
    if b.contains(Buttons::LS) {
        shared |= 0x08;
    }
    if b.contains(Buttons::GUIDE) {
        shared |= 0x10;
    }
    if b.contains(Buttons::CAPTURE) {
        shared |= 0x20;
    }
    let hat = Hat::from_buttons(b);
    let (hx, hy) = hat.xy();
    if hy < 0 {
        left |= 0x02;
    }
    if hy > 0 {
        left |= 0x01;
    }
    if hx < 0 {
        left |= 0x08;
    }
    if hx > 0 {
        left |= 0x04;
    }
    if b.contains(Buttons::LB) {
        left |= 0x40;
    }
    if b.contains(Buttons::LT_DIGITAL) || state.lt >= 128 {
        left |= 0x80;
    }
    (right, shared, left)
}

/// Standard 0x30 input report of a virtual Switch Pro built from
/// normalized state: positional buttons, 12-bit sticks,
/// digital ZL/ZR, three IMU samples. The inverse of parse_input.
pub fn build_standard_report(state: &DeviceState, timer: u8) -> [u8; 49] {
    let mut report = [0u8; 49];
    report[0] = REPORT_STANDARD;
    report[1] = timer;
    report[2] = 0x80; // battery: full charge
    let (right, shared, left) = button_bytes(state);
    report[3] = right;
    report[4] = shared;
    report[5] = left;
    report[6..9].copy_from_slice(&pack_stick(state.lx, state.ly));
    report[9..12].copy_from_slice(&pack_stick(state.rx, state.ry));
    // Inverse remap_imu: raw accel = [-fwd, -right, -up],
    // raw gyro = [-roll, pitch, -yaw].
    let raw_accel = [-state.accel[1], -state.accel[0], -state.accel[2]];
    let raw_gyro = [-state.gyro[2], state.gyro[0], -state.gyro[1]];
    for i in 0..3 {
        let base = 13 + i * 12;
        for axis in 0..3 {
            let a = (raw_accel[axis] / ACCEL_SCALE)
                .round()
                .clamp(-32768.0, 32767.0) as i16;
            let g = (raw_gyro[axis] / GYRO_SCALE)
                .round()
                .clamp(-32768.0, 32767.0) as i16;
            report[base + axis * 2..base + axis * 2 + 2].copy_from_slice(&a.to_le_bytes());
            report[base + 6 + axis * 2..base + 8 + axis * 2].copy_from_slice(&g.to_le_bytes());
        }
    }
    report
}

/// Virtual pad's reply to a host subcommand (report 0x21):
/// current buttons/sticks, ACK, and reply data.
pub fn build_subcommand_reply(
    state: &DeviceState,
    timer: u8,
    ack: u8,
    subcommand_id: u8,
    data: &[u8],
) -> [u8; 49] {
    let mut report = build_standard_report(state, timer);
    report[0] = REPORT_SUBCOMMAND_REPLY;
    report[13] = ack;
    report[14] = subcommand_id;
    let len = data.len().min(49 - 15);
    report[15..15 + len].copy_from_slice(&data[..len]);
    report
}

fn decode_rumble_side(side: &[u8]) -> u16 {
    if side.len() < 4 {
        return 0;
    }
    let encoded = side[3] & 0x3f;
    if encoded == 0 {
        return 0;
    }
    let amp = ((f32::from(encoded) - 63.0) / 16.0).exp2();
    (amp * 65535.0).round().clamp(0.0, 65535.0) as u16
}

/// Left/right motor amplitudes from a host output report
/// (0x10 — rumble only, 0x01 — rumble + subcommand).
pub fn parse_output_rumble(report: &[u8]) -> Option<(u16, u16)> {
    if report.len() < 10
        || (report[0] != REPORT_OUTPUT_RUMBLE && report[0] != REPORT_OUTPUT_SUBCOMMAND)
    {
        return None;
    }
    Some((
        decode_rumble_side(&report[2..6]),
        decode_rumble_side(&report[6..10]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn idle_report() -> [u8; 49] {
        let mut report = [0u8; 49];
        report[0] = REPORT_STANDARD;
        report[2] = 0x80;
        // Sticks centered at 2048: packed 12-bit values.
        report[6..9].copy_from_slice(&[0x00, 0x08, 0x80]);
        report[9..12].copy_from_slice(&[0x00, 0x08, 0x80]);
        report
    }

    #[test]
    fn standard_report_roundtrip() {
        let mut state = DeviceState {
            buttons: Buttons::A | Buttons::CAPTURE | Buttons::DPAD_UP | Buttons::LT_DIGITAL,
            hat: Hat::Up,
            lx: 32767,
            ly: -32767,
            rx: 0,
            ry: 0,
            lt: 255,
            rt: 0,
            gyro: [100.0, -50.0, 25.0],
            accel: [0.0, 0.0, 1.0],
            ..DeviceState::default()
        };
        state.buttons |= state.hat.buttons();
        let report = build_standard_report(&state, 0);
        assert_eq!(report[0], REPORT_STANDARD);
        let parsed = parse_input(&report).expect("round-trip parse");
        assert!(parsed.buttons.contains(Buttons::A));
        assert!(parsed.buttons.contains(Buttons::CAPTURE));
        assert!(parsed.buttons.contains(Buttons::DPAD_UP));
        assert!(parsed.buttons.contains(Buttons::LT_DIGITAL));
        assert_eq!(parsed.hat, Hat::Up);
        assert!(parsed.lx > 30000, "lx={}", parsed.lx);
        assert!(parsed.ly < -30000, "ly={}", parsed.ly);
        assert!(
            (parsed.gyro[0] - 100.0).abs() < 2.0,
            "gyro={:?}",
            parsed.gyro
        );
        assert!(
            (parsed.gyro[1] + 50.0).abs() < 2.0,
            "gyro={:?}",
            parsed.gyro
        );
        assert!(
            (parsed.gyro[2] - 25.0).abs() < 2.0,
            "gyro={:?}",
            parsed.gyro
        );
        // Host output report: rumble is decoded back into amplitudes.
        let out = rumble_packet(0, 30000, 0);
        let (l, r) = parse_output_rumble(&out).expect("rumble parse");
        assert!(l > 10000, "left rumble={l}");
        assert_eq!(r, 0);
    }

    #[test]
    fn identifies_switch_pro() {
        assert!(is_switch_pro(0x057e, 0x2009));
        assert!(!is_switch_pro(0x057e, 0x2006));
        assert!(!is_switch_pro(0x04b4, 0x2412));
    }

    #[test]
    fn usb_init_sequence_is_handshake_baud_handshake_no_timeout() {
        assert_eq!(
            usb_init_sequence(),
            [[0x80, 0x01], [0x80, 0x02], [0x80, 0x01], [0x80, 0x04]]
        );
    }

    #[test]
    fn buttons_map_positionally_and_triggers_are_digital() {
        let mut report = idle_report();
        report[3] = 0x08 | 0x80;
        report[4] = 0x02 | 0x20;
        report[5] = 0x02 | 0x80;
        let state = parse_input(&report).unwrap();
        assert!(state.buttons.contains(Buttons::B));
        assert!(state.buttons.contains(Buttons::RT_DIGITAL));
        assert!(state.buttons.contains(Buttons::START));
        assert!(state.buttons.contains(Buttons::CAPTURE));
        assert!(state.buttons.contains(Buttons::LT_DIGITAL));
        assert!(state.buttons.contains(Buttons::DPAD_UP));
        assert_eq!(state.hat, Hat::Up);
        assert_eq!((state.lt, state.rt), (255, 255));
        assert_eq!((state.lx, state.ly, state.rx, state.ry), (0, 0, 0, 0));
        assert_eq!(state.battery, Some(5));
    }

    #[test]
    fn calibration_orders_differ_for_left_and_right() {
        // 12-bit values: 100, 200, 2048, 2048, 300, 400.
        let data = [100, 0x80, 12, 0, 0x08, 128, 44, 1, 25];
        let left = parse_left_stick_calibration(&data).unwrap();
        assert_eq!(left.above, [100, 200]);
        assert_eq!(left.center, [2048, 2048]);
        assert_eq!(left.below, [300, 400]);
        let right = parse_right_stick_calibration(&data).unwrap();
        assert_eq!(right.center, [100, 200]);
        assert_eq!(right.below, [2048, 2048]);
        assert_eq!(right.above, [300, 400]);
    }

    #[test]
    fn stick_normalization_uses_calibration_and_inverts_y() {
        let cal = StickCalibration::default();
        assert_eq!(normalize_stick((3448, 3448), &cal), (32767, -32767));
        assert_eq!(normalize_stick((648, 648), &cal), (-32767, 32767));
        assert_eq!(normalize_stick((2048, 2048), &cal), (0, 0));
    }

    #[test]
    fn imu_latest_sample_scales_and_remaps_axes() {
        let mut report = idle_report();
        // Third sample starts at byte 37: accel Y = 4096, gyro X = 4096,
        // gyro Y = 16384, gyro Z = 8192. Raw axes X/Y/Z are back/
        // left/down; DeviceState gyro is [pitch, yaw, roll].
        report[39..41].copy_from_slice(&4096i16.to_le_bytes());
        report[43..45].copy_from_slice(&4096i16.to_le_bytes());
        report[45..47].copy_from_slice(&16384i16.to_le_bytes());
        report[47..49].copy_from_slice(&8192i16.to_le_bytes());
        let state = parse_input(&report).unwrap();
        assert!((state.accel[0] + 1.0).abs() < 1e-6);
        assert!((state.gyro[0] - 1000.0).abs() < 1e-3);
        assert!((state.gyro[1] + 500.0).abs() < 1e-3);
        assert!((state.gyro[2] + 250.0).abs() < 1e-3);
    }

    #[test]
    fn subcommand_and_spi_replies_parse() {
        let mut report = [0u8; 49];
        report[0] = REPORT_SUBCOMMAND_REPLY;
        report[13] = 0x90;
        report[14] = subcommand::SPI_READ;
        report[15..19].copy_from_slice(&SPI_LEFT_STICK_FACTORY_CAL.to_le_bytes());
        report[19] = 3;
        report[20..23].copy_from_slice(&[1, 2, 3]);
        let reply = parse_subcommand_reply(&report).unwrap();
        assert!(reply.is_success());
        let spi = parse_spi_read_reply(&reply).unwrap();
        assert_eq!(spi.address, SPI_LEFT_STICK_FACTORY_CAL);
        assert_eq!(spi.data, [1, 2, 3]);
    }

    #[test]
    fn packets_and_rumble_neutral() {
        assert_eq!(rumble_data(0, 0), [0, 1, 0x40, 0x40, 0, 1, 0x40, 0x40]);
        assert_ne!(rumble_data(0xffff, 0)[3], 0x40);
        let packet = set_report_mode_packet(7, REPORT_STANDARD);
        assert_eq!(packet.len(), 49);
        assert_eq!(&packet[0..2], [0x01, 7]);
        assert_eq!(packet[10], subcommand::SET_REPORT_MODE);
        assert_eq!(packet[11], REPORT_STANDARD);
        let spi = spi_read_packet(0, SPI_RIGHT_STICK_FACTORY_CAL, 9);
        assert_eq!(spi[10], subcommand::SPI_READ);
        assert_eq!(&spi[11..15], &SPI_RIGHT_STICK_FACTORY_CAL.to_le_bytes());
        assert_eq!(spi[15], 9);
    }

    #[test]
    fn rejects_non_standard_reports() {
        assert!(parse_input(&[0u8; 49]).is_none());
        assert!(parse_input(&[REPORT_STANDARD; 8]).is_none());
        assert!(parse_subcommand_reply(&idle_report()).is_none());
    }
}
