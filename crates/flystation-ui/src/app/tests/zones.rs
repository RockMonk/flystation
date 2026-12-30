use super::*;

#[test]
fn zone_mapping_editor_builds_engine_strings() {
    let mut p = Profile::default();
    p.analog
        .left_stick
        .zones
        .push(input_engine::analog::AnalogZone {
            name: "z1".into(),
            min: 0.2,
            max: 0.8,
            mappings: vec![],
            direction: input_engine::analog::ZoneDirection::Any,
        });
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(p)),
        analog_control: AnalogControl::LeftStick,
        ..Default::default()
    };
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::AddZoneMapping(0)),
    );
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::ZoneMappingKindChanged(
            0,
            0,
            analog::ZoneMappingKind::Mouse,
        )),
    );
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::ZoneMappingTargetChanged(
            0,
            0,
            "BTN_WHEEL_UP".into(),
        )),
    );
    assert_eq!(
        state
            .draft
            .as_ref()
            .unwrap()
            .current()
            .analog
            .left_stick
            .zones[0]
            .mappings,
        vec!["mouse:BTN_WHEEL_UP".to_string()]
    );
    // Limit of 3 mappings per zone.
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::AddZoneMapping(0)),
    );
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::AddZoneMapping(0)),
    );
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::AddZoneMapping(0)),
    );
    assert_eq!(
        state
            .draft
            .as_ref()
            .unwrap()
            .current()
            .analog
            .left_stick
            .zones[0]
            .mappings
            .len(),
        3
    );
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::DeleteZoneMapping(0, 1)),
    );
    assert_eq!(
        state
            .draft
            .as_ref()
            .unwrap()
            .current()
            .analog
            .left_stick
            .zones[0]
            .mappings
            .len(),
        2
    );
    assert!(
        state.draft.as_ref().unwrap().current().validate().is_ok(),
        "{:?}",
        state.draft.as_ref().unwrap().current().validate()
    );
}

#[test]
fn stick_to_mouse_is_per_stick_in_analog_editor() {
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(Profile::default())),
        analog_control: AnalogControl::LeftStick,
        ..Default::default()
    };
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::StickMouseEnabled(true)),
    );
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::StickMouseSensitivityX(2000.0)),
    );
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::SelectControl(AnalogControl::RightStick)),
    );
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::StickMouseSensitivityY(3000.0)),
    );
    let draft = state.draft.as_ref().unwrap().current().clone();
    assert!(draft.stick_to_mouse.left.enabled);
    assert_eq!(draft.stick_to_mouse.left.sensitivity_x, 2000.0);
    assert_eq!(draft.stick_to_mouse.left.sensitivity_y, 1000.0);
    assert!(!draft.stick_to_mouse.right.enabled);
    assert_eq!(draft.stick_to_mouse.right.sensitivity_x, 1000.0);
    assert_eq!(draft.stick_to_mouse.right.sensitivity_y, 3000.0);
    // Triggers do not touch stick→mouse.
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::SelectControl(AnalogControl::LeftTrigger)),
    );
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::StickMouseEnabled(true)),
    );
    let draft = state.draft.as_ref().unwrap().current();
    assert!(!draft.stick_to_mouse.right.enabled);
    assert!(draft.validate().is_ok());
}

