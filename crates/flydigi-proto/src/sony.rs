//! Sony DualShock 4 / DualSense / DualSense Edge via evdev.
//!
//! The raw HID of these controllers is parsed by the kernel (`hid-playstation`,
//! mainline since Linux 5.12): it creates the gamepad, Motion Sensors, and
//! Touchpad evdev nodes, provides calibrated FF_RUMBLE vibration and normal
//! axis ranges. The daemon reads the same evdev events as for an XInput pad,
//! but with different mapping and normalization — this module is pure logic
//! with no I/O, like [`crate::xinput`].
//!
//! Gamepad node (standard evdev layout, NOT the xpad quirk):
//! - BTN_SOUTH=Cross→A, BTN_EAST=Circle→B, BTN_WEST=Square→X,
//!   BTN_NORTH=Triangle→Y; BTN_TL/TL2→LB/LT, BTN_TR/TR2→RB/RT;
//!   BTN_SELECT=Create/Share→BACK, BTN_START=Options→START,
//!   BTN_MODE=PS→GUIDE, BTN_THUMBL/THUMBR→LS/RS;
//! - BTN_TRIGGER_HAPPY1..4 (DualSense Edge only) → M1..M4;
//! - axes ABS_X/Y, ABS_RX/RY — sticks (usually 0..255, center 128),
//!   ABS_Z/RZ — triggers (0..255), ABS_HAT0X/Y — D-pad (-1..1).
//!   Ranges are taken from the device's AbsInfo, not hardcoded.
//!
//! Motion Sensors node: gyro on ABS_RX/RY/RZ in units of 1/1024 °/s,
//! accel on ABS_X/Y/Z in units of 1/8192 g. DeviceState axis order
//! [pitch, yaw, roll]: pitch=RX (tilt forward/back), yaw=RZ (turn),
//! roll=RY. Signs and axis order were not cross-checked on hardware — experimental.
//!
//! Not supported at this stage: touchpad (Touchpad node, click and
//! coordinates), lightbar/LED, battery, DualSense adaptive triggers
//! (the kernel does not export them in mainline), microphone and mute button.

use crate::state::{Buttons, DeviceState, Hat};
use crate::xinput::{EV_ABS, EV_KEY};

pub const SONY_VID: u16 = 0x054c;
pub const DS4_PID: u16 = 0x05c4;
pub const DS4_V2_PID: u16 = 0x09cc;
pub const DS4_DONGLE_PID: u16 = 0x0ba0;
pub const DUALSENSE_PID: u16 = 0x0ce6;
pub const DUALSENSE_EDGE_PID: u16 = 0x0df2;

/// Kind of connected Sony controller by VID/PID (identical on USB and BT).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SonyKind {
    DualShock4,
    DualSense,
    DualSenseEdge,
}

impl SonyKind {
    pub fn from_vid_pid(vid: u16, pid: u16) -> Option<Self> {
        if vid != SONY_VID {
            return None;
        }
        match pid {
            DS4_PID | DS4_V2_PID | DS4_DONGLE_PID => Some(Self::DualShock4),
            DUALSENSE_PID => Some(Self::DualSense),
            DUALSENSE_EDGE_PID => Some(Self::DualSenseEdge),
            _ => None,
        }
    }

    /// Canonical daemon `device_kind` and profile `device` value.
    pub fn connected_kind(self) -> &'static str {
        match self {
            Self::DualShock4 => "dualshock4",
            Self::DualSense => "dualsense",
            Self::DualSenseEdge => "dualsense-edge",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::DualShock4 => "DualShock 4",
            Self::DualSense => "DualSense",
            Self::DualSenseEdge => "DualSense Edge",
        }
    }

    /// Back paddles exist only on the DualSense Edge
    /// (BTN_TRIGGER_HAPPY1..4 → M1..M4).
    pub fn has_back_paddles(self) -> bool {
        matches!(self, Self::DualSenseEdge)
    }
}

/// Known Sony controller by VID/PID.
pub fn sony_kind(vid: u16, pid: u16) -> Option<SonyKind> {
    SonyKind::from_vid_pid(vid, pid)
}

// evdev codes (same as xinput.rs; the Sony layout has its own map here).
pub const BTN_SOUTH: u16 = 304;
pub const BTN_EAST: u16 = 305;
pub const BTN_NORTH: u16 = 307;
pub const BTN_WEST: u16 = 308;
pub const BTN_TL: u16 = 310;
pub const BTN_TR: u16 = 311;
pub const BTN_SELECT: u16 = 314;
pub const BTN_START: u16 = 315;
pub const BTN_MODE: u16 = 316;
pub const BTN_THUMBL: u16 = 317;
pub const BTN_THUMBR: u16 = 318;
pub const BTN_TRIGGER_HAPPY1: u16 = 704;
pub const BTN_TRIGGER_HAPPY2: u16 = 705;
pub const BTN_TRIGGER_HAPPY3: u16 = 706;
pub const BTN_TRIGGER_HAPPY4: u16 = 707;

