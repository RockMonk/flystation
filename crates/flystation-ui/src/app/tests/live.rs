use super::*;

#[test]
fn snapshot_does_not_clobber_fresh_live_with_none() {
    // Audit stage 4 (item 27): an empty live in the snapshot does not overwrite fresh
    // live from LiveTick (flicker), and a stale seq is ignored.
    let mut state = FlyStation {
        live_state: Some(sample_live()),
        ..Default::default()
    };
    let snap = DaemonSnapshot {
        status: Some(connected_status()),
        ..Default::default()
    };
    let _ = update(&mut state, Message::SnapshotLoaded(0, Box::new(snap)));
    assert!(
        state.live_state.is_some(),
        "SnapshotLoaded затёр свежий live"
    );
    assert_eq!(
        state.live_state.as_ref().unwrap().buttons,
        vec!["A".to_string()]
    );

    // A stale response (seq below the current one) is not applied at all.
    state.snapshot_seq = 5;
    let stale = DaemonSnapshot {
        error: Some("сервис недоступен".into()),
        ..Default::default()
    };
    let _ = update(&mut state, Message::SnapshotLoaded(4, Box::new(stale)));
    assert!(state.status.is_some(), "устаревший snapshot применился");
    assert!(state.error.is_none());
}

#[test]
fn navigate_cancels_macro_recording() {
    // Audit stage 4 (item 27): navigation cancels macro recording.
    let mut state = recording_state();
    assert!(state.macro_recording.is_some());
    let _ = update(&mut state, Message::Navigate(Page::Settings));
    assert!(state.macro_recording.is_none());
    assert!(state.toasts.iter().any(|t| t.text.contains("отменена")));
}

#[test]
fn hotkeys_suppressed_during_button_capture_and_recording() {
    // Audit stage 4 (item 27): UI hotkeys are disabled during capture.
    let mut state = FlyStation {
        combo_button_capture: Some((0, 0)),
        ..Default::default()
    };
    assert!(hotkeys_suppressed(&state));
    state.combo_button_capture = None;
    assert!(!hotkeys_suppressed(&state));
    state.macro_recording = Some(MacroRecording::new(0));
    assert!(hotkeys_suppressed(&state));
}

#[test]
fn analog_slider_drag_is_single_undo_step() {
    // Audit stage 4 (item 29): a slider drag series is transient, the commit
    // on release yields one undo step for the whole drag.
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(Profile::default())),
        analog_control: AnalogControl::LeftStick,
        ..Default::default()
    };
    let original = state
        .draft
        .as_ref()
        .unwrap()
        .current()
        .analog
        .left_stick
        .deadzone;
    for v in [0.3, 0.45, 0.6] {
        let _ = update(
            &mut state,
            Message::Analog(AnalogMessage::DeadzoneChanged(v)),
        );
    }
    let draft = state.draft.as_ref().unwrap();
    assert!((draft.current().analog.left_stick.deadzone - 0.6).abs() < 1e-6);
    assert!(draft.is_dirty());
    assert!(!draft.can_undo(), "драг ещё не закоммичен");
    let _ = update(&mut state, Message::Analog(AnalogMessage::SliderReleased));
    assert!(state.draft.as_ref().unwrap().can_undo());
    let _ = update(&mut state, Message::DraftUndo);
    let draft = state.draft.as_ref().unwrap();
    assert!(!draft.is_dirty());
    assert!((draft.current().analog.left_stick.deadzone - original).abs() < 1e-6);
}

#[test]
fn invalid_hex_blocks_led_apply_and_marks_error() {
    // Audit stage 4 (item 28): an invalid HEX does not silently write the old color.
    let mut state = FlyStation {
        led_color_text: "ZZZZZZ".into(),
        led_rgb: [255, 0, 0],
        ..Default::default()
    };
    let _ = update(&mut state, Message::Device(DeviceMessage::ApplySteady));
    assert!(
        !state.device_busy,
        "LED-запись стартовала при невалидном HEX"
    );
    assert!(state.led_error.is_some());
    assert!(state.toasts.iter().any(|t| t.text.contains("HEX")));
}

#[test]
fn motion_text_fields_reject_non_finite_and_clamp() {
    // Audit stage 4 (item 28): motion text fields — finite + clamp.
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(Profile::default())),
        motion: Some(MotionSettings::from(&Profile::default())),
        ..Default::default()
    };
    let before = state.motion.as_ref().unwrap().mouse_to_stick.sensitivity;
    let _ = update(
        &mut state,
        Message::Motion(MotionMessage::MouseStickSensitivity("nan".into())),
    );
    let m = state.motion.as_ref().unwrap();
    assert!(m.mouse_to_stick.sensitivity.is_finite());
    assert_eq!(m.mouse_to_stick.sensitivity, before);
    let _ = update(
        &mut state,
        Message::Motion(MotionMessage::MouseStickSensitivity("5".into())),
    );
    assert_eq!(
        state.motion.as_ref().unwrap().mouse_to_stick.sensitivity,
        0.1
    );
    let _ = update(
        &mut state,
        Message::Motion(MotionMessage::MouseStickDecay("999999".into())),
    );
    assert_eq!(
        state.motion.as_ref().unwrap().mouse_to_stick.decay_ms,
        10_000
    );
}