#[test]
fn zone_mapping_editor_all_button_modes() {
    use input_engine::combos::Combo;
    use input_engine::profile::{Layer, RadialMenu, RadialSector};
    let mut p = Profile::default();
    p.layers.push(Layer {
        name: "aim".into(),
        map: Default::default(),
        activators: Default::default(),
        activator_bindings: Vec::new(),
        rumble: Default::default(),
    });
    p.combos.push(Combo {
        name: "reload".into(),
        steps: vec![input_engine::combos::ComboStep::PressKey {
            code: "KEY_R".into(),
        }],
        repeat: 1,
    });
    p.radial_menus.push(RadialMenu {
        name: "menu1".into(),
        sectors: vec![
            RadialSector {
                label: "a".into(),
                target: "key:KEY_A".into(),
            },
            RadialSector {
                label: "b".into(),
                target: "key:KEY_B".into(),
            },
        ],
    });
    p.analog
        .left_stick
        .zones
        .push(input_engine::analog::AnalogZone {
            name: "z1".into(),
            min: 0.2,
            max: 0.8,
            mappings: vec![],
            direction: input_engine::analog::ZoneDirection::Any,
        });
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(p)),
        analog_control: AnalogControl::LeftStick,
        ..Default::default()
    };
    let mappings = |state: &FlyStation| {
        state
            .draft
            .as_ref()
            .unwrap()
            .current()
            .analog
            .left_stick
            .zones[0]
            .mappings
            .clone()
    };
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::AddZoneMapping(0)),
    );
    assert_eq!(mappings(&state), vec!["key:KEY_A".to_string()]);
    // Turbo: the target is preserved on mode change, subtype and rate are editable.
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::ZoneMappingKindChanged(
            0,
            0,
            analog::ZoneMappingKind::Turbo,
        )),
    );
    assert_eq!(mappings(&state), vec!["turbo:10:key:KEY_A".to_string()]);
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::ZoneMappingTargetChanged(
            0,
            0,
            "KEY_R".into(),
        )),
    );
    assert_eq!(mappings(&state), vec!["turbo:10:key:KEY_R".to_string()]);
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::ZoneMappingSubKindChanged(
            0,
            0,
            analog::ZoneMappingKind::Button,
        )),
    );
    assert_eq!(mappings(&state), vec!["turbo:10:button:A".to_string()]);
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::ZoneMappingTargetChanged(0, 0, "B".into())),
    );
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::ZoneTurboRateChanged(0, 0, 20.0)),
    );
    assert_eq!(mappings(&state), vec!["turbo:20:button:B".to_string()]);
    // Toggle preserves Turbo's inner target.
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::ZoneMappingKindChanged(
            0,
            0,
            analog::ZoneMappingKind::Toggle,
        )),
    );
    assert_eq!(mappings(&state), vec!["toggle:button:B".to_string()]);
    // Chord: default pair, editing/adding/deleting targets.
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::ZoneMappingKindChanged(
            0,
            0,
            analog::ZoneMappingKind::Chord,
        )),
    );
    assert_eq!(
        mappings(&state),
        vec!["chord:key:KEY_LEFTCTRL+key:KEY_C".to_string()]
    );
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::ZoneChordTargetChanged(
            0,
            0,
            1,
            "KEY_V".into(),
        )),
    );
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::ZoneAddChordTarget(0, 0)),
    );
    assert_eq!(
        mappings(&state),
        vec!["chord:key:KEY_LEFTCTRL+key:KEY_V+key:KEY_A".to_string()]
    );
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::ZoneDeleteChordTarget(0, 0, 0)),
    );
    assert_eq!(
        mappings(&state),
        vec!["chord:key:KEY_V+key:KEY_A".to_string()]
    );
    // Named actions: the first existing macro/layer/menu.
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::ZoneMappingKindChanged(
            0,
            0,
            analog::ZoneMappingKind::Combo,
        )),
    );
    assert_eq!(mappings(&state), vec!["combo:reload".to_string()]);
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::ZoneMappingKindChanged(
            0,
            0,
            analog::ZoneMappingKind::Shift,
        )),
    );
    assert_eq!(mappings(&state), vec!["shift:aim".to_string()]);
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::ZoneMappingKindChanged(
            0,
            0,
            analog::ZoneMappingKind::Radial,
        )),
    );
    assert_eq!(mappings(&state), vec!["radial:menu1".to_string()]);
    // Zone rumble (owner request 2026-12-21): without any pattern the mode
    // cannot be selected (toast, mapping unchanged).
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::ZoneMappingKindChanged(
            0,
            0,
            analog::ZoneMappingKind::Rumble,
        )),
    );
    assert_eq!(mappings(&state), vec!["radial:menu1".to_string()]);
    // A library pattern makes it selectable; the first one becomes default.
    state.rumble_lib = vec![input_engine::rumble::RumblePattern {
        name: "recoil".into(),
        steps: vec![input_engine::rumble::RumbleStep::Rumble {
            left: 200,
            right: 200,
            left_trigger: 0,
            right_trigger: 0,
            duration_ms: 60,
        }],
        looped: true,
        description: None,
    }];
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::ZoneMappingKindChanged(
            0,
            0,
            analog::ZoneMappingKind::Rumble,
        )),
    );
    assert_eq!(mappings(&state), vec!["rumble:recoil".to_string()]);
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::ZoneMappingKindChanged(
            0,
            0,
            analog::ZoneMappingKind::GyroToggle,
        )),
    );
    assert_eq!(mappings(&state), vec!["gyro_toggle".to_string()]);
    assert!(
        state.draft.as_ref().unwrap().current().validate().is_ok(),
        "{:?}",
        state.draft.as_ref().unwrap().current().validate()
    );

    // Without macros in the profile the "Macro" mode cannot be selected (toast).
    let mut p2 = Profile::default();
    p2.analog
        .left_stick
        .zones
        .push(input_engine::analog::AnalogZone {
            name: "z1".into(),
            min: 0.2,
            max: 0.8,
            mappings: vec!["key:KEY_A".into()],
            direction: input_engine::analog::ZoneDirection::Any,
        });
    let mut state2 = FlyStation {
        draft: Some(ProfileDraft::new(p2)),
        analog_control: AnalogControl::LeftStick,
        ..Default::default()
    };
    let _ = update(
        &mut state2,
        Message::Analog(AnalogMessage::ZoneMappingKindChanged(
            0,
            0,
            analog::ZoneMappingKind::Combo,
        )),
    );
    assert_eq!(
        state2
            .draft
            .as_ref()
            .unwrap()
            .current()
            .analog
            .left_stick
            .zones[0]
            .mappings,
        vec!["key:KEY_A".to_string()]
    );
    assert!(!state2.toasts.is_empty());
}

