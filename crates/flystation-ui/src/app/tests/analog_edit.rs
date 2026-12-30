use super::*;

#[test]
fn curve_preset_and_point_drag_edit_draft() {
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(Profile::default())),
        analog_control: AnalogControl::LeftStick,
        ..Default::default()
    };
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::ApplyCurvePreset(
            crate::pages::analog::CurvePreset::Custom,
        )),
    );
    fn points(state: &FlyStation) -> Vec<(f32, f32)> {
        match &state
            .draft
            .as_ref()
            .unwrap()
            .current()
            .analog
            .left_stick
            .curve
        {
            Curve::Custom { points } => points.clone(),
            other => panic!("ожидалась Custom, получен {other:?}"),
        }
    }
    assert_eq!(points(&state).len(), 7);
    // Dragging an interior point changes y, the endpoints are fixed.
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::CustomPointChanged(3, 0.8)),
    );
    assert!((points(&state)[3].1 - 0.8).abs() < 1e-6);
    let _ = update(
        &mut state,
        Message::Analog(AnalogMessage::CustomPointChanged(0, 0.9)),
    );
    assert_eq!(points(&state)[0], (0.0, 0.0));
    assert!(state.draft.as_ref().unwrap().current().validate().is_ok());
}

#[test]
fn inspector_rumble_overlay_binds_pattern_and_mode() {
    use input_engine::rumble::RumbleMode;
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(Profile::default())),
        layout_selected: Some("RB".into()),
        ..Default::default()
    };
    // Assigning a pattern on top of the mapping (default mode while_held).
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::SetRumblePattern(Some("recoil".into()))),
    );
    {
        let p = state.draft.as_ref().unwrap().current();
        let b = p.layers[0].rumble.get("RB").expect("привязка создана");
        assert_eq!(b.pattern, "recoil");
        assert_eq!(b.mode, RumbleMode::WhileHeld);
    }
    // Switching the mode.
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::SetRumbleMode(RumbleMode::Toggle)),
    );
    assert_eq!(
        state.draft.as_ref().unwrap().current().layers[0]
            .rumble
            .get("RB")
            .unwrap()
            .mode,
        RumbleMode::Toggle
    );
    // Remove the rumble.
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::SetRumblePattern(None)),
    );
    assert!(!state.draft.as_ref().unwrap().current().layers[0]
        .rumble
        .contains_key("RB"));
}

#[test]
fn draft_with_library_rumble_ref_validates_after_resolve() {
    use input_engine::rumble::{RumblePattern, RumbleStep};
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(Profile::default())),
        layout_selected: Some("RB".into()),
        ..Default::default()
    };
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::SetRumblePattern(Some("recoil".into()))),
    );
    // The draft stores the reference by name; without the library validate rejects it.
    assert!(state.draft.as_ref().unwrap().current().validate().is_err());
    state.rumble_lib = vec![RumblePattern {
        name: "recoil".into(),
        steps: vec![RumbleStep::Rumble {
            left: 200,
            right: 200,
            left_trigger: 0,
            right_trigger: 0,
            duration_ms: 60,
        }],
        looped: true,
        description: None,
    }];
    // Resolving the reference against the library makes the draft valid (the apply path).
    let resolved = resolved_profile(&state, state.draft.as_ref().unwrap().current());
    assert!(resolved.validate().is_ok());
    assert_eq!(resolved.rumble_patterns.len(), 1);
}

#[test]
fn rumble_patterns_editor_mutates_and_clamps() {
    use input_engine::rumble::{RumblePattern, RumbleStep};
    let mut state = FlyStation::default();
    // Add creates an editable pattern with a single rumble step.
    let _ = update(
        &mut state,
        Message::RumblePatterns(RumblePatternsMessage::Add),
    );
    assert_eq!(state.rumble_edit.as_ref().unwrap().steps.len(), 1);
    let _ = update(
        &mut state,
        Message::RumblePatterns(RumblePatternsMessage::AddPauseStep),
    );
    assert_eq!(state.rumble_edit.as_ref().unwrap().steps.len(), 2);
    // Strength: both motors equally, clamped to 255.
    let _ = update(
        &mut state,
        Message::RumblePatterns(RumblePatternsMessage::StrengthChanged(0, 300.0)),
    );
    match &state.rumble_edit.as_ref().unwrap().steps[0] {
        RumbleStep::Rumble { left, right, .. } => {
            assert_eq!(*left, 255);
            assert_eq!(*right, 255);
        }
        _ => panic!("ожидался шаг вибрации"),
    }
    // Duration is clamped to 10000.
    let _ = update(
        &mut state,
        Message::RumblePatterns(RumblePatternsMessage::DurationChanged(0, 50000.0)),
    );
    match &state.rumble_edit.as_ref().unwrap().steps[0] {
        RumbleStep::Rumble { duration_ms, .. } => assert_eq!(*duration_ms, 10_000),
        _ => panic!(),
    }
    // Loop, reorder, delete.
    let _ = update(
        &mut state,
        Message::RumblePatterns(RumblePatternsMessage::LoopChanged(true)),
    );
    assert!(state.rumble_edit.as_ref().unwrap().looped);
    let _ = update(
        &mut state,
        Message::RumblePatterns(RumblePatternsMessage::MoveStepDown(0)),
    );
    assert!(matches!(
        state.rumble_edit.as_ref().unwrap().steps[0],
        RumbleStep::Pause { .. }
    ));
    let _ = update(
        &mut state,
        Message::RumblePatterns(RumblePatternsMessage::DeleteStep(0)),
    );
    assert_eq!(state.rumble_edit.as_ref().unwrap().steps.len(), 1);
    // Select copies the pattern from the library.
    state.rumble_lib = vec![RumblePattern {
        name: "lib".into(),
        steps: vec![RumbleStep::Pause { ms: 5 }],
        looped: false,
        description: None,
    }];
    let _ = update(
        &mut state,
        Message::RumblePatterns(RumblePatternsMessage::Select(0)),
    );
    assert_eq!(state.rumble_sel, Some(0));
    assert_eq!(state.rumble_edit.as_ref().unwrap().name, "lib");
    // ToggleAdvanced switches the per-motor mode.
    let adv = state.rumble_advanced;
    let _ = update(
        &mut state,
        Message::RumblePatterns(RumblePatternsMessage::ToggleAdvanced),
    );
    assert_ne!(state.rumble_advanced, adv);
    // Description: set, Select carries it from the library, blank clears.
    let _ = update(
        &mut state,
        Message::RumblePatterns(RumblePatternsMessage::DescriptionChanged(
            "короткое описание".into(),
        )),
    );
    assert_eq!(
        state.rumble_edit.as_ref().unwrap().description.as_deref(),
        Some("короткое описание")
    );
    state.rumble_lib[0].description = Some("из библиотеки".into());
    let _ = update(
        &mut state,
        Message::RumblePatterns(RumblePatternsMessage::Select(0)),
    );
    assert_eq!(
        state.rumble_edit.as_ref().unwrap().description.as_deref(),
        Some("из библиотеки")
    );
    let _ = update(
        &mut state,
        Message::RumblePatterns(RumblePatternsMessage::DescriptionChanged("   ".into())),
    );
    assert!(state.rumble_edit.as_ref().unwrap().description.is_none());
}

