//! DInput auto-sleep timer protocol (Flydigi SDK 4.2.3.1, Vader 4 Pro = `f4`).
//!
//! Reverse-engineered from the official `SpaceStationService.exe` 4.2.3.1
//! (`ReadHardwareFunctionStatusCommandDInput` and
//! `UpdateSleepTimeCommandDInput`):
//!
//! * read status — command 242 (`0xF2`), subcommand 3:
//!   request `[05 F2 03 00 …]` (15-byte DInput report, padded with zeros);
//!   the reply has report id `0x04`, `raw[3] == 242`, `raw[4] == 3`; the
//!   sleep timeout in minutes is `raw[5]` (verified on a live Vader 4 Pro
//!   fw 6.9.3.3: setting 0/1/5/15/60/180 changes exactly this byte).
//!   `raw[18]` varies between replies (nonce/checksum) and is ignored.
//! * write timeout — command 242, subcommand 2:
//!   request `[05 F2 02 0F 00 …]` (byte 3 — minutes). Confirmed on a live
//!   Vader 4 Pro fw 6.9.3.3: byte 4 stays zero (no checksum) and the written
//!   value is read back from the status reply; the device sends no ACK.
//!
//! Allowed values: every minute from 0 to 30 (0 = never) for the UI slider;
//! the official app presets 60 and 180 minutes are accepted as well. Live
//! verification on Vader 4 Pro fw 6.9.3.3 (2026-12-26): write + status
//! read-back round-trip succeeded for every value 0..=30 as well as for the
//! official presets 0/1/5/15/60/180; the real idle-sleep/wake behaviour and
//! persistence are checked separately (see FIXES.txt).

/// DInput report id for outgoing commands (host → device).
pub const REPORT_ID_COMMAND: u8 = 0x05;
/// DInput report id for incoming replies (device → host).
pub const REPORT_ID_REPLY: u8 = 0x04;
/// Input-stream marker (`raw[1] == 0xFE` distinguishes input frames from
/// command replies; they share report id 0x04).
pub const INPUT_MARKER: u8 = 0xFE;
/// DInput simple command report length (without the report id).
pub const COMMAND_REPORT_LEN: usize = 15;

/// Sleep command id (`UpdateSleepTime` / `ReadHardwareFunctionStatus`).
pub const CMD_SLEEP: u8 = 242;
/// Subcommand: update sleep timeout (`byte[3]` = minutes).
pub const SUBCMD_SET_SLEEP: u8 = 2;
/// Subcommand: read hardware function status (`byte[5]` = timeout).
pub const SUBCMD_READ_STATUS: u8 = 3;

/// Minimum raw reply length to safely read the sleep-status field (`raw[5]`).
pub const STATUS_REPLY_MIN_LEN: usize = 6;

/// Maximum of the auto-sleep slider in the UI (0..=30 minutes).
/// Every integer in this range was confirmed by write + status read-back on
/// Vader 4 Pro fw 6.9.3.3 (2026-12-26).
pub const SLEEP_SLIDER_MAX: u8 = 30;

/// Presets offered by the official FlyStation/SpaceStation UI (minutes;
/// 0 = never). The UI uses a 0..=30 slider instead, but 60/180 are still
/// accepted by the CLI/daemon for compatibility with values set in the
/// official app.
pub const SLEEP_TIMEOUT_VALUES: [u8; 6] = [0, 1, 5, 15, 60, 180];

/// Whether the timeout can be written safely: the verified slider range
/// 0..=30 minutes, or one of the official presets (60, 180).
pub fn sleep_timeout_valid(minutes: u8) -> bool {
    minutes <= SLEEP_SLIDER_MAX || SLEEP_TIMEOUT_VALUES.contains(&minutes)
}

/// Request for the hardware function status (sleep timeout read).
/// 15-byte DInput report: `[05 F2 03 00 …]`.
pub fn read_sleep_timeout_request() -> [u8; COMMAND_REPORT_LEN] {
    let mut p = [0u8; COMMAND_REPORT_LEN];
    p[0] = REPORT_ID_COMMAND;
    p[1] = CMD_SLEEP;
    p[2] = SUBCMD_READ_STATUS;
    p
}

/// Request to update the sleep timeout (minutes in byte 3).
/// 15-byte DInput report: `[05 F2 02 <minutes> 00 …]`.
///
/// The caller validates `minutes` with [`sleep_timeout_valid`] before
/// writing to hardware; this function encodes the byte as-is.
pub fn set_sleep_timeout_request(minutes: u8) -> [u8; COMMAND_REPORT_LEN] {
    let mut p = [0u8; COMMAND_REPORT_LEN];
    p[0] = REPORT_ID_COMMAND;
    p[1] = CMD_SLEEP;
    p[2] = SUBCMD_SET_SLEEP;
    p[3] = minutes;
    p
}