#[test]
fn outer_deadzone_edits_and_keeps_gap_with_inner() {
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(Profile::default())),
        analog_control: AnalogControl::LeftTrigger,
        ..Default::default()
    };
    let outer_of = |s: &FlyStation| {
        s.draft
            .as_ref()
            .unwrap()
            .current()
            .analog
            .left_trigger
            .outer_deadzone
    };
    let inner_of = |s: &FlyStation| {
        s.draft
            .as_ref()
            .unwrap()
            .current()
            .analog
            .left_trigger
            .deadzone
    };
    // Right handle of the range slider -> outer 0.6.
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::OuterDeadzoneChanged(0.6)),
    );
    assert!((outer_of(&state) - 0.6).abs() < 1e-6);
    // The inner handle cannot cross the outer: min gap 0.01.
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::DeadzoneChanged(0.9)),
    );
    assert!(
        (inner_of(&state) - 0.59).abs() < 1e-6,
        "{}",
        inner_of(&state)
    );
    // The outer handle cannot cross the inner either.
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::OuterDeadzoneChanged(0.1)),
    );
    assert!(
        (outer_of(&state) - 0.60).abs() < 1e-6,
        "{}",
        outer_of(&state)
    );
    // Manual number entry routes to the outer deadzone too.
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::NumberEditStarted(
            NumberTarget::OuterDeadzone(AnalogControl::LeftTrigger),
        )),
    );
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::NumberTextChanged("0,8".into())),
    );
    let _ = update(&mut state, Message::Analog(AnalogMessage::NumberSubmitted));
    assert!((outer_of(&state) - 0.8).abs() < 1e-6);
    // The resulting profile is valid (outer > inner).
    assert!(state.draft.as_ref().unwrap().current().validate().is_ok());
}