#[test]
fn gyro_target_chip_applies_to_motion_and_draft() {
    // Gyro target (mouse/stick) in essentials: the message must reach
    // both MotionSettings and the profile draft (otherwise gyro→mouse
    // from essentials would never be applied).
    use input_engine::gyro::GyroTarget;
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(Profile::default())),
        motion: Some(MotionSettings::from(&Profile::default())),
        ..Default::default()
    };
    let _ = update(
        &mut state,
        Message::Motion(MotionMessage::GyroTarget(GyroTarget::Stick)),
    );
    assert_eq!(
        state.motion.as_ref().unwrap().gyro.target,
        GyroTarget::Stick
    );
    assert_eq!(
        state.draft.as_ref().unwrap().current().gyro.target,
        GyroTarget::Stick
    );
    let _ = update(
        &mut state,
        Message::Motion(MotionMessage::GyroTarget(GyroTarget::Mouse)),
    );
    assert_eq!(
        state.motion.as_ref().unwrap().gyro.target,
        GyroTarget::Mouse
    );
    assert_eq!(
        state.draft.as_ref().unwrap().current().gyro.target,
        GyroTarget::Mouse
    );
}

#[test]
fn gyro_stick_controls_apply_to_motion_and_draft() {
    // Gyro→stick fine-tuning (side/merge/filter/deadzone/curve, user
    // request 2026-12-20): messages must land in both MotionSettings
    // and the profile draft, like the other motion controls.
    use input_engine::gyro::GyroStickMerge;
    use input_engine::stick_mouse::StickSide;
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(Profile::default())),
        motion: Some(MotionSettings::from(&Profile::default())),
        ..Default::default()
    };
    for msg in [
        MotionMessage::GyroStickSide(StickSide::Left),
        MotionMessage::GyroStickMerge(GyroStickMerge::Add),
        MotionMessage::GyroStickFilter(0.7),
        MotionMessage::GyroStickDeadzone(0.12),
        MotionMessage::GyroStickCurve(0.6),
        MotionMessage::GyroStickPrecision(0.8),
    ] {
        let _ = update(&mut state, Message::Motion(msg));
    }
    let m = state.motion.as_ref().unwrap();
    assert_eq!(m.gyro.stick_side, StickSide::Left);
    assert_eq!(m.gyro.stick_merge, GyroStickMerge::Add);
    assert_eq!(m.gyro.stick_filter, 0.7);
    assert_eq!(m.gyro.stick_deadzone, 0.12);
    assert_eq!(m.gyro.stick_curve, 0.6);
    assert_eq!(m.gyro.stick_precision, 0.8);
    let g = &state.draft.as_ref().unwrap().current().gyro;
    assert_eq!(g.stick_side, StickSide::Left);
    assert_eq!(g.stick_merge, GyroStickMerge::Add);
    assert_eq!(g.stick_filter, 0.7);
    assert_eq!(g.stick_deadzone, 0.12);
    assert_eq!(g.stick_curve, 0.6);
    assert_eq!(g.stick_precision, 0.8);
    // Out-of-range slider values are clamped to the engine limits.
    let _ = update(
        &mut state,
        Message::Motion(MotionMessage::GyroStickCurve(9.0)),
    );
    assert_eq!(state.motion.as_ref().unwrap().gyro.stick_curve, 3.0);
    let _ = update(
        &mut state,
        Message::Motion(MotionMessage::GyroStickPrecision(2.0)),
    );
    assert_eq!(state.motion.as_ref().unwrap().gyro.stick_precision, 1.0);
}

#[test]
fn gyro_game_compensation_controls_apply_to_motion_and_draft() {
    // Game-channel compensation (variant 1, user request 2026-12-20):
    // sliders and presets must land in both MotionSettings and the draft.
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(Profile::default())),
        motion: Some(MotionSettings::from(&Profile::default())),
        ..Default::default()
    };
    for msg in [
        MotionMessage::GyroGameDeadzone(0.15),
        MotionMessage::GyroGameCurve(2.0),
    ] {
        let _ = update(&mut state, Message::Motion(msg));
    }
    let m = state.motion.as_ref().unwrap();
    assert_eq!(m.gyro.game_deadzone, 0.15);
    assert_eq!(m.gyro.game_curve, 2.0);
    let g = &state.draft.as_ref().unwrap().current().gyro;
    assert_eq!(g.game_deadzone, 0.15);
    assert_eq!(g.game_curve, 2.0);
    // A preset sets both fields at once.
    let _ = update(
        &mut state,
        Message::Motion(MotionMessage::GyroGamePreset(0.05, 1.0)),
    );
    let m = state.motion.as_ref().unwrap();
    assert_eq!(m.gyro.game_deadzone, 0.05);
    assert_eq!(m.gyro.game_curve, 1.0);
    assert_eq!(
        state.draft.as_ref().unwrap().current().gyro.game_deadzone,
        0.05
    );
    // Out-of-range values are clamped to the engine limits.
    let _ = update(
        &mut state,
        Message::Motion(MotionMessage::GyroGameDeadzone(0.9)),
    );
    let _ = update(
        &mut state,
        Message::Motion(MotionMessage::GyroGameCurve(0.1)),
    );
    let m = state.motion.as_ref().unwrap();
    assert_eq!(m.gyro.game_deadzone, 0.5);
    assert_eq!(m.gyro.game_curve, 1.0);
}