#[test]
fn rumble_patterns_number_edit_clamps() {
    use input_engine::rumble::RumbleStep;
    let mut state = FlyStation::default();
    let _ = update(
        &mut state,
        Message::RumblePatterns(RumblePatternsMessage::Add),
    );
    let _ = update(
        &mut state,
        Message::RumblePatterns(RumblePatternsMessage::AddPauseStep),
    );
    // Strength: manual entry is clamped to 255.
    let _ = update(
        &mut state,
        Message::RumblePatterns(RumblePatternsMessage::NumberEditStarted(
            NumberTarget::RumblePatternStrength(0),
        )),
    );
    let _ = update(
        &mut state,
        Message::RumblePatterns(RumblePatternsMessage::NumberTextChanged("999".into())),
    );
    let _ = update(
        &mut state,
        Message::RumblePatterns(RumblePatternsMessage::NumberSubmitted),
    );
    match &state.rumble_edit.as_ref().unwrap().steps[0] {
        RumbleStep::Rumble { left, .. } => assert_eq!(*left, 255),
        _ => panic!(),
    }
    // Pause: manual entry is clamped to 60000 (step 1).
    let _ = update(
        &mut state,
        Message::RumblePatterns(RumblePatternsMessage::NumberEditStarted(
            NumberTarget::RumblePatternPause(1),
        )),
    );
    let _ = update(
        &mut state,
        Message::RumblePatterns(RumblePatternsMessage::NumberTextChanged("90000".into())),
    );
    let _ = update(
        &mut state,
        Message::RumblePatterns(RumblePatternsMessage::NumberSubmitted),
    );
    match &state.rumble_edit.as_ref().unwrap().steps[1] {
        RumbleStep::Pause { ms } => assert_eq!(*ms, 60_000),
        _ => panic!(),
    }
}

#[test]
fn number_edit_applies_and_clamps_to_engine_limits() {
    use input_engine::combos::ComboStep;
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(Profile::default())),
        ..Default::default()
    };
    let _ = update(&mut state, Message::Combos(CombosMessage::AddCombo));
    // Repeat: slider up to 100, manual entry up to 1000 (engine limit).
    let _ = update(
        &mut state,
        Message::Combos(CombosMessage::NumberEditStarted(NumberTarget::ComboRepeat(
            0,
        ))),
    );
    assert!(state.number_edit.is_some());
    let _ = update(
        &mut state,
        Message::Combos(CombosMessage::NumberTextChanged("5000".into())),
    );
    let _ = update(&mut state, Message::Combos(CombosMessage::NumberSubmitted));
    assert!(state.number_edit.is_none());
    assert_eq!(
        state.draft.as_ref().unwrap().current().combos[0].repeat,
        1000
    );
    // Pause: slider up to 10000, manual entry up to 60000.
    let _ = update(
        &mut state,
        Message::Combos(CombosMessage::NumberEditStarted(NumberTarget::ComboStep(
            0, 1,
        ))),
    );
    let _ = update(
        &mut state,
        Message::Combos(CombosMessage::NumberTextChanged("90000".into())),
    );
    let _ = update(&mut state, Message::Combos(CombosMessage::NumberSubmitted));
    match &state.draft.as_ref().unwrap().current().combos[0].steps[1] {
        ComboStep::Pause { ms } => assert_eq!(*ms, 60_000),
        other => panic!("ожидалась пауза, получен {other:?}"),
    }
    // Not a number → toast, the value does not change.
    let _ = update(
        &mut state,
        Message::Combos(CombosMessage::NumberEditStarted(NumberTarget::ComboRepeat(
            0,
        ))),
    );
    let _ = update(
        &mut state,
        Message::Combos(CombosMessage::NumberTextChanged("abc".into())),
    );
    let _ = update(&mut state, Message::Combos(CombosMessage::NumberSubmitted));
    assert_eq!(
        state.draft.as_ref().unwrap().current().combos[0].repeat,
        1000
    );
    assert!(state
        .toasts
        .iter()
        .any(|t| t.text.contains("введите число")));
}