pub const ABS_X: u16 = 0;
pub const ABS_Y: u16 = 1;
pub const ABS_Z: u16 = 2;
pub const ABS_RX: u16 = 3;
pub const ABS_RY: u16 = 4;
pub const ABS_RZ: u16 = 5;
pub const ABS_HAT0X: u16 = 16;
pub const ABS_HAT0Y: u16 = 17;

/// Axis range from the device's AbsInfo (Sony sticks are usually 0..255).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AxisRange {
    pub min: i32,
    pub max: i32,
}

impl AxisRange {
    pub const fn new(min: i32, max: i32) -> Self {
        Self { min, max }
    }

    fn center_span(self) -> (f32, f32) {
        let center = (self.min as f32 + self.max as f32) / 2.0;
        let half = ((self.max - self.min) as f32 / 2.0).max(1.0);
        (center, half)
    }
}

impl Default for AxisRange {
    fn default() -> Self {
        Self { min: 0, max: 255 }
    }
}

/// Gamepad-node axis ranges from the device's AbsInfo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SonyRanges {
    pub lx: AxisRange,
    pub ly: AxisRange,
    pub rx: AxisRange,
    pub ry: AxisRange,
    pub lt: AxisRange,
    pub rt: AxisRange,
}

/// Stick normalization by the device range to i16 (-32768..32767):
/// the range center is zero, the edges are full deflection.
pub fn normalize_stick(value: i32, range: AxisRange) -> i16 {
    let (center, half) = range.center_span();
    (((value as f32 - center) / half) * 32767.0).clamp(-32768.0, 32767.0) as i16
}

/// Trigger normalization by the device range to 0..255.
pub fn normalize_trigger(value: i32, range: AxisRange) -> u8 {
    let span = (range.max - range.min).max(1);
    (((value - range.min) * 255) / span).clamp(0, 255) as u8
}

/// Accumulated Sony pad state: events from the gamepad node and the
/// Motion Sensors node are folded into a single [`DeviceState`].
#[derive(Debug, Clone)]
pub struct SonyState {
    state: DeviceState,
    hat_x: i32,
    hat_y: i32,
    ranges: SonyRanges,
}

impl Default for SonyState {
    fn default() -> Self {
        Self::new()
    }
}

impl SonyState {
    pub fn new() -> Self {
        Self {
            state: DeviceState::default(),
            hat_x: 0,
            hat_y: 0,
            ranges: SonyRanges::default(),
        }
    }

    pub fn with_ranges(ranges: SonyRanges) -> Self {
        Self {
            ranges,
            ..Self::new()
        }
    }

    pub fn state(&self) -> DeviceState {
        self.state
    }

    fn set_button(&mut self, flag: Buttons, pressed: bool) -> bool {
        // A repeated event for the same button does not wake the engine with an extra frame
        // (audit 2026-12-13, P3-6).
        if self.state.buttons.contains(flag) == pressed {
            return false;
        }
        self.state.buttons.set(flag, pressed);
        true
    }

    /// Apply a gamepad-node event. True means the state changed
    /// (SYN, digital BTN_TL2/TR2/BTN_TL2 duplicates, and unknown codes return false).
    pub fn apply(&mut self, ev_type: u16, code: u16, value: i32) -> bool {
        match ev_type {
            EV_KEY => {
                let pressed = value != 0;
                match code {
                    BTN_SOUTH => self.set_button(Buttons::A, pressed),
                    BTN_EAST => self.set_button(Buttons::B, pressed),
                    BTN_NORTH => self.set_button(Buttons::Y, pressed),
                    BTN_WEST => self.set_button(Buttons::X, pressed),
                    BTN_TL => self.set_button(Buttons::LB, pressed),
                    BTN_TR => self.set_button(Buttons::RB, pressed),
                    BTN_SELECT => self.set_button(Buttons::BACK, pressed),
                    BTN_START => self.set_button(Buttons::START, pressed),
                    BTN_MODE => self.set_button(Buttons::GUIDE, pressed),
                    BTN_THUMBL => self.set_button(Buttons::LS, pressed),
                    BTN_THUMBR => self.set_button(Buttons::RS, pressed),
                    BTN_TRIGGER_HAPPY1 => self.set_button(Buttons::M1, pressed),
                    BTN_TRIGGER_HAPPY2 => self.set_button(Buttons::M2, pressed),
                    BTN_TRIGGER_HAPPY3 => self.set_button(Buttons::M3, pressed),
                    BTN_TRIGGER_HAPPY4 => self.set_button(Buttons::M4, pressed),
                    // BTN_TL2/BTN_TR2 (312/313) are not used: the digital
                    // trigger is synthesized from the analog threshold below.
                    _ => false,
                }
            }
            EV_ABS => match code {
                ABS_X => {
                    self.state.lx = normalize_stick(value, self.ranges.lx);
                    true
                }
                ABS_Y => {
                    self.state.ly = normalize_stick(value, self.ranges.ly);
                    true
                }
                ABS_RX => {
                    self.state.rx = normalize_stick(value, self.ranges.rx);
                    true
                }
                ABS_RY => {
                    self.state.ry = normalize_stick(value, self.ranges.ry);
                    true
                }
                ABS_Z => {
                    self.state.lt = normalize_trigger(value, self.ranges.lt);
                    self.sync_digital_trigger(true);
                    true
                }
                ABS_RZ => {
                    self.state.rt = normalize_trigger(value, self.ranges.rt);
                    self.sync_digital_trigger(false);
                    true
                }
                ABS_HAT0X => {
                    self.hat_x = value.clamp(-1, 1);
                    self.sync_hat();
                    true
                }
                ABS_HAT0Y => {
                    self.hat_y = value.clamp(-1, 1);
                    self.sync_hat();
                    true
                }
                _ => false,
            },
            _ => false,
        }
    }