/// Parses a `ReadHardwareFunctionStatus` reply and returns the sleep timeout
/// in minutes. Matches only non-input `0x04` reports with `raw[3] == 242` and
/// `raw[4] == 3`; all other frames (including 32-byte input reports with the
/// `0xFE` marker) yield `None`.
pub fn parse_sleep_timeout_reply(report: &[u8]) -> Option<u8> {
    if report.len() < STATUS_REPLY_MIN_LEN {
        return None;
    }
    if report[0] != REPORT_ID_REPLY || report[1] == INPUT_MARKER {
        return None;
    }
    if report[3] != CMD_SLEEP || report[4] != SUBCMD_READ_STATUS {
        return None;
    }
    Some(report[5])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_request_matches_sdk_command() {
        let p = read_sleep_timeout_request();
        assert_eq!(p.len(), 15);
        assert_eq!(&p[..3], &[0x05, 242, 3]);
        assert!(p[3..].iter().all(|b| *b == 0));
    }

    #[test]
    fn set_request_puts_minutes_in_byte_three() {
        for minutes in SLEEP_TIMEOUT_VALUES {
            let p = set_sleep_timeout_request(minutes);
            assert_eq!(p.len(), 15);
            assert_eq!(&p[..4], &[0x05, 242, 2, minutes]);
            // Official SDK 4.2.3.1 leaves byte 4 zero.
            assert!(p[4..].iter().all(|b| *b == 0));
        }
    }

    #[test]
    fn timeout_values_cover_slider_range_and_official_presets() {
        assert_eq!(SLEEP_SLIDER_MAX, 30);
        assert_eq!(SLEEP_TIMEOUT_VALUES, [0, 1, 5, 15, 60, 180]);
        for v in 0..=SLEEP_SLIDER_MAX {
            assert!(sleep_timeout_valid(v), "{v}");
        }
        for v in [60u8, 180] {
            assert!(sleep_timeout_valid(v), "{v}");
        }
        for v in [31u8, 32, 59, 61, 120, 179, 181, 255] {
            assert!(!sleep_timeout_valid(v), "{v}");
        }
    }

    #[test]
    fn parse_status_reads_sleep_from_raw_byte_five() {
        // Live Vader 4 Pro fw 6.9.3.3 reply shape:
        // 04 ff f0 f2 03 <minutes> 00 ... <varying byte 18> ...
        let mut r = [0u8; 32];
        r[0] = 0x04;
        r[1] = 0xff;
        r[2] = 0xf0;
        r[3] = 242;
        r[4] = 3;
        r[5] = 15; // SleepTime
        r[8] = 99; // must not be confused with sleep
        r[18] = 0x25; // varying nonce/checksum field
        assert_eq!(parse_sleep_timeout_reply(&r), Some(15));
        r[5] = 0;
        assert_eq!(parse_sleep_timeout_reply(&r), Some(0));
        r[5] = 180;
        assert_eq!(parse_sleep_timeout_reply(&r), Some(180));
    }

    #[test]
    fn parse_status_ignores_input_frames_and_other_commands() {
        // Input report with the same id is distinguished by the 0xFE marker;
        // bytes 3/4/8 can hold arbitrary stick/gyro data.
        let mut input = [0u8; 32];
        input[0] = 0x04;
        input[1] = 0xFE;
        input[3] = 242;
        input[4] = 3;
        input[5] = 60;
        assert_eq!(parse_sleep_timeout_reply(&input), None);
        // Wrong subcommand / command.
        let mut r = [0u8; 32];
        r[0] = 0x04;
        r[3] = 242;
        r[4] = 2;
        r[5] = 15;
        assert_eq!(parse_sleep_timeout_reply(&r), None);
        r[4] = 3;
        r[3] = 235;
        assert_eq!(parse_sleep_timeout_reply(&r), None);
        // Wrong report id.
        r[0] = 0x05;
        r[3] = 242;
        assert_eq!(parse_sleep_timeout_reply(&r), None);
        // Too short to hold the sleep field.
        let mut short = [0u8; 5];
        short[0] = 0x04;
        short[3] = 242;
        short[4] = 3;
        assert_eq!(parse_sleep_timeout_reply(&short), None);
        assert_eq!(parse_sleep_timeout_reply(&[]), None);
    }
}
