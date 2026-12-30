use super::*;

#[test]
fn start_recording_requires_connected_device() {
    let mut state = FlyStation::default();
    let _ = update(&mut state, Message::Combos(CombosMessage::StartRecording));
    assert!(state.macro_recording.is_none());
    assert!(state
        .toasts
        .iter()
        .any(|t| t.text.contains("запись недоступна")));
}

#[test]
fn start_recording_opens_macros_panel() {
    let mut state = FlyStation {
        status: Some(connected_status()),
        draft: Some(ProfileDraft::new(Profile::default())),
        page: Page::Settings,
        ..Default::default()
    };
    let _ = update(&mut state, Message::Combos(CombosMessage::StartRecording));
    assert!(state.macro_recording.is_some());
    assert_eq!(state.page, Page::Mapping);
    assert_eq!(state.mapping_panel, MappingPanel::Combos);
}

#[test]
fn stop_recording_finalizes_into_draft_combo() {
    let mut state = recording_state();
    let _ = update(&mut state, Message::Combos(CombosMessage::StopRecording));
    assert!(state.macro_recording.as_ref().unwrap().finishing);
    let events = vec![
        InputEvent {
            seq: 1,
            timestamp_ms: 1100,
            button: "A".into(),
            pressed: true,
            analog: None,
        },
        InputEvent {
            seq: 2,
            timestamp_ms: 1180,
            button: "A".into(),
            pressed: false,
            analog: None,
        },
    ];
    let _ = update(&mut state, Message::MacroEventsLoaded(2, Ok(events)));
    assert!(state.macro_recording.is_none());
    let draft = state.draft.as_ref().unwrap();
    assert_eq!(draft.current().combos.len(), 1);
    let combo = &draft.current().combos[0];
    assert_eq!(combo.name, "макрос1");
    assert_eq!(combo.steps.len(), 3);
    assert_eq!(combo.repeat, 1);
    assert_eq!(state.combo_selected, Some(0));
    assert!(state
        .toasts
        .iter()
        .any(|t| t.text.contains("макрос записан")));
}

#[test]
fn empty_recording_does_not_create_combo() {
    let mut state = recording_state();
    let _ = update(&mut state, Message::Combos(CombosMessage::StopRecording));
    let _ = update(&mut state, Message::MacroEventsLoaded(2, Ok(vec![])));
    assert!(state.macro_recording.is_none());
    assert!(state.draft.as_ref().unwrap().current().combos.is_empty());
    assert!(state.toasts.iter().any(|t| t.text.contains("запись пуста")));
}

#[test]
fn cancel_recording_clears_state() {
    let mut state = recording_state();
    let _ = update(&mut state, Message::Combos(CombosMessage::CancelRecording));
    assert!(state.macro_recording.is_none());
    assert!(state.toasts.iter().any(|t| t.text.contains("отменена")));
}

#[test]
fn recording_error_stops_and_toasts() {
    let mut state = recording_state();
    let _ = update(
        &mut state,
        Message::MacroEventsLoaded(1, Err("сервис недоступен".into())),
    );
    assert!(state.macro_recording.is_none());
    assert!(state
        .toasts
        .iter()
        .any(|t| t.text.contains("запись прервана")));
}

#[test]
fn combo_key_capture_writes_step_code() {
    use input_engine::combos::ComboStep;
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(Profile::default())),
        ..Default::default()
    };
    let _ = update(&mut state, Message::Combos(CombosMessage::AddCombo));
    let _ = update(&mut state, Message::Combos(CombosMessage::CaptureKey(0, 0)));
    assert_eq!(state.combo_key_capture, Some((0, 0)));
    let _ = update(
        &mut state,
        Message::Combos(CombosMessage::KeyCaptured("KEY_T".into())),
    );
    assert!(state.combo_key_capture.is_none());
    let draft = state.draft.as_ref().unwrap();
    match &draft.current().combos[0].steps[0] {
        ComboStep::PressKey { code } => assert_eq!(code, "KEY_T"),
        other => panic!("ожидался PressKey, получен {other:?}"),
    }
    assert!(state
        .toasts
        .iter()
        .any(|t| t.text.contains("клавиша записана")));
}

#[test]
fn combo_button_capture_writes_step_code() {
    use input_engine::combos::ComboStep;
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(Profile::default())),
        status: Some(connected_status()),
        ..Default::default()
    };
    let _ = update(&mut state, Message::Combos(CombosMessage::AddCombo));
    // The PressButton step is appended at the end (index 3).
    let _ = update(
        &mut state,
        Message::Combos(CombosMessage::AddStep(
            0,
            combos::StepKindChoice::PressButton,
        )),
    );
    // The first request (since 0) only advances seq past the buffer history.
    let _ = update(
        &mut state,
        Message::Combos(CombosMessage::CaptureButton(0, 3)),
    );
    assert_eq!(state.combo_button_capture, Some((0, 3)));
    assert!(!state.combo_button_armed);
    let _ = update(
        &mut state,
        Message::ComboButtonEventsLoaded(
            1,
            Ok(vec![InputEvent {
                seq: 5,
                timestamp_ms: 100,
                button: "B".into(),
                pressed: true,
                analog: None,
            }]),
        ),
    );
    assert!(state.combo_button_armed);
    assert_eq!(state.combo_button_seq, 5);
    // A new press after armed writes the button into the step.
    let _ = update(
        &mut state,
        Message::ComboButtonEventsLoaded(
            1,
            Ok(vec![InputEvent {
                seq: 6,
                timestamp_ms: 200,
                button: "A".into(),
                pressed: true,
                analog: None,
            }]),
        ),
    );
    assert!(state.combo_button_capture.is_none());
    match &state.draft.as_ref().unwrap().current().combos[0].steps[3] {
        ComboStep::PressButton { code } => assert_eq!(code, "A"),
        other => panic!("ожидался PressButton, получен {other:?}"),
    }
    assert!(state
        .toasts
        .iter()
        .any(|t| t.text.contains("кнопка записана")));
}