    /// Apply a Motion Sensors node event (gyro/accel). True means
    /// the event was handled; other nodes/codes are ignored.
    pub fn apply_motion(&mut self, ev_type: u16, code: u16, value: i32) -> bool {
        if ev_type != EV_ABS {
            return false;
        }
        match code {
            ABS_RX => self.state.gyro[0] = value as f32 / 1024.0,
            ABS_RY => self.state.gyro[2] = value as f32 / 1024.0,
            ABS_RZ => self.state.gyro[1] = value as f32 / 1024.0,
            ABS_X => self.state.accel[0] = value as f32 / 8192.0,
            ABS_Y => self.state.accel[1] = value as f32 / 8192.0,
            ABS_Z => self.state.accel[2] = value as f32 / 8192.0,
            _ => return false,
        }
        true
    }

    fn sync_digital_trigger(&mut self, left: bool) {
        let (value, flag) = if left {
            (self.state.lt, Buttons::LT_DIGITAL)
        } else {
            (self.state.rt, Buttons::RT_DIGITAL)
        };
        if value >= 128 {
            self.state.buttons.insert(flag);
        } else {
            self.state.buttons.remove(flag);
        }
    }

    fn sync_hat(&mut self) {
        self.state.hat = Hat::from_xy(self.hat_x, self.hat_y);
        self.state.buttons.remove(
            Buttons::DPAD_UP | Buttons::DPAD_DOWN | Buttons::DPAD_LEFT | Buttons::DPAD_RIGHT,
        );
        self.state.buttons.insert(self.state.hat.buttons());
    }
}

// ---------------------------------------------------------------------------
// Raw HID protocol (Windows: no hid-playstation kernel driver)
// ---------------------------------------------------------------------------
//
// Report layouts and button masks mirror the Linux kernel `hid-playstation`
// driver:
//   DS4: USB input 0x01/64 (common at offset 1);
//        BT input 0x11/78 (common at offset 3, CRC32 at the end),
//        BT minimal input 0x01/10 (sticks + buttons only);
//        USB output 0x05/32, BT output 0x11/78 (CRC32).
//   DS5: USB input 0x01/64 (payload at offset 1);
//        BT input 0x31/78 (payload at offset 2, CRC32 at the end);
//        USB output 0x02/63, BT output 0x31/78 (CRC32).
// Bluetooth reports carry a CRC32 over seed || report[..len-4], seed 0xA1 for
// input and 0xA2 for output, stored little-endian in the last 4 bytes.
// Motion units are already raw gyro 1/1024 °/s and accel 1/8192 g.

pub const SONY_INPUT_CRC32_SEED: u8 = 0xa1;
pub const SONY_OUTPUT_CRC32_SEED: u8 = 0xa2;

pub const DS4_INPUT_REPORT_USB: u8 = 0x01;
pub const DS4_INPUT_REPORT_USB_SIZE: usize = 64;
pub const DS4_INPUT_REPORT_BT: u8 = 0x11;
pub const DS4_INPUT_REPORT_BT_SIZE: usize = 78;
pub const DS4_INPUT_REPORT_BT_MINIMAL_SIZE: usize = 10;

pub const DS5_INPUT_REPORT_USB: u8 = 0x01;
pub const DS5_INPUT_REPORT_USB_SIZE: usize = 64;
pub const DS5_INPUT_REPORT_BT: u8 = 0x31;
pub const DS5_INPUT_REPORT_BT_SIZE: usize = 78;

