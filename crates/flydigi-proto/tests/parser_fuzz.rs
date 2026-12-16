//! Property tests for the parsers (phase 7).
//! cargo-fuzz is not installed on the system, so fuzzing is done via
//! proptest: arbitrary bytes/events must not panic, and parser invariants
//! must hold for any input.

use flydigi_proto::config::{
    parse_config, parse_led_config, serialize_config, serialize_led_config, ConfigReader,
};
use flydigi_proto::switch::{
    parse_input as switch_parse_input, parse_left_stick_calibration, parse_right_stick_calibration,
    parse_spi_read_reply, parse_subcommand_reply, subcommand as switch_subcommand,
};
use flydigi_proto::v1::{
    accel_raw, decode_yaw, gyro_raw, is_info_response, parse_accel, parse_buttons,
    parse_device_info, parse_gyro, parse_hat, parse_input, INPUT_MARKER, REPORT_ID_INPUT,
};
use flydigi_proto::xinput::XInputState;
use flydigi_proto::Buttons;
use proptest::prelude::*;

proptest! {
    #[test]
    fn parse_input_never_panics(data in prop::collection::vec(any::<u8>(), 0..=64)) {
        let result = parse_input(&data);
        let expected = data.len() >= 32 && data[0] == REPORT_ID_INPUT && data[1] == INPUT_MARKER;
        assert_eq!(result.is_some(), expected);
        if let Some(s) = result {
            assert!(s.gyro.iter().all(|v| v.is_finite()));
            assert!(s.accel.iter().all(|v| v.is_finite()));
            assert!(s.buttons.contains(s.hat.buttons()));
            if data[23] >= 128 {
                assert!(s.buttons.contains(Buttons::LT_DIGITAL));
            }
            if data[24] >= 128 {
                assert!(s.buttons.contains(Buttons::RT_DIGITAL));
            }
        }
    }

    #[test]
    fn parse_buttons_hat_never_panic(data in prop::collection::vec(any::<u8>(), 0..=64)) {
        // Audit 2026-12-10: range extended to include empty input (was 11..=32;
        // the fuzz did not catch short reports — those are what crashed the parsers).
        let _ = parse_buttons(&data);
        let _ = parse_hat(&data);
    }

    #[test]
    fn v1_gyro_accel_never_panic(data in prop::collection::vec(any::<u8>(), 0..=64)) {
        let _ = decode_yaw(&data);
        let _ = gyro_raw(&data);
        let _ = accel_raw(&data);
        assert!(parse_gyro(&data).iter().all(|v| v.is_finite()));
        assert!(parse_accel(&data).iter().all(|v| v.is_finite()));
    }

    #[test]
    fn device_info_never_panics(data in prop::collection::vec(any::<u8>(), 0..=32)) {
        if is_info_response(&data) {
            let info = parse_device_info(&data);
            assert_eq!(info.device_type, data[3]);
            assert_eq!(info.firmware, u16::from_le_bytes([data[9], data[10]]));
        }
    }

    #[test]
    fn xinput_events_never_panic_and_stay_clamped(
        events in prop::collection::vec((any::<u16>(), any::<u16>(), any::<i32>()), 0..=32)
    ) {
        let mut state = XInputState::new();
        for (ev_type, code, value) in events {
            let _ = state.apply(ev_type, code, value);
            let s = state.state();
            assert_eq!(s.lt >= 128, s.buttons.contains(Buttons::LT_DIGITAL));
            assert_eq!(s.rt >= 128, s.buttons.contains(Buttons::RT_DIGITAL));
            let dpad = s.buttons & (Buttons::DPAD_UP | Buttons::DPAD_DOWN | Buttons::DPAD_LEFT | Buttons::DPAD_RIGHT);
            assert_eq!(dpad, s.hat.buttons());
        }
    }

    #[test]
    fn parse_config_never_panics(data in prop::collection::vec(any::<u8>(), 0..=600)) {
        match parse_config(&data) {
            Ok(cfg) => {
                assert!(data.len() >= 230);
                assert_eq!(cfg.keys.len(), 32);
                assert_eq!(serialize_config(&cfg).len(), data.len());
            }
            Err(_) => {
                assert!(data.len() < 230 || data[0] > 1 || (data[0] == 0 && data[1] < 2));
            }
        }
    }

    #[test]
    fn parse_led_config_never_panics(data in prop::collection::vec(any::<u8>(), 0..=600)) {
        match parse_led_config(&data) {
            Ok(cfg) => {
                assert_eq!(cfg.units.len(), 150);
                assert_eq!(serialize_led_config(&cfg).len(), 470);
            }
            Err(_) => {
                assert!(data.len() < 470);
            }
        }
    }

    #[test]
    fn config_reader_never_panics(
        reports in prop::collection::vec(prop::collection::vec(any::<u8>(), 0..=32), 0..=60),
        led in any::<bool>()
    ) {
        let mut reader = ConfigReader::new(led);
        for report in &reports {
            let _ = reader.feed(report, led);
            if reader.is_finished() {
                assert!(reader.data().is_some());
            }
        }
    }

    #[test]
    fn switch_input_never_panics(data in prop::collection::vec(any::<u8>(), 0..=64)) {
        let result = switch_parse_input(&data);
        let expected = data.len() >= 49 && data[0] == flydigi_proto::switch::REPORT_STANDARD;
        assert_eq!(result.is_some(), expected);
        if let Some(s) = result {
            assert!(s.gyro.iter().all(|v| v.is_finite()));
            assert!(s.accel.iter().all(|v| v.is_finite()));
            assert!(s.buttons.contains(s.hat.buttons()));
            assert_eq!(s.lt == 255, s.buttons.contains(Buttons::LT_DIGITAL));
            assert_eq!(s.rt == 255, s.buttons.contains(Buttons::RT_DIGITAL));
            assert!(s.battery.is_some_and(|b| b <= 6));
        }
    }

    #[test]
    fn switch_calibration_never_panics(data in prop::collection::vec(any::<u8>(), 0..=32)) {
        for cal in [
            parse_left_stick_calibration(&data),
            parse_right_stick_calibration(&data),
        ]
        .into_iter()
        .flatten()
        {
            assert!(!cal.below.contains(&0));
            assert!(!cal.above.contains(&0));
        }
    }

    #[test]
    fn switch_subcommand_reply_never_panics(data in prop::collection::vec(any::<u8>(), 0..=64)) {
        if let Some(reply) = parse_subcommand_reply(&data) {
            assert_eq!(reply.ack, data[13]);
            assert_eq!(reply.subcommand, data[14]);
            if reply.subcommand == switch_subcommand::SPI_READ {
                let _ = parse_spi_read_reply(&reply);
            }
        }
    }
}