#[test]
fn stick_filtering_edits_clamp_and_route() {
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(Profile::default())),
        analog_control: AnalogControl::RightStick,
        ..Default::default()
    };
    let filtering_of = |s: &FlyStation| {
        s.draft
            .as_ref()
            .unwrap()
            .current()
            .analog
            .right_stick
            .filtering
    };
    // Slider towards smooth.
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::StickFilteringChanged(0.7)),
    );
    assert!((filtering_of(&state) - 0.7).abs() < 1e-6);
    // Clamped to the engine limits.
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::StickFilteringChanged(5.0)),
    );
    assert_eq!(filtering_of(&state), 1.0);
    // Manual entry towards jitter (comma separator accepted).
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::NumberEditStarted(
            NumberTarget::StickFiltering(AnalogControl::RightStick),
        )),
    );
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::NumberTextChanged("-0,5".into())),
    );
    let _ = update(&mut state, Message::Analog(AnalogMessage::NumberSubmitted));
    assert!((filtering_of(&state) + 0.5).abs() < 1e-6);
    // Triggers have no filtering: the message is a no-op there.
    state.analog_control = AnalogControl::LeftTrigger;
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::StickFilteringChanged(0.9)),
    );
    assert!((filtering_of(&state) + 0.5).abs() < 1e-6);
    assert!(state.draft.as_ref().unwrap().current().validate().is_ok());
}

#[test]
fn number_edit_routes_to_analog_device_and_motion() {
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(Profile::default())),
        motion: Some(MotionSettings::from(&Profile::default())),
        ..Default::default()
    };
    // Analog deadzone: a comma as the separator is also accepted.
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::NumberEditStarted(NumberTarget::Deadzone(
            AnalogControl::RightStick,
        ))),
    );
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::NumberTextChanged("0,35".into())),
    );
    let _ = update(&mut state, Message::Analog(AnalogMessage::NumberSubmitted));
    assert!(
        (state
            .draft
            .as_ref()
            .unwrap()
            .current()
            .analog
            .right_stick
            .deadzone
            - 0.35)
            .abs()
            < 1e-6
    );
    // LED brightness: clamped to 0..100.
    let _ = update(
        &mut state,
        Message::Device(DeviceMessage::NumberEditStarted(
            NumberTarget::LedBrightness,
        )),
    );
    let _ = update(
        &mut state,
        Message::Device(DeviceMessage::NumberTextChanged("250".into())),
    );
    let _ = update(&mut state, Message::Device(DeviceMessage::NumberSubmitted));
    assert_eq!(state.led_brightness, 100.0);
    // Gyro sensitivity: manual entry up to 100 (engine limit).
    let _ = update(
        &mut state,
        Message::Motion(MotionMessage::NumberEditStarted(NumberTarget::GyroSensX)),
    );
    let _ = update(
        &mut state,
        Message::Motion(MotionMessage::NumberTextChanged("500".into())),
    );
    let _ = update(&mut state, Message::Motion(MotionMessage::NumberSubmitted));
    assert_eq!(state.motion.as_ref().unwrap().gyro.sensitivity_x, 100.0);
}

#[test]
fn number_edit_turbo_rate_clamps_to_engine_limit() {
    let mut p = Profile::default();
    p.layers[0].map.insert(
        "A".into(),
        Action::Turbo {
            code: "B".into(),
            rate_hz: 10,
        },
    );
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(p)),
        layout_selected: Some("A".into()),
        ..Default::default()
    };
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::NumberEditStarted(NumberTarget::TurboRate)),
    );
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::NumberTextChanged("99".into())),
    );
    let _ = update(&mut state, Message::Layout(LayoutMessage::NumberSubmitted));
    match &state.draft.as_ref().unwrap().current().layers[0].map["A"] {
        Action::Turbo { rate_hz, .. } => assert_eq!(*rate_hz, 50),
        other => panic!("ожидался Turbo, получен {other:?}"),
    }
}

#[test]
fn profile_loaded_never_overwrites_dirty_draft() {
    // Even a direct profile load response does not overwrite a dirty draft.
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(Profile::default())),
        ..Default::default()
    };
    state
        .draft
        .as_mut()
        .unwrap()
        .edit(|p| p.gyro.sensitivity_x = 9.0);
    let mut other = Profile::default();
    other.gyro.sensitivity_x = 3.0;
    let toml = other.to_toml().unwrap();
    // seq 0 == the current profile_seq of a fresh state.
    let _ = update(
        &mut state,
        Message::ProfileLoaded(0, Ok(("other".into(), toml, Some("other".into())))),
    );
    let draft = state.draft.as_ref().unwrap();
    assert!(draft.is_dirty());
    assert_eq!(draft.current().gyro.sensitivity_x, 9.0);
}