/// Standard IEEE CRC32 (reflected 0xEDB88320) over `seed` followed by `data`.
/// Matches the kernel `crc32_le(~0, &seed, 1)` + `~crc32_le(crc, data, len)`
/// sequence used by hid-playstation.
pub fn sony_crc32(seed: u8, data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for byte in std::iter::once(seed).chain(data.iter().copied()) {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn put_crc32(report: &mut [u8], seed: u8) {
    let len = report.len();
    if len < 4 {
        return;
    }
    let crc = sony_crc32(seed, &report[..len - 4]);
    report[len - 4..].copy_from_slice(&crc.to_le_bytes());
}

fn crc32_ok(report: &[u8], seed: u8) -> bool {
    let len = report.len();
    if len < 4 {
        return false;
    }
    let expected = u32::from_le_bytes([
        report[len - 4],
        report[len - 3],
        report[len - 2],
        report[len - 1],
    ]);
    sony_crc32(seed, &report[..len - 4]) == expected
}

fn le_i16(buf: &[u8], off: usize) -> i16 {
    i16::from_le_bytes([buf[off], buf[off + 1]])
}

/// Raw HID Sony controller state machine: parses full input reports into
/// [`DeviceState`] and builds rumble output reports for the detected transport.
#[derive(Debug, Clone)]
pub struct SonyHidState {
    kind: SonyKind,
    bluetooth: bool,
    output_seq: u8,
}

impl SonyHidState {
    pub fn new(kind: SonyKind, bluetooth: bool) -> Self {
        Self {
            kind,
            bluetooth,
            output_seq: 0,
        }
    }

    pub fn kind(&self) -> SonyKind {
        self.kind
    }

    pub fn bluetooth(&self) -> bool {
        self.bluetooth
    }

    /// Override the transport hint (from the HID bus type) until the first
    /// input report confirms it. Determines the output report layout.
    pub fn set_bluetooth(&mut self, bluetooth: bool) {
        self.bluetooth = bluetooth;
    }

    /// Parse one HID input report (as returned by hidapi: byte 0 is the report
    /// ID). Returns the complete current gamepad state, or None for reports
    /// that are not valid full/minimal gamepad reports (including BT CRC errors).
    pub fn parse_input(&mut self, report: &[u8]) -> Option<DeviceState> {
        let id = *report.first()?;
        let (base, has_motion, bt) = match self.kind {
            SonyKind::DualShock4 => match (id, report.len()) {
                (DS4_INPUT_REPORT_USB, DS4_INPUT_REPORT_USB_SIZE) => (1usize, true, false),
                (DS4_INPUT_REPORT_BT, DS4_INPUT_REPORT_BT_SIZE) => {
                    if !crc32_ok(report, SONY_INPUT_CRC32_SEED) {
                        return None;
                    }
                    (3usize, true, true)
                }
                (DS4_INPUT_REPORT_USB, DS4_INPUT_REPORT_BT_MINIMAL_SIZE) => (1usize, false, true),
                _ => return None,
            },
            SonyKind::DualSense | SonyKind::DualSenseEdge => match (id, report.len()) {
                (DS5_INPUT_REPORT_USB, DS5_INPUT_REPORT_USB_SIZE) => (1usize, true, false),
                (DS5_INPUT_REPORT_BT, DS5_INPUT_REPORT_BT_SIZE) => {
                    if !crc32_ok(report, SONY_INPUT_CRC32_SEED) {
                        return None;
                    }
                    (2usize, true, true)
                }
                _ => return None,
            },
        };
        // The transport is determined by the report itself, so a wrong bus
        // hint cannot leave output reports in the wrong format.
        self.bluetooth = bt;

        let mut st = SonyState::new();
        let (x, y, rx, ry, lt, rt, b0, b1, b2, b3, gyro_off, accel_off) = match self.kind {
            SonyKind::DualShock4 => {
                let need = base + 9;
                if report.len() < need {
                    return None;
                }
                (
                    report[base],
                    report[base + 1],
                    report[base + 2],
                    report[base + 3],
                    report[base + 7],
                    report[base + 8],
                    report[base + 4],
                    report[base + 5],
                    report[base + 6],
                    0u8,
                    Some(base + 12),
                    Some(base + 18),
                )
            }
            SonyKind::DualSense | SonyKind::DualSenseEdge => {
                let need = base + 11;
                if report.len() < need {
                    return None;
                }
                (
                    report[base],
                    report[base + 1],
                    report[base + 2],
                    report[base + 3],
                    report[base + 4],
                    report[base + 5],
                    report[base + 7],
                    report[base + 8],
                    report[base + 9],
                    report[base + 10],
                    Some(base + 15),
                    Some(base + 21),
                )
            }
        };

        // Sticks/triggers go through the same normalization as the evdev path
        // (default 0..255 range; values are raw 0..255 on both DS4 and DS5).
        st.apply(EV_ABS, ABS_X, i32::from(x));
        st.apply(EV_ABS, ABS_Y, i32::from(y));
        st.apply(EV_ABS, ABS_RX, i32::from(rx));
        st.apply(EV_ABS, ABS_RY, i32::from(ry));
        st.apply(EV_ABS, ABS_Z, i32::from(lt));
        st.apply(EV_ABS, ABS_RZ, i32::from(rt));

        // Hat switch (low nibble of buttons[0]); 8 or out of range = center.
        let hat = b0 & 0x0f;
        // Same mapping table as hid-playstation: clockwise starting at up.
        const HAT: [(i32, i32); 8] = [
            (0, -1),
            (1, -1),
            (1, 0),
            (1, 1),
            (0, 1),
            (-1, 1),
            (-1, 0),
            (-1, -1),
        ];
        let (hx, hy) = HAT.get(hat as usize).copied().unwrap_or((0, 0));
        st.apply(EV_ABS, ABS_HAT0X, hx);
        st.apply(EV_ABS, ABS_HAT0Y, hy);

        let mut key = |code: u16, pressed: bool| {
            st.apply(EV_KEY, code, i32::from(pressed));
        };
        key(BTN_WEST, b0 & 0x10 != 0); // Square -> X
        key(BTN_SOUTH, b0 & 0x20 != 0); // Cross -> A
        key(BTN_EAST, b0 & 0x40 != 0); // Circle -> B
        key(BTN_NORTH, b0 & 0x80 != 0); // Triangle -> Y
        key(BTN_TL, b1 & 0x01 != 0); // L1
        key(BTN_TR, b1 & 0x02 != 0); // R1
        key(BTN_SELECT, b1 & 0x10 != 0); // Create/Share -> Back
        key(BTN_START, b1 & 0x20 != 0); // Options -> Start
        key(BTN_THUMBL, b1 & 0x40 != 0); // L3
        key(BTN_THUMBR, b1 & 0x80 != 0); // R3
        key(BTN_MODE, b2 & 0x01 != 0); // PS Home -> Guide
        if self.kind == SonyKind::DualSenseEdge {
            key(BTN_TRIGGER_HAPPY1, b2 & 0x10 != 0); // FN1 -> M1
            key(BTN_TRIGGER_HAPPY2, b2 & 0x20 != 0); // FN2 -> M2
            key(BTN_TRIGGER_HAPPY3, b2 & 0x40 != 0); // left paddle -> M3
            key(BTN_TRIGGER_HAPPY4, b2 & 0x80 != 0); // right paddle -> M4
        }
        let _ = b3;

        if has_motion {
            if let (Some(goff), Some(aoff)) = (gyro_off, accel_off) {
                if report.len() >= aoff + 6 {
                    // Kernel maps raw gyro[i] to ABS_RX/RY/RZ and accel[i] to
                    // ABS_X/Y/Z; SonyState::apply_motion applies the documented
                    // [pitch, yaw, roll] reordering.
                    let gyro = [
                        le_i16(report, goff),
                        le_i16(report, goff + 2),
                        le_i16(report, goff + 4),
                    ];
                    st.apply_motion(EV_ABS, ABS_RX, i32::from(gyro[0]));
                    st.apply_motion(EV_ABS, ABS_RY, i32::from(gyro[1]));
                    st.apply_motion(EV_ABS, ABS_RZ, i32::from(gyro[2]));
                    let accel = [
                        le_i16(report, aoff),
                        le_i16(report, aoff + 2),
                        le_i16(report, aoff + 4),
                    ];
                    st.apply_motion(EV_ABS, ABS_X, i32::from(accel[0]));
                    st.apply_motion(EV_ABS, ABS_Y, i32::from(accel[1]));
                    st.apply_motion(EV_ABS, ABS_Z, i32::from(accel[2]));
                }
            }
        }
        Some(st.state())
    }

    /// Build a classic-rumble output report for the current transport
    /// (report ID first, CRC32 appended on Bluetooth). Motors are 0..=255.
    pub fn rumble_report(&mut self, left: u8, right: u8) -> Vec<u8> {
        match self.kind {
            SonyKind::DualShock4 => {
                if self.bluetooth {
                    let mut r = vec![0u8; 78];
                    r[0] = 0x11;
                    // HID | CRC32 | 4 ms BT poll interval (kernel default).
                    r[1] = 0x80 | 0x40 | 0x04;
                    r[2] = 0x00;
                    r[3] = 0x01; // valid_flag0: motor
                    r[6] = right;
                    r[7] = left;
                    put_crc32(&mut r, SONY_OUTPUT_CRC32_SEED);
                    r
                } else {
                    let mut r = vec![0u8; 32];
                    r[0] = 0x05;
                    r[1] = 0x01; // valid_flag0: motor
                    r[4] = right;
                    r[5] = left;
                    r
                }
            }
            SonyKind::DualSense | SonyKind::DualSenseEdge => {
                if self.bluetooth {
                    let mut r = vec![0u8; 78];
                    r[0] = 0x31;
                    r[1] = (self.output_seq & 0x0f) << 4;
                    self.output_seq = (self.output_seq + 1) & 0x0f;
                    r[2] = 0x10; // DS_OUTPUT_TAG
                                 // HAPTICS_SELECT | COMPATIBLE_VIBRATION (classic rumble).
                    r[3] = 0x02 | 0x01;
                    r[5] = right;
                    r[6] = left;
                    put_crc32(&mut r, SONY_OUTPUT_CRC32_SEED);
                    r
                } else {
                    let mut r = vec![0u8; 63];
                    r[0] = 0x02;
                    r[1] = 0x02 | 0x01;
                    r[3] = right;
                    r[4] = left;
                    r
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xinput::EV_SYN;

    #[test]
    fn sony_kind_by_pid() {
        assert_eq!(sony_kind(0x054c, 0x05c4), Some(SonyKind::DualShock4));
        assert_eq!(sony_kind(0x054c, 0x09cc), Some(SonyKind::DualShock4));
        assert_eq!(sony_kind(0x054c, 0x0ba0), Some(SonyKind::DualShock4));
        assert_eq!(sony_kind(0x054c, 0x0ce6), Some(SonyKind::DualSense));
        assert_eq!(sony_kind(0x054c, 0x0df2), Some(SonyKind::DualSenseEdge));
        assert_eq!(sony_kind(0x054c, 0x0268), None); // DualShock 3 is not supported
        assert_eq!(sony_kind(0x04b4, 0x2412), None);
        assert!(SonyKind::DualSenseEdge.has_back_paddles());
        assert!(!SonyKind::DualSense.has_back_paddles());
        assert_eq!(SonyKind::DualSense.connected_kind(), "dualsense");
        assert_eq!(SonyKind::DualShock4.connected_kind(), "dualshock4");
        assert_eq!(SonyKind::DualSenseEdge.connected_kind(), "dualsense-edge");
    }

    #[test]
    fn sony_buttons_use_standard_evdev_layout() {
        let mut s = SonyState::new();
        // Standard kernel layout: NORTH=Triangle, WEST=Square —
        // the opposite of the xpad quirk in xinput.rs.
        assert!(s.apply(EV_KEY, BTN_NORTH, 1));
        assert!(s.state().buttons.contains(Buttons::Y));
        assert!(s.apply(EV_KEY, BTN_WEST, 1));
        assert!(s.state().buttons.contains(Buttons::X));
        assert!(s.apply(EV_KEY, BTN_SOUTH, 1));
        assert!(s.state().buttons.contains(Buttons::A));
        assert!(s.apply(EV_KEY, BTN_TL, 1));
        assert!(s.state().buttons.contains(Buttons::LB));
        assert!(s.apply(EV_KEY, BTN_SELECT, 1));
        assert!(s.state().buttons.contains(Buttons::BACK));
        assert!(s.apply(EV_KEY, BTN_MODE, 1));
        assert!(s.state().buttons.contains(Buttons::GUIDE));
        assert!(s.apply(EV_KEY, BTN_TRIGGER_HAPPY3, 1));
        assert!(s.state().buttons.contains(Buttons::M3));
        assert!(s.apply(EV_KEY, BTN_SOUTH, 0));
        assert!(!s.state().buttons.contains(Buttons::A));
        // Digital TL2/TR2 are ignored (the analog threshold synthesizes LT/RT).
        assert!(!s.apply(EV_KEY, 312, 1));
        assert!(!s.apply(EV_KEY, 313, 1));
        assert!(!s.apply(EV_SYN, 0, 0));
    }

    #[test]
    fn repeated_button_event_is_not_a_change() {
        // Audit 2026-12-13 (P3-6): a repeat of the same button state
        // must not produce a frame for the engine.
        let mut s = SonyState::new();
        assert!(s.apply(EV_KEY, BTN_SOUTH, 1));
        assert!(!s.apply(EV_KEY, BTN_SOUTH, 1));
        assert!(!s.apply(EV_KEY, BTN_SOUTH, 2)); // autorepeat
        assert!(s.apply(EV_KEY, BTN_SOUTH, 0));
        assert!(!s.apply(EV_KEY, BTN_SOUTH, 0));
        assert!(!s.state().buttons.contains(Buttons::A));
    }

    #[test]
    fn sony_axes_normalize_by_range() {
        // Default range 0..255: center 128 ≈ 0, edges are the extremes.
        let mut s = SonyState::new();
        assert!(s.apply(EV_ABS, ABS_X, 128));
        assert!(s.state().lx.abs() <= 129);
        assert!(s.apply(EV_ABS, ABS_X, 255));
        assert_eq!(s.state().lx, 32767);
        assert!(s.apply(EV_ABS, ABS_X, 0));
        assert_eq!(s.state().lx, -32767);
        // Trigger: analog travel plus a digital flag from the 128 threshold.
        assert!(s.apply(EV_ABS, ABS_Z, 100));
        assert!(!s.state().buttons.contains(Buttons::LT_DIGITAL));
        assert!(s.apply(EV_ABS, ABS_Z, 200));
        assert_eq!(s.state().lt, 200);
        assert!(s.state().buttons.contains(Buttons::LT_DIGITAL));
        // A non-standard range from AbsInfo (e.g. 0..1023) is scaled.
        let s2 = SonyState::with_ranges(SonyRanges {
            lx: AxisRange::new(0, 1023),
            ..SonyRanges::default()
        });
        let mut s2 = s2;
        assert!(s2.apply(EV_ABS, ABS_X, 1023));
        assert_eq!(s2.state().lx, 32767);
        assert!(s2.apply(EV_ABS, ABS_X, 511));
        assert!(s2.state().lx.abs() <= 33);
    }

    #[test]
    fn sony_hat_and_motion_scales() {
        let mut s = SonyState::new();
        assert!(s.apply(EV_ABS, ABS_HAT0Y, -1));
        assert!(s.apply(EV_ABS, ABS_HAT0X, 1));
        assert_eq!(s.state().hat, Hat::UpRight);
        assert!(s
            .state()
            .buttons
            .contains(Buttons::DPAD_UP | Buttons::DPAD_RIGHT));
        // Motion Sensors: gyro 1/1024 °/s, accel 1/8192 g.
        assert!(s.apply_motion(EV_ABS, ABS_RX, 1024));
        assert!((s.state().gyro[0] - 1.0).abs() < 1e-6);
        assert!(s.apply_motion(EV_ABS, ABS_RZ, -2048));
        assert!((s.state().gyro[1] + 2.0).abs() < 1e-6);
        assert!(s.apply_motion(EV_ABS, ABS_RY, 512));
        assert!((s.state().gyro[2] - 0.5).abs() < 1e-6);
        assert!(s.apply_motion(EV_ABS, ABS_Y, 8192));
        assert!((s.state().accel[1] - 1.0).abs() < 1e-6);
        assert!(!s.apply_motion(EV_KEY, BTN_SOUTH, 1));
        assert!(!s.apply_motion(EV_ABS, 99, 1));
    }

    #[test]
    fn crc32_matches_standard_ieee_vector() {
        // seed 0x31 ('1') + "23456789" == standard CRC32("123456789").
        assert_eq!(sony_crc32(b'1', b"23456789"), 0xCBF4_3926);
    }

    fn ds4_usb_report() -> Vec<u8> {
        let mut r = vec![0u8; DS4_INPUT_REPORT_USB_SIZE];
        let b = 1usize;
        r[0] = DS4_INPUT_REPORT_USB;
        r[b] = 255; // lx max
        r[b + 1] = 0; // ly min
        r[b + 2] = 128;
        r[b + 3] = 128;
        r[b + 4] = 0x00 | 0x20 | 0x10; // hat Up (0) + Cross + Square
        r[b + 5] = 0x01 | 0x20 | 0x40; // L1 + Options + L3
        r[b + 6] = 0x01; // PS Home
        r[b + 7] = 200; // L2
        r[b + 8] = 50; // R2
        let gyro_x: i16 = 1024;
        let gyro_y: i16 = -2048;
        let gyro_z: i16 = 512;
        r[b + 12..b + 14].copy_from_slice(&gyro_x.to_le_bytes());
        r[b + 14..b + 16].copy_from_slice(&gyro_y.to_le_bytes());
        r[b + 16..b + 18].copy_from_slice(&gyro_z.to_le_bytes());
        let accel_x: i16 = 8192;
        r[b + 18..b + 20].copy_from_slice(&accel_x.to_le_bytes());
        r
    }

    #[test]
    fn ds4_usb_report_parses_buttons_axes_and_motion() {
        let mut hid = SonyHidState::new(SonyKind::DualShock4, false);
        let s = hid
            .parse_input(&ds4_usb_report())
            .expect("valid DS4 USB report");
        assert!(s.buttons.contains(Buttons::A)); // Cross
        assert!(s.buttons.contains(Buttons::X)); // Square
        assert!(s.buttons.contains(Buttons::LB));
        assert!(s.buttons.contains(Buttons::START));
        assert!(s.buttons.contains(Buttons::LS));
        assert!(s.buttons.contains(Buttons::GUIDE));
        assert!(!s.buttons.contains(Buttons::B));
        assert_eq!(s.hat, Hat::Up);
        assert_eq!(s.lx, 32767);
        assert_eq!(s.ly, -32767);
        assert_eq!(s.lt, 200);
        assert_eq!(s.rt, 50);
        assert!(s.buttons.contains(Buttons::LT_DIGITAL));
        assert!(!s.buttons.contains(Buttons::RT_DIGITAL));
        // Raw gyro[0]→ABS_RX (pitch→gyro[0]), gyro[1]→ABS_RY (yaw→gyro[2]),
        // gyro[2]→ABS_RZ (roll→gyro[1]) via the evdev-compatible SonyState.
        assert!((s.gyro[0] - 1.0).abs() < 1e-6);
        assert!((s.gyro[1] - 0.5).abs() < 1e-6);
        assert!((s.gyro[2] + 2.0).abs() < 1e-6);
        assert!((s.accel[0] - 1.0).abs() < 1e-6);
        assert!(!hid.bluetooth());
    }

    #[test]
    fn ds4_bt_report_requires_crc_and_parses() {
        let usb = ds4_usb_report();
        let mut r = vec![0u8; DS4_INPUT_REPORT_BT_SIZE];
        r[0] = DS4_INPUT_REPORT_BT;
        r[3..3 + 32].copy_from_slice(&usb[1..33]);
        put_crc32(&mut r, SONY_INPUT_CRC32_SEED);
        let mut hid = SonyHidState::new(SonyKind::DualShock4, false);
        let s = hid.parse_input(&r).expect("valid DS4 BT report");
        assert!(hid.bluetooth());
        assert!(s.buttons.contains(Buttons::A));
        assert_eq!(s.lt, 200);
        // Corrupting a payload byte breaks the CRC.
        let mut bad = r.clone();
        bad[3] ^= 0x40;
        assert!(hid.parse_input(&bad).is_none());
    }

    #[test]
    fn ds4_bt_minimal_report_parses_sticks_and_buttons_without_motion() {
        let mut r = vec![0u8; DS4_INPUT_REPORT_BT_MINIMAL_SIZE];
        r[0] = DS4_INPUT_REPORT_USB;
        r[1] = 255; // x
        r[2] = 0; // y
        r[3] = 128;
        r[4] = 128;
        r[5] = 0x40; // Circle
        r[6] = 0x10; // Create
        let mut hid = SonyHidState::new(SonyKind::DualShock4, false);
        let s = hid.parse_input(&r).expect("minimal BT report");
        assert!(s.buttons.contains(Buttons::B));
        assert!(s.buttons.contains(Buttons::BACK));
        assert_eq!(s.gyro, [0.0; 3]);
        assert!(hid.bluetooth());
    }

    fn ds5_bt_report(kind: SonyKind) -> Vec<u8> {
        let mut r = vec![0u8; DS5_INPUT_REPORT_BT_SIZE];
        let b = 2usize;
        r[0] = DS5_INPUT_REPORT_BT;
        r[b] = 128;
        r[b + 1] = 128;
        r[b + 2] = 255;
        r[b + 3] = 0;
        r[b + 4] = 0; // L2
        r[b + 5] = 128; // R2 >= threshold
        r[b + 7] = 0x02 | 0x80; // hat Right (2) + Triangle
        r[b + 8] = 0x02 | 0x80; // R1 + R3
        r[b + 9] = 0x01
            | if kind == SonyKind::DualSenseEdge {
                0x10 | 0x80
            } else {
                0
            }; // PS + Edge FN1/right paddle
        let gyro_y: i16 = 1024;
        r[b + 15 + 2..b + 15 + 4].copy_from_slice(&gyro_y.to_le_bytes());
        let accel_z: i16 = -8192;
        r[b + 21 + 4..b + 21 + 6].copy_from_slice(&accel_z.to_le_bytes());
        put_crc32(&mut r, SONY_INPUT_CRC32_SEED);
        r
    }

    #[test]
    fn ds5_bt_report_parses_and_edge_has_paddles() {
        let mut hid = SonyHidState::new(SonyKind::DualSense, false);
        let s = hid
            .parse_input(&ds5_bt_report(SonyKind::DualSense))
            .expect("DS5 BT");
        assert!(hid.bluetooth());
        assert!(s.buttons.contains(Buttons::Y)); // Triangle
        assert!(s.buttons.contains(Buttons::RB));
        assert!(s.buttons.contains(Buttons::RS));
        assert!(s.buttons.contains(Buttons::GUIDE));
        assert!(s.buttons.contains(Buttons::RT_DIGITAL));
        assert_eq!(s.hat, Hat::Right);
        assert_eq!(s.rx, 32767);
        assert_eq!(s.ry, -32767);
        assert!((s.gyro[2] - 1.0).abs() < 1e-6); // ABS_RY -> gyro[2]
        assert!((s.accel[2] + 1.0).abs() < 1e-6);
        assert!(!s.buttons.contains(Buttons::M1));

        let mut edge = SonyHidState::new(SonyKind::DualSenseEdge, true);
        let s = edge
            .parse_input(&ds5_bt_report(SonyKind::DualSenseEdge))
            .expect("Edge BT");
        assert!(s.buttons.contains(Buttons::M1)); // FN1
        assert!(s.buttons.contains(Buttons::M4)); // right paddle
        assert!(!s.buttons.contains(Buttons::M2));
    }

    #[test]
    fn rumble_reports_have_expected_layout_and_crc() {
        // DS4 USB: 32 bytes, report 0x05, valid_flag0 motor, right/left bytes.
        let mut hid = SonyHidState::new(SonyKind::DualShock4, false);
        let r = hid.rumble_report(0x11, 0x22);
        assert_eq!(r.len(), 32);
        assert_eq!(r[0], 0x05);
        assert_eq!(r[1], 0x01);
        assert_eq!(r[4], 0x22);
        assert_eq!(r[5], 0x11);

        // DS4 BT: 78 bytes, report 0x11, tagged CRC32.
        hid.set_bluetooth(true);
        let r = hid.rumble_report(0x11, 0x22);
        assert_eq!(r.len(), 78);
        assert_eq!(r[0], 0x11);
        assert_eq!(r[1] & 0xc0, 0xc0);
        assert_eq!(r[6], 0x22);
        assert_eq!(r[7], 0x11);
        assert!(crc32_ok(&r, SONY_OUTPUT_CRC32_SEED));

        // DS5 USB: 63 bytes, report 0x02, classic-rumble flags, right/left.
        let mut hid = SonyHidState::new(SonyKind::DualSense, false);
        let r = hid.rumble_report(0x33, 0x44);
        assert_eq!(r.len(), 63);
        assert_eq!(r[0], 0x02);
        assert_eq!(r[1], 0x03);
        assert_eq!(r[3], 0x44);
        assert_eq!(r[4], 0x33);

        // DS5 BT: report 0x31, seq nibble, tag 0x10, CRC32.
        hid.set_bluetooth(true);
        let r0 = hid.rumble_report(0x33, 0x44);
        assert_eq!(r0.len(), 78);
        assert_eq!(r0[0], 0x31);
        assert_eq!(r0[1] & 0xf0, 0x00);
        assert_eq!(r0[2], 0x10);
        assert_eq!(r0[3], 0x03);
        assert_eq!(r0[5], 0x44);
        assert_eq!(r0[6], 0x33);
        assert!(crc32_ok(&r0, SONY_OUTPUT_CRC32_SEED));
        let r1 = hid.rumble_report(0x33, 0x44);
        assert_eq!(r1[1] & 0xf0, 0x10);
    }
}
