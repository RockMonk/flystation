use super::*;

#[test]
fn landing_is_mapping() {
    let state = FlyStation::default();
    assert_eq!(state.page, Page::Mapping);
    assert_eq!(state.mapping_panel, MappingPanel::Button);
    assert_eq!(nav_sections(&state)[state.nav_focus], NavSection::Buttons);
}

#[test]
fn set_panel_switches_inspector_and_stops_key_capture() {
    let mut state = FlyStation {
        layout_key_capture: true,
        ..Default::default()
    };
    let _ = update(&mut state, Message::SetPanel(MappingPanel::Combos));
    assert_eq!(state.mapping_panel, MappingPanel::Combos);
    assert!(!state.layout_key_capture);
}

#[test]
fn selecting_button_opens_button_panel() {
    let mut state = FlyStation {
        mapping_panel: MappingPanel::Radial,
        ..Default::default()
    };
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::SelectButton("A".into())),
    );
    assert_eq!(state.mapping_panel, MappingPanel::Button);
    assert_eq!(state.layout_selected.as_deref(), Some("A"));
}

#[test]
fn disclosure_toggles_flip_state() {
    let mut state = FlyStation::default();
    let _ = update(&mut state, Message::Layout(LayoutMessage::ToggleAdvanced));
    assert!(state.advanced_open);
    let _ = update(&mut state, Message::Analog(AnalogMessage::ToggleZones));
    assert!(state.zones_open);
    let _ = update(&mut state, Message::ToggleGyroAdvanced);
    assert!(state.gyro_advanced_open);
}

#[test]
fn bindings_toggle_and_search_open_list() {
    let mut state = FlyStation::default();
    let _ = update(&mut state, Message::ToggleBindings);
    assert!(state.bindings_open);
    let _ = update(&mut state, Message::ToggleBindings);
    assert!(!state.bindings_open);
    state.page = Page::Settings;
    let _ = update(&mut state, Message::FocusLayoutSearch);
    assert_eq!(state.page, Page::Mapping);
    assert!(state.bindings_open);
}

#[test]
fn sidebar_handle_resize_clamps_and_toggles() {
    use crate::widgets::sidebar_handle::SidebarHandleMessage;
    let mut state = FlyStation::default();
    let _ = update(
        &mut state,
        Message::SidebarHandle(SidebarHandleMessage::Resize(40.0)),
    );
    assert_eq!(
        state.app_settings.sidebar_width_px,
        crate::theme::SIDEBAR_MIN_W as u16
    );
    let _ = update(
        &mut state,
        Message::SidebarHandle(SidebarHandleMessage::Resize(999.0)),
    );
    assert_eq!(
        state.app_settings.sidebar_width_px,
        crate::theme::SIDEBAR_W as u16
    );
    let _ = update(
        &mut state,
        Message::SidebarHandle(SidebarHandleMessage::Toggle),
    );
    assert_eq!(
        state.app_settings.sidebar_width_px,
        crate::theme::SIDEBAR_MIN_W as u16
    );
    let _ = update(
        &mut state,
        Message::SidebarHandle(SidebarHandleMessage::Toggle),
    );
    assert_eq!(
        state.app_settings.sidebar_width_px,
        crate::theme::SIDEBAR_W as u16
    );
}

#[test]
fn radial_section_is_in_nav_and_activates_panel() {
    let mut state = FlyStation::default();
    assert!(nav_sections(&state).contains(&NavSection::Radial));
    let _ = activate_nav_section(&mut state, NavSection::Radial);
    assert_eq!(state.page, Page::Mapping);
    assert_eq!(state.mapping_panel, MappingPanel::Radial);
    assert!(section_is_active(&state, NavSection::Radial));
}

#[test]
fn first_tick_autostarts_daemon_only_once() {
    let mut state = FlyStation::default();
    let _ = update(&mut state, Message::Tick);
    assert!(state.daemon_autostart_done);
    assert!(state.daemon_starting);
    let _ = update(&mut state, Message::DaemonStarted(Ok(false)));
    assert!(!state.daemon_starting);
    // The daemon never responded, but there is no repeated autostart.
    let _ = update(&mut state, Message::Tick);
    assert!(!state.daemon_starting);
}

#[test]
fn daemon_started_success_clears_errors_and_toasts() {
    let mut state = FlyStation {
        draft_error: Some("сервис недоступен".into()),
        profiles_error: Some("сервис недоступен".into()),
        motion_error: Some("сервис недоступен".into()),
        daemon_starting: true,
        ..Default::default()
    };
    let _ = update(&mut state, Message::DaemonStarted(Ok(true)));
    assert!(!state.daemon_starting);
    assert!(state.draft_error.is_none());
    assert!(state.profiles_error.is_none());
    assert!(state.motion_error.is_none());
    assert!(state
        .toasts
        .iter()
        .any(|t| t.text.contains("сервис запущен")));
}

#[test]
fn daemon_started_failure_toasts_and_keeps_errors() {
    let mut state = FlyStation {
        draft_error: Some("сервис недоступен".into()),
        daemon_starting: true,
        ..Default::default()
    };
    let _ = update(
        &mut state,
        Message::DaemonStarted(Err("бинарник не найден".into())),
    );
    assert!(!state.daemon_starting);
    assert!(state.draft_error.is_some());
    assert!(state
        .toasts
        .iter()
        .any(|t| t.text.contains("не удалось запустить сервис")));
}

fn connected_status() -> DaemonStatus {
    DaemonStatus {
        protocol_version: 1,
        daemon_version: "test".into(),
        pid: 1,
        uptime_ms: 0,
        device_connected: true,
        device_path: None,
        device_kind: "flydigi-v1".into(),
        frames_hz: 0,
        polling_rate_hz: 0,
        output_device: "xinput".into(),
        virtual_pad_present: true,
        output_error: None,
        latency_p50_us: 0,
        latency_p95_us: 0,
        latency_max_us: 0,
    }
}

#[test]
fn xinput_status_is_detected_by_device_kind() {
    let mut state = FlyStation {
        status: Some(connected_status()),
        ..Default::default()
    };
    assert!(!is_xinput(&state));
    state.status.as_mut().unwrap().device_kind = "xinput".into();
    assert!(is_xinput(&state));
}

fn recording_state() -> FlyStation {
    let mut state = FlyStation {
        status: Some(connected_status()),
        draft: Some(ProfileDraft::new(Profile::default())),
        ..Default::default()
    };
    let _ = update(&mut state, Message::Combos(CombosMessage::StartRecording));
    // Start in the past — test events pass the time filter.
    if let Some(rec) = &mut state.macro_recording {
        rec.start_wall_ms = 1000;
    }
    state
}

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

#[test]
fn chord_editor_adds_changes_and_deletes_targets() {
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(Profile::default())),
        layout_selected: Some("M1".into()),
        ..Default::default()
    };
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::SetActionKind(ActionKindChoice::Chord)),
    );
    // Two targets by default (Ctrl+C).
    fn targets(state: &FlyStation) -> Vec<String> {
        match &state.draft.as_ref().unwrap().current().layers[0].map["M1"] {
            Action::Chord { targets } => targets.clone(),
            other => panic!("ожидался Chord, получен {other:?}"),
        }
    }
    assert_eq!(targets(&state).len(), 2);
    let _ = update(&mut state, Message::Layout(LayoutMessage::AddChordTarget));
    assert_eq!(targets(&state).len(), 3);
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::ChordTargetChanged(2, "KEY_V".into())),
    );
    assert_eq!(targets(&state)[2], "key:KEY_V");
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::ChordTargetKindChanged(
            2,
            layout::ChordTargetKind::Mouse,
        )),
    );
    assert_eq!(targets(&state)[2], "mouse:BTN_LEFT");
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::DeleteChordTarget(0)),
    );
    assert_eq!(targets(&state).len(), 2);
    assert!(state.draft.as_ref().unwrap().current().validate().is_ok());
}

#[test]
fn create_layer_copies_current_and_respects_limit() {
    use input_engine::layers::MAX_LAYERS;
    let mut p = Profile::default();
    p.layers[0].map.insert(
        "M1".into(),
        Action::Key {
            code: "KEY_A".into(),
        },
    );
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(p)),
        ..Default::default()
    };
    // Creation copies the current layer's bindings and switches to the new one.
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::NewLayerNameChanged("aim".into())),
    );
    let _ = update(&mut state, Message::Layout(LayoutMessage::CreateLayer));
    {
        let d = state.draft.as_ref().unwrap();
        assert_eq!(d.current().layers.len(), 2);
        assert_eq!(d.current().layers[1].name, "aim");
        assert_eq!(
            d.current().layers[1].map["M1"],
            Action::Key {
                code: "KEY_A".into()
            }
        );
        assert!(d.current().validate().is_ok());
    }
    assert_eq!(state.layout_layer.as_deref(), Some("aim"));
    assert!(state.layout_new_layer.is_empty());
    // A duplicate name is refused.
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::NewLayerNameChanged("aim".into())),
    );
    let _ = update(&mut state, Message::Layout(LayoutMessage::CreateLayer));
    assert_eq!(state.draft.as_ref().unwrap().current().layers.len(), 2);
    assert!(state
        .toasts
        .iter()
        .any(|t| t.text.contains("уже существует")));
    // t6: at MAX_LAYERS the creation is refused (the draft stays appliable).
    state.draft.as_mut().unwrap().edit(|p| {
        while p.layers.len() < MAX_LAYERS {
            let mut l = p.layers[0].clone();
            l.name = format!("L{}", p.layers.len());
            p.layers.push(l);
        }
    });
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::NewLayerNameChanged("extra".into())),
    );
    let _ = update(&mut state, Message::Layout(LayoutMessage::CreateLayer));
    let d = state.draft.as_ref().unwrap();
    assert_eq!(d.current().layers.len(), MAX_LAYERS);
    assert!(d.current().validate().is_ok());
    assert!(state
        .toasts
        .iter()
        .any(|t| t.text.contains(&format!("слоёв не больше {MAX_LAYERS}"))));
}

#[test]
fn delete_layer_refuses_while_shift_refs_exist() {
    use input_engine::analog::{AnalogZone, ZoneDirection};
    let mut p = Profile::default();
    // base: M1 holds the "aim" layer.
    p.layers[0].map.insert(
        "M1".into(),
        Action::Shift {
            layer: "aim".into(),
        },
    );
    let mut aim = p.layers[0].clone();
    aim.name = "aim".into();
    aim.map.clear();
    p.layers.push(aim);
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(p)),
        layout_layer: Some("aim".into()),
        ..Default::default()
    };
    // t6: a button Shift reference refuses the deletion and is named in the toast.
    let _ = update(&mut state, Message::Layout(LayoutMessage::DeleteLayer));
    assert_eq!(state.draft.as_ref().unwrap().current().layers.len(), 2);
    assert!(state
        .toasts
        .iter()
        .any(|t| t.text.contains("используется") && t.text.contains("M1")));
    // Drop the button reference, add a zone one — still refused.
    state.draft.as_mut().unwrap().edit(|p| {
        p.layers[0].map.remove("M1");
        p.analog.left_stick.zones.push(AnalogZone {
            name: "z".into(),
            min: 0.9,
            max: 1.0,
            mappings: vec!["shift:aim".into()],
            direction: ZoneDirection::Any,
        });
    });
    let _ = update(&mut state, Message::Layout(LayoutMessage::DeleteLayer));
    assert_eq!(state.draft.as_ref().unwrap().current().layers.len(), 2);
    assert!(state.toasts.iter().any(|t| t.text.contains("зона z")));
    // No references left — the deletion succeeds and the draft stays valid.
    state.draft.as_mut().unwrap().edit(|p| {
        p.analog.left_stick.zones.clear();
    });
    let _ = update(&mut state, Message::Layout(LayoutMessage::DeleteLayer));
    let d = state.draft.as_ref().unwrap();
    assert_eq!(d.current().layers.len(), 1);
    assert!(d.current().validate().is_ok());
    assert_eq!(state.layout_layer, None);
    // The base layer itself cannot be deleted.
    let _ = update(&mut state, Message::Layout(LayoutMessage::DeleteLayer));
    assert_eq!(state.draft.as_ref().unwrap().current().layers.len(), 1);
    assert!(state
        .toasts
        .iter()
        .any(|t| t.text.contains("базовый слой удалить нельзя")));
}

#[test]
fn activator_bindings_add_edit_guard_and_delete() {
    use input_engine::activators::ActivatorKind;
    let mut p = Profile::default();
    p.layers[0].map.insert(
        "M1".into(),
        Action::Key {
            code: "KEY_A".into(),
        },
    );
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(p)),
        layout_selected: Some("M1".into()),
        ..Default::default()
    };
    let bindings = |state: &FlyStation| {
        state.draft.as_ref().unwrap().current().layers[0]
            .activator_bindings
            .clone()
    };
    // Adding: the first free kind is Single, default action KEY_A.
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::AddActivatorBinding),
    );
    assert_eq!(bindings(&state).len(), 1);
    assert_eq!(bindings(&state)[0].kind, ActivatorKind::Single);
    assert_eq!(
        bindings(&state)[0].action,
        Action::Key {
            code: "KEY_A".into()
        }
    );
    // Binding action: Button B + Turbo rate via kind change.
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::BindingActionKind(
            0,
            ActionKindChoice::Button,
        )),
    );
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::BindingTargetChanged(0, "B".into())),
    );
    assert_eq!(
        bindings(&state)[0].action,
        Action::Button { code: "B".into() }
    );
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::BindingActivatorKind(
            0,
            ActivatorKind::Double,
        )),
    );
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::BindingWindow(0, 400.0)),
    );
    assert_eq!(bindings(&state)[0].kind, ActivatorKind::Double);
    assert_eq!(bindings(&state)[0].window_ms, 400);
    // The second binding gets the next free kind (Single).
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::AddActivatorBinding),
    );
    assert_eq!(bindings(&state).len(), 2);
    assert_eq!(bindings(&state)[1].kind, ActivatorKind::Single);
    // Duplicate kinds are forbidden: trying to switch the second back to Double — a toast, no changes.
    let toasts_before = state.toasts.len();
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::BindingActivatorKind(
            1,
            ActivatorKind::Double,
        )),
    );
    assert_eq!(bindings(&state)[1].kind, ActivatorKind::Single);
    assert!(state.toasts.len() > toasts_before);
    // The legacy activator of the main action also will not let Double be taken.
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::ActivatorKind(ActivatorKind::Double)),
    );
    assert!(state.toasts.iter().any(|t| t.text.contains("уже назначен")));
    assert!(state.draft.as_ref().unwrap().current().validate().is_ok());
    // Deleting the binding.
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::DeleteActivatorBinding(0)),
    );
    assert_eq!(bindings(&state).len(), 1);
    assert_eq!(bindings(&state)[0].kind, ActivatorKind::Single);
    assert!(state.draft.as_ref().unwrap().current().validate().is_ok());
}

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

#[test]
fn log_toggle_opens_and_closes() {
    let mut state = FlyStation::default();
    assert!(!state.app_log_open);
    let _ = update(&mut state, Message::Settings(SettingsMessage::ToggleLog));
    assert!(state.app_log_open);
    let _ = update(&mut state, Message::Settings(SettingsMessage::ToggleLog));
    assert!(!state.app_log_open);
}

#[test]
fn service_op_done_clears_busy_and_toasts() {
    let mut state = FlyStation {
        service_busy: true,
        daemon_starting: true,
        draft_error: Some("сервис недоступен".into()),
        ..Default::default()
    };
    let _ = update(
        &mut state,
        Message::ServiceOpDone(Ok("сервис установлен и запущен".into())),
    );
    assert!(!state.service_busy);
    assert!(!state.daemon_starting);
    assert!(state.draft_error.is_none());
    assert!(state
        .toasts
        .iter()
        .any(|t| t.text.contains("сервис установлен")));
    let _ = update(
        &mut state,
        Message::ServiceOpDone(Err("systemctl недоступен".into())),
    );
    assert!(state
        .toasts
        .iter()
        .any(|t| t.text.contains("ошибка операции с сервисом")));
}

#[test]
fn navigate_profiles_clears_profiles_error() {
    let mut state = FlyStation {
        profiles_error: Some("сервис недоступен".into()),
        page: Page::Settings,
        ..Default::default()
    };
    let _ = update(&mut state, Message::Navigate(Page::Profiles));
    assert_eq!(state.page, Page::Profiles);
    assert!(state.profiles_error.is_none());
}

#[test]
fn device_and_profiles_are_separate_tabs_with_single_highlight() {
    // Redesign regression: "Device" and "Profiles" used to share
    // a single Page::Overview, and highlighting depended on nav_focus —
    // one tab stayed highlighted when the other was selected.
    let mut state = FlyStation::default();
    let _ = update(&mut state, Message::ActivateSection(NavSection::Profiles));
    assert_eq!(state.page, Page::Profiles);
    assert!(section_is_active(&state, NavSection::Profiles));
    assert!(!section_is_active(&state, NavSection::Device));
    // The focus ring follows the mouse click.
    let sections = nav_sections(&state);
    assert_eq!(
        sections[state.nav_focus],
        NavSection::Profiles,
        "nav_focus должен следовать за выбранной секцией"
    );
    let _ = update(&mut state, Message::ActivateSection(NavSection::Device));
    assert_eq!(state.page, Page::Overview);
    assert!(section_is_active(&state, NavSection::Device));
    assert!(!section_is_active(&state, NavSection::Profiles));
}

#[test]
fn polling_rate_done_toasts_result() {
    let mut state = FlyStation::default();
    let _ = update(&mut state, Message::PollingRateDone(Ok(())));
    assert!(state
        .toasts
        .iter()
        .any(|t| t.text.contains("Частота опроса")));
    let _ = update(
        &mut state,
        Message::PollingRateDone(Err("отказ демона".into())),
    );
    assert!(state
        .toasts
        .iter()
        .any(|t| t.text.contains("не изменилась")));
}

fn backdate_toast_anim(state: &mut FlyStation, elapsed_ms: u64) {
    state.toast_anim.since_ms = macro_recorder::now_wall_ms().saturating_sub(elapsed_ms);
}

#[test]
fn toasts_expire_after_ttl_and_dismiss_by_cross() {
    let mut state = FlyStation::default();
    push_toast(&mut state, "профиль применён: test".into());
    assert_eq!(state.toasts.len(), 1);
    assert_eq!(state.toast_anim.phase, ToastPhase::Entering);
    backdate_toast_anim(&mut state, TOAST_ENTER_MS + 1);
    let _ = update(&mut state, Message::ToastTick);
    assert_eq!(state.toast_anim.phase, ToastPhase::Holding);
    assert!(toast_offset_y(&state).abs() < 0.001);

    // The cross starts the upward slide-out, then removes the toast.
    let _ = update(&mut state, Message::DismissToast(0));
    assert_eq!(state.toast_anim.phase, ToastPhase::Leaving);
    backdate_toast_anim(&mut state, TOAST_LEAVE_MS + 1);
    let _ = update(&mut state, Message::ToastTick);
    assert!(state.toasts.is_empty());
    assert_eq!(state.toast_anim.phase, ToastPhase::Idle);

    // Auto-dismiss after the toast's TTL.
    push_toast(&mut state, "старый тост".into());
    backdate_toast_anim(&mut state, TOAST_ENTER_MS + 1);
    let _ = update(&mut state, Message::ToastTick);
    assert_eq!(state.toast_anim.phase, ToastPhase::Holding);
    let ttl = state.toasts[0].ttl_ms;
    backdate_toast_anim(&mut state, ttl + 1);
    let _ = update(&mut state, Message::ToastTick);
    assert_eq!(state.toast_anim.phase, ToastPhase::Leaving);
    backdate_toast_anim(&mut state, TOAST_LEAVE_MS + 1);
    let _ = update(&mut state, Message::ToastTick);
    assert!(state.toasts.is_empty());
    assert_eq!(state.toast_anim.phase, ToastPhase::Idle);
}

#[test]
fn new_toast_slides_current_out_and_shows_queue_one_at_a_time() {
    let mut state = FlyStation::default();
    push_toast(&mut state, "первый".into());
    // Mid-slide-in the notification is between below (1) and in-place (0).
    backdate_toast_anim(&mut state, TOAST_ENTER_MS / 2);
    let mid = toast_offset_y(&state);
    assert!(mid > 0.0 && mid < 1.0, "mid offset: {mid}");
    backdate_toast_anim(&mut state, TOAST_ENTER_MS + 1);
    let _ = update(&mut state, Message::ToastTick);
    assert_eq!(state.toast_anim.phase, ToastPhase::Holding);

    // A new notification arrives: the visible one leaves upward immediately,
    // the new one waits in the queue.
    push_toast(&mut state, "второй".into());
    assert_eq!(state.toasts.len(), 2);
    assert_eq!(state.toasts[0].text, "первый");
    assert_eq!(state.toast_anim.phase, ToastPhase::Leaving);

    backdate_toast_anim(&mut state, TOAST_LEAVE_MS + 1);
    let _ = update(&mut state, Message::ToastTick);
    assert_eq!(state.toasts.len(), 1);
    assert_eq!(state.toasts[0].text, "второй");
    assert_eq!(state.toast_anim.phase, ToastPhase::Entering);

    backdate_toast_anim(&mut state, TOAST_ENTER_MS + 1);
    let _ = update(&mut state, Message::ToastTick);
    assert_eq!(state.toast_anim.phase, ToastPhase::Holding);
    // The last queued toast holds for its full TTL.
    backdate_toast_anim(&mut state, TOAST_TTL_DEFAULT_MS / 2);
    let _ = update(&mut state, Message::ToastTick);
    assert_eq!(state.toast_anim.phase, ToastPhase::Holding);
}

#[test]
fn queued_toasts_cycle_quickly_in_order() {
    let mut state = FlyStation::default();
    push_toast(&mut state, "один".into());
    push_toast(&mut state, "два".into());
    push_toast(&mut state, "три".into());
    assert_eq!(state.toasts.len(), 3);
    assert_eq!(state.toast_anim.phase, ToastPhase::Leaving);

    // First leaves, second enters.
    backdate_toast_anim(&mut state, TOAST_LEAVE_MS + 1);
    let _ = update(&mut state, Message::ToastTick);
    assert_eq!(state.toasts[0].text, "два");
    assert_eq!(state.toast_anim.phase, ToastPhase::Entering);
    backdate_toast_anim(&mut state, TOAST_ENTER_MS + 1);
    let _ = update(&mut state, Message::ToastTick);
    assert_eq!(state.toast_anim.phase, ToastPhase::Holding);

    // With more queued, the hold is the short queue dwell, not the full TTL.
    backdate_toast_anim(&mut state, TOAST_QUEUE_DWELL_MS + 1);
    let _ = update(&mut state, Message::ToastTick);
    assert_eq!(state.toast_anim.phase, ToastPhase::Leaving);
    backdate_toast_anim(&mut state, TOAST_LEAVE_MS + 1);
    let _ = update(&mut state, Message::ToastTick);
    assert_eq!(state.toasts.len(), 1);
    assert_eq!(state.toasts[0].text, "три");
    assert_eq!(state.toast_anim.phase, ToastPhase::Entering);
}

#[test]
fn action_toast_is_not_preempted_by_new_toast() {
    let mut state = FlyStation::default();
    push_toast_kind(
        &mut state,
        ToastKind::Warning,
        "пауза".into(),
        TOAST_TTL_DEFAULT_MS,
        Some(ToastAction::UnmuteOutput),
    );
    backdate_toast_anim(&mut state, TOAST_ENTER_MS + 1);
    let _ = update(&mut state, Message::ToastTick);
    assert_eq!(state.toast_anim.phase, ToastPhase::Holding);

    push_toast(&mut state, "другое".into());
    assert_eq!(state.toasts.len(), 2);
    assert_eq!(state.toasts[0].text, "пауза");
    // The action toast keeps its full TTL and does not slide out early.
    assert_eq!(state.toast_anim.phase, ToastPhase::Holding);
    backdate_toast_anim(&mut state, TOAST_TTL_DEFAULT_MS - 100);
    let _ = update(&mut state, Message::ToastTick);
    assert_eq!(state.toast_anim.phase, ToastPhase::Holding);
    backdate_toast_anim(&mut state, TOAST_TTL_DEFAULT_MS + 1);
    let _ = update(&mut state, Message::ToastTick);
    assert_eq!(state.toast_anim.phase, ToastPhase::Leaving);
    backdate_toast_anim(&mut state, TOAST_LEAVE_MS + 1);
    let _ = update(&mut state, Message::ToastTick);
    assert_eq!(state.toasts[0].text, "другое");
    assert_eq!(state.toast_anim.phase, ToastPhase::Entering);
}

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
fn service_op_done_preserves_dirty_draft() {
    // Audit stage 4 (item 25): a service operation must not silently lose
    // unsaved draft edits by reloading the profile.
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(Profile::default())),
        service_busy: true,
        ..Default::default()
    };
    let original = state.draft.as_ref().unwrap().current().gyro.sensitivity_x;
    state
        .draft
        .as_mut()
        .unwrap()
        .edit(|p| p.gyro.sensitivity_x = original + 7.0);
    assert!(state.draft.as_ref().unwrap().is_dirty());
    let _ = update(
        &mut state,
        Message::ServiceOpDone(Ok("сервис установлен и запущен".into())),
    );
    let draft = state.draft.as_ref().unwrap();
    assert!(
        draft.is_dirty(),
        "правка черновика потеряна сервисной операцией"
    );
    assert_eq!(draft.current().gyro.sensitivity_x, original + 7.0);
    assert!(state
        .toasts
        .iter()
        .any(|t| t.text.contains("не перезагружен")));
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

#[test]
fn native_apply_toasts_count_of_ignored_pad_bindings() {
    // Native (прямой) output semantics (user request 2026-12-20): pad→pad
    // bindings cannot take effect; Apply must say how many are ignored.
    let mut profile = Profile {
        output_device: "native".into(),
        ..Profile::default()
    };
    let base = profile.layers.first().unwrap().name.clone();
    let layer = profile.layers.iter_mut().find(|l| l.name == base).unwrap();
    layer.map.insert(
        "A".into(),
        input_engine::profile::Action::Button { code: "B".into() },
    );
    layer.map.insert(
        "X".into(),
        input_engine::profile::Action::Key {
            code: "KEY_SPACE".into(),
        },
    );
    layer.map.insert(
        "Y".into(),
        input_engine::profile::Action::Chord {
            targets: vec!["button:RB".into(), "key:KEY_E".into()],
        },
    );
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(profile)),
        ..Default::default()
    };
    let _ = update(&mut state, Message::ProfileApplied(Ok("default".into())));
    assert!(
        state.toasts.iter().any(|t| t
            .text
            .contains("2 назначений на кнопки геймпада не работают")),
        "toasts: {:?}",
        state.toasts.iter().map(|t| &t.text).collect::<Vec<_>>()
    );
}

#[test]
fn profile_applied_marks_applied_not_saved() {
    // User request 2026-12-20: Apply ≠ Save. After Apply the draft is APPLIED
    // (needs_apply false) but still UNSAVED (is_dirty true) and undo is kept,
    // so Save/Discard stay available and Apply disables until the next edit.
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(Profile::default())),
        ..Default::default()
    };
    state
        .draft
        .as_mut()
        .unwrap()
        .edit(|p| p.gyro.sensitivity_x = 11.0);
    assert!(state.draft.as_ref().unwrap().is_dirty());
    assert!(state.draft.as_ref().unwrap().needs_apply());
    let _ = update(&mut state, Message::ProfileApplied(Ok("default".into())));
    let draft = state.draft.as_ref().unwrap();
    assert!(!draft.needs_apply(), "apply сделал черновик применённым");
    assert!(
        draft.is_dirty(),
        "apply НЕ сохраняет — правки ещё не сохранены"
    );
    assert!(draft.can_undo(), "undo сохраняется после apply");
    assert_eq!(draft.current().gyro.sensitivity_x, 11.0);
}

#[test]
fn profile_saved_keeps_needs_apply() {
    // User request 2026-12-20: Save persists to disk but does NOT apply, so the
    // Apply button must remain available after saving (the old bug hid it).
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(Profile::default())),
        ..Default::default()
    };
    state
        .draft
        .as_mut()
        .unwrap()
        .edit(|p| p.gyro.sensitivity_x = 12.0);
    let _ = update(
        &mut state,
        Message::ProfileSaved(Ok(("default".into(), Some("default".into())))),
    );
    let draft = state.draft.as_ref().unwrap();
    assert!(!draft.is_dirty(), "save снял флаг несохранённых правок");
    assert!(
        draft.needs_apply(),
        "save НЕ применяет — Apply всё ещё нужен"
    );
}

#[test]
fn save_then_apply_clears_both_flags() {
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(Profile::default())),
        ..Default::default()
    };
    state
        .draft
        .as_mut()
        .unwrap()
        .edit(|p| p.gyro.sensitivity_x = 13.0);
    let _ = update(
        &mut state,
        Message::ProfileSaved(Ok(("default".into(), Some("default".into())))),
    );
    let _ = update(&mut state, Message::ProfileApplied(Ok("default".into())));
    let draft = state.draft.as_ref().unwrap();
    assert!(!draft.is_dirty());
    assert!(!draft.needs_apply());
}

#[test]
fn apply_then_save_clears_both_flags() {
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(Profile::default())),
        ..Default::default()
    };
    state
        .draft
        .as_mut()
        .unwrap()
        .edit(|p| p.gyro.sensitivity_x = 14.0);
    let _ = update(&mut state, Message::ProfileApplied(Ok("default".into())));
    assert!(state.draft.as_ref().unwrap().is_dirty());
    let _ = update(
        &mut state,
        Message::ProfileSaved(Ok(("default".into(), Some("default".into())))),
    );
    let draft = state.draft.as_ref().unwrap();
    assert!(!draft.is_dirty());
    assert!(!draft.needs_apply());
}

#[test]
fn revert_after_apply_restores_saved_and_needs_apply() {
    // Apply does not save: Discard after Apply rolls back to the SAVED baseline
    // (pre-edit), which then differs from what the daemon runs → needs apply.
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(Profile::default())),
        ..Default::default()
    };
    let original = state.draft.as_ref().unwrap().current().gyro.sensitivity_x;
    state
        .draft
        .as_mut()
        .unwrap()
        .edit(|p| p.gyro.sensitivity_x = 15.0);
    let _ = update(&mut state, Message::ProfileApplied(Ok("default".into())));
    let _ = update(&mut state, Message::DraftRevert);
    let draft = state.draft.as_ref().unwrap();
    assert_eq!(draft.current().gyro.sensitivity_x, original);
    assert!(!draft.is_dirty(), "сброс вернул сохранённый профиль");
    assert!(
        draft.needs_apply(),
        "сохранённый профиль отличается от применённого"
    );
}

#[test]
fn devices_loaded_updates_state_and_ignores_stale() {
    let mut state = FlyStation::default();
    let pads = vec![
        flystation_ipc::DeviceSummary {
            id: "a".into(),
            kind: "flydigi-v1".into(),
            label: "Vader".into(),
            vid: 0x04b4,
            pid: 0x2412,
            active: true,
        },
        flystation_ipc::DeviceSummary {
            id: "b".into(),
            kind: "xinput".into(),
            label: "XInput".into(),
            vid: 0x045e,
            pid: 0x028e,
            active: false,
        },
    ];
    // Bump the seq as devices_task would; the matching response applies.
    state.devices_seq = 1;
    let _ = update(
        &mut state,
        Message::DevicesLoaded(1, Ok((pads.clone(), Some("a".into())))),
    );
    assert_eq!(state.devices.len(), 2);
    assert_eq!(state.selected_device.as_deref(), Some("a"));
    assert!(!state.devices_in_flight);
    // A stale seq (below the current one) is ignored.
    let _ = update(&mut state, Message::DevicesLoaded(0, Ok((vec![], None))));
    assert_eq!(
        state.devices.len(),
        2,
        "stale seq не должен затирать список"
    );
}

#[test]
fn devices_loaded_error_keeps_single_device_ui() {
    // Old daemon without ListDevices: no switcher, no toast spam.
    let mut state = FlyStation::default();
    let _ = update(
        &mut state,
        Message::DevicesLoaded(0, Err("неизвестный запрос".into())),
    );
    assert!(state.devices.is_empty());
    assert!(state.toasts.is_empty());
}

#[test]
fn device_selected_error_toasts() {
    let mut state = FlyStation::default();
    let _ = update(
        &mut state,
        Message::DeviceSelected(Err("устройство не найдено".into())),
    );
    assert!(state
        .toasts
        .iter()
        .any(|t| t.text.contains("не удалось переключить геймпад")));
}

#[test]
fn topbar_renders_device_switcher_with_two_pads() {
    // Constructing the topbar with a populated multi-pad list must not panic
    // (the switcher pick_list, active marker and handle disambiguation).
    let mut state = FlyStation {
        status: Some(connected_status()),
        window_width: 1400.0,
        ..Default::default()
    };
    state.devices = vec![
        flystation_ipc::DeviceSummary {
            id: "/dev/hidraw3".into(),
            kind: "flydigi-v1".into(),
            label: "Vader 4 Pro".into(),
            vid: 0x04b4,
            pid: 0x2412,
            active: true,
        },
        flystation_ipc::DeviceSummary {
            id: "/dev/input/event9".into(),
            kind: "xinput".into(),
            label: "XInput Controller".into(),
            vid: 0x045e,
            pid: 0x028e,
            active: false,
        },
    ];
    let _ = super::view_chrome::topbar(&state);
    // Pinned selection also constructs.
    state.selected_device = Some("/dev/input/event9".into());
    let _ = super::view_chrome::topbar(&state);
}

fn sample_live() -> LiveState {
    LiveState {
        buttons: vec!["A".into()],
        hat: "center".into(),
        lx: 0,
        ly: 0,
        rx: 0,
        ry: 0,
        lt: 0,
        rt: 0,
        gyro: [0.0; 3],
        accel: [0.0; 3],
        battery: None,
        active_layer: "base".into(),
        timestamp_ms: 1,
        radial_menu: None,
    }
}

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

#[test]
fn draft_retarget_rebinds_xinput_profile_to_connected_v1() {
    // User request 2026-12-20: a profile created while the pad was in
    // XInput mode (device="xinput") must be re-bindable after switching
    // the pad to DInput — instead of the "save only" dead end.
    let xinput_profile = Profile {
        device: "xinput".into(),
        ..Profile::default()
    };
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(xinput_profile)),
        ..Default::default()
    };
    // No device connected: nothing to bind to, the draft stays as is.
    let _ = update(&mut state, Message::DraftRetarget);
    assert_eq!(state.draft.as_ref().unwrap().current().device, "xinput");
    // V1 connected without device info yet: the family default.
    state.status = Some(connected_status());
    let _ = update(&mut state, Message::DraftRetarget);
    let draft = state.draft.as_ref().unwrap();
    assert_eq!(draft.current().device, "vader4pro");
    assert!(
        draft.is_dirty(),
        "retarget is a draft edit: Save/Apply needed"
    );
    assert!(state.toasts.iter().any(|t| t.text.contains("привязан")));
    // With the exact model known (Vader 2, device_type 20) the profile
    // is bound to the model, not the generic family default.
    state.device_info = Some(flystation_ipc::DeviceInfo {
        device_type: 20,
        firmware: 0,
        battery: 0,
        cpu: 0,
        connection: 0,
        sensor: 0,
        mac: [0; 4],
    });
    let _ = update(&mut state, Message::DraftRetarget);
    assert_eq!(state.draft.as_ref().unwrap().current().device, "vader2");
}

#[test]
fn retarget_preview_loads_foreign_profile_into_draft() {
    let foreign = Profile {
        name: "foreign".into(),
        device: "xinput".into(),
        ..Profile::default()
    };
    let mut state = FlyStation {
        status: Some(connected_status()),
        draft: Some(ProfileDraft::new(Profile::default())),
        preview_profile: Some(foreign),
        preview_stem: Some("foreign".into()),
        ..Default::default()
    };
    let _ = update(
        &mut state,
        Message::Profiles(ProfilesMessage::RetargetPreview),
    );
    let draft = state.draft.as_ref().unwrap();
    assert_eq!(draft.current().name, "foreign");
    assert_eq!(draft.current().device, "vader4pro");
    assert!(state.preview_profile.is_none());
    assert!(state.preview_stem.is_none());
}

#[test]
fn retarget_preview_protects_dirty_draft() {
    let foreign = Profile {
        name: "foreign".into(),
        device: "xinput".into(),
        ..Profile::default()
    };
    let mut state = FlyStation {
        status: Some(connected_status()),
        draft: Some(ProfileDraft::new(Profile::default())),
        preview_profile: Some(foreign),
        preview_stem: Some("foreign".into()),
        ..Default::default()
    };
    state
        .draft
        .as_mut()
        .unwrap()
        .edit(|p| p.gyro.sensitivity_x = 9.0);
    let _ = update(
        &mut state,
        Message::Profiles(ProfilesMessage::RetargetPreview),
    );
    // The dirty draft and the preview are both preserved.
    assert_eq!(
        state.draft.as_ref().unwrap().current().gyro.sensitivity_x,
        9.0
    );
    assert!(state.preview_profile.is_some());
    assert!(state
        .toasts
        .iter()
        .any(|t| t.text.contains("несохранённые правки")));
}

#[test]
fn inactive_mapping_count_counts_hidden_sources() {
    let mut profile = Profile::default();
    let base = profile.layers.first().unwrap().name.clone();
    let layer = profile.layers.iter_mut().find(|l| l.name == base).unwrap();
    layer.map.insert(
        "M1".into(),
        input_engine::profile::Action::Key {
            code: "KEY_A".into(),
        },
    );
    layer.map.insert(
        "A".into(),
        input_engine::profile::Action::Key {
            code: "KEY_B".into(),
        },
    );
    assert_eq!(
        inactive_mapping_count(&profile, &["M1", "M2", "M3", "M4"]),
        1
    );
    assert_eq!(inactive_mapping_count(&profile, &[]), 0);
}

#[test]
fn named_apply_loads_profile_into_draft_fixing_revert() {
    // Regression (user request 2026-12-20): applying a profile from the list
    // used to leave the draft on the old profile, so a later edit + Apply
    // re-applied that old (default) profile. Now list-apply loads the draft.
    let queens = Profile {
        name: "queens domain".into(),
        device: "vader4pro".into(),
        ..Profile::default()
    };
    let toml = queens.to_toml().unwrap();
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(Profile::default())),
        ..Default::default()
    };
    let _ = update(
        &mut state,
        Message::NamedProfileForApply {
            stem: "queens-domain".into(),
            result: Ok(("queens domain".into(), toml)),
        },
    );
    let draft = state.draft.as_ref().unwrap();
    assert_eq!(draft.current().name, "queens domain");
    assert!(!draft.is_dirty());
    assert_eq!(state.draft_stem.as_deref(), Some("queens-domain"));
}

#[test]
fn named_apply_protects_dirty_draft() {
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(Profile::default())),
        ..Default::default()
    };
    state
        .draft
        .as_mut()
        .unwrap()
        .edit(|p| p.gyro.sensitivity_x = 9.0);
    let queens = Profile {
        name: "q".into(),
        device: "vader4pro".into(),
        ..Profile::default()
    };
    let _ = update(
        &mut state,
        Message::NamedProfileForApply {
            stem: "q".into(),
            result: Ok(("q".into(), queens.to_toml().unwrap())),
        },
    );
    assert_eq!(
        state.draft.as_ref().unwrap().current().gyro.sensitivity_x,
        9.0
    );
    assert!(state
        .toasts
        .iter()
        .any(|t| t.text.contains("несохранённые")));
}

#[test]
fn profile_loaded_sets_draft_stem() {
    let mut state = FlyStation::default();
    let p = Profile {
        name: "aim".into(),
        device: "vader4pro".into(),
        ..Profile::default()
    };
    let _ = update(
        &mut state,
        Message::ProfileLoaded(
            0,
            Ok(("aim".into(), p.to_toml().unwrap(), Some("aim".into()))),
        ),
    );
    assert_eq!(state.draft_stem.as_deref(), Some("aim"));
    assert_eq!(state.draft.as_ref().unwrap().current().name, "aim");
}

#[test]
fn profile_saved_updates_stem_only_for_current_draft() {
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(Profile::default())),
        ..Default::default()
    };
    // Save of the current draft (name matches) repoints its stem.
    let _ = update(
        &mut state,
        Message::ProfileSaved(Ok(("default".into(), Some("default-file".into())))),
    );
    assert_eq!(state.draft_stem.as_deref(), Some("default-file"));
    // Create/duplicate/import of a different profile must not repoint the draft.
    let _ = update(
        &mut state,
        Message::ProfileSaved(Ok(("other".into(), Some("other".into())))),
    );
    assert_eq!(state.draft_stem.as_deref(), Some("default-file"));
}

#[test]
fn snapshot_tracks_active_stem_and_protects_dirty_on_device_change() {
    let mut state = FlyStation {
        status: Some(connected_status()),
        draft: Some(ProfileDraft::new(Profile::default())),
        ..Default::default()
    };
    state
        .draft
        .as_mut()
        .unwrap()
        .edit(|p| p.gyro.sensitivity_x = 9.0);
    let mut new_status = connected_status();
    new_status.device_kind = "xinput".into();
    let snap = DaemonSnapshot {
        status: Some(new_status),
        profile_name: Some("aim".into()),
        profile_stem: Some("aim".into()),
        ..Default::default()
    };
    let _ = update(&mut state, Message::SnapshotLoaded(0, Box::new(snap)));
    assert_eq!(state.active_stem.as_deref(), Some("aim"));
    // Dirty draft preserved with a warning on device-type change.
    assert_eq!(
        state.draft.as_ref().unwrap().current().gyro.sensitivity_x,
        9.0
    );
    assert!(state
        .toasts
        .iter()
        .any(|t| t.text.contains("устройство сменилось")));
}

#[test]
fn snapshot_device_change_reloads_clean_draft() {
    let mut state = FlyStation {
        status: Some(connected_status()),
        draft: Some(ProfileDraft::new(Profile::default())),
        ..Default::default()
    };
    let mut new_status = connected_status();
    new_status.device_kind = "xinput".into();
    let snap = DaemonSnapshot {
        status: Some(new_status),
        ..Default::default()
    };
    let _ = update(&mut state, Message::SnapshotLoaded(0, Box::new(snap)));
    assert!(
        state.profile_in_flight,
        "clean draft must reload when the device type changes"
    );
}

#[test]
fn tick_does_not_auto_retry_failed_device_reads() {
    // Regression (2026-12-13): after a read error the tick restarted
    // the task — on the "Device" page reading went on endlessly.
    let mut state = FlyStation {
        status: Some(connected_status()),
        device_info: Some(flystation_ipc::DeviceInfo {
            device_type: 85, // Vader 4 Pro: has_led_config=true in caps
            firmware: 0,
            battery: 0,
            cpu: 0,
            connection: 0,
            sensor: 0,
            mac: [0; 4],
        }),
        page: Page::Device,
        led_error: Some("не отвечает".into()),
        device_error: Some("не отвечает".into()),
        ..Default::default()
    };
    let _ = update(&mut state, Message::Tick);
    assert!(
        !state.led_in_flight,
        "LED-чтение не должно перезапускаться после ошибки"
    );
    assert!(
        !state.device_in_flight,
        "чтение конфига не должно перезапускаться после ошибки"
    );
    // Without an error the auto-substitution works as before.
    state.led_error = None;
    state.device_error = None;
    let _ = update(&mut state, Message::Tick);
    assert!(state.led_in_flight);
    assert!(state.device_in_flight);
}

#[test]
fn palette_toggle_and_run_navigates() {
    let mut state = FlyStation::default();
    assert!(!state.palette_open);
    let _ = update(&mut state, Message::TogglePalette);
    assert!(state.palette_open);
    let _ = update(&mut state, Message::PaletteQuery("настр".into()));
    assert_eq!(state.palette_query, "настр");
    let _ = update(&mut state, Message::PaletteRun(PaletteAction::GoSettings));
    assert!(!state.palette_open);
    assert_eq!(state.page, Page::Settings);
}

#[test]
fn gamepad_dpad_moves_focus_and_a_activates_section() {
    let mut state = FlyStation::default();
    let mut live = sample_live();
    live.buttons = vec!["DPAD_DOWN".into()];
    let _ = update(&mut state, Message::LiveStateLoaded(0, Ok(live.clone())));
    assert_eq!(state.nav_focus, 2);
    // Empty frame: the edge releases, the focus does not jump.
    live.buttons = Vec::new();
    let _ = update(&mut state, Message::LiveStateLoaded(0, Ok(live.clone())));
    assert_eq!(state.nav_focus, 2);
    live.buttons = vec!["DPAD_DOWN".into()];
    let _ = update(&mut state, Message::LiveStateLoaded(0, Ok(live.clone())));
    assert_eq!(state.nav_focus, 3);
    // A selects section 3 (Triggers → Analog panel).
    live.buttons = vec!["A".into()];
    let _ = update(&mut state, Message::LiveStateLoaded(0, Ok(live)));
    assert_eq!(state.page, Page::Mapping);
    assert_eq!(state.mapping_panel, MappingPanel::Analog);
}

#[test]
fn window_resized_tracks_breakpoints() {
    let mut state = FlyStation::default();
    let _ = update(&mut state, Message::WindowResized(800.0));
    assert_eq!(state.window_width, 800.0);
    let _ = update(&mut state, Message::WindowResized(1440.0));
    assert_eq!(state.window_width, 1440.0);
}

#[test]
fn settings_sleep_slider_drafts_then_commits_on_release() {
    let mut state = FlyStation {
        page: Page::Settings,
        sleep_minutes: Some(15),
        sleep_draft: Some(15),
        backend: std::sync::Arc::new(crate::adapter::MockBackend::new()),
        ..Default::default()
    };
    // Dragging updates only the draft: no device write starts.
    let _ = update(
        &mut state,
        Message::Settings(SettingsMessage::SleepDraftChanged(7)),
    );
    assert_eq!(state.sleep_draft, Some(7));
    assert_eq!(state.sleep_minutes, Some(15));
    assert!(!state.device_busy);
    // Values outside the 0..=30 slider are ignored.
    let _ = update(
        &mut state,
        Message::Settings(SettingsMessage::SleepDraftChanged(31)),
    );
    assert_eq!(state.sleep_draft, Some(7));
    // Release commits the draft and marks the device busy until read-back.
    let _ = update(&mut state, Message::Settings(SettingsMessage::SleepCommit));
    assert!(state.device_busy);
    let _ = update(&mut state, Message::SleepWriteDone(Ok(7)));
    assert!(!state.device_busy);
    assert_eq!(state.sleep_minutes, Some(7));
    assert_eq!(state.sleep_draft, Some(7));
    assert!(state.sleep_error.is_none());
    // A failed write clears the confirmed value and surfaces the error.
    state.sleep_draft = Some(20);
    let _ = update(&mut state, Message::Settings(SettingsMessage::SleepCommit));
    assert!(state.device_busy);
    let _ = update(
        &mut state,
        Message::SleepWriteDone(Err("откат выполнен".into())),
    );
    assert!(!state.device_busy);
    assert_eq!(state.sleep_minutes, None);
    assert_eq!(state.sleep_draft, None);
    assert_eq!(state.sleep_error.as_deref(), Some("откат выполнен"));
}

#[test]
fn tester_records_samples_and_stops() {
    let mut state = FlyStation {
        backend: std::sync::Arc::new(crate::adapter::MockBackend::new()),
        ..Default::default()
    };
    let _ = update(&mut state, Message::TesterToggleRecord);
    assert!(state.tester_recording);
    let _ = update(&mut state, Message::LiveStateLoaded(0, Ok(sample_live())));
    assert_eq!(state.tester_samples.len(), 1);
    assert!(
        state.tester_samples[0].starts_with("1,A,center"),
        "{}",
        state.tester_samples[0]
    );
    let _ = update(&mut state, Message::TesterToggleRecord);
    assert!(!state.tester_recording);
    assert!(state.tester_samples.is_empty());
}

#[test]
fn toast_action_unmute_dismisses_toast() {
    let mut state = FlyStation {
        backend: std::sync::Arc::new(crate::adapter::MockBackend::new()),
        ..Default::default()
    };
    push_toast_kind(
        &mut state,
        ToastKind::Warning,
        "пауза".into(),
        TOAST_TTL_DEFAULT_MS,
        Some(ToastAction::UnmuteOutput),
    );
    assert_eq!(state.toasts.len(), 1);
    let _ = update(&mut state, Message::ToastActionPressed(0));
    assert!(state.toasts.is_empty());
}

#[test]
fn tray_close_closes_window_when_active_and_exits_otherwise() {
    // Close-to-tray (owner request 2026-12-21, fix 2026-12-22): with an active
    // tray the close request closes the window (a window::close task; the
    // daemon-mode app keeps running, state intact); without a tray it exits.
    // Tasks are not polled here — no side effects.
    let mut state = FlyStation {
        tray_active: true,
        ..Default::default()
    };
    let _ = update(
        &mut state,
        Message::WindowCloseRequested(iced::window::Id::unique()),
    );
    assert!(state.tray_active);
    state.tray_active = false;
    let _ = update(
        &mut state,
        Message::WindowCloseRequested(iced::window::Id::unique()),
    );
    assert!(!state.tray_active);
}

#[test]
fn tray_show_and_exit_messages_are_safe() {
    let mut state = FlyStation {
        tray_active: true,
        ..Default::default()
    };
    // Show with a window open: restore/focus tasks. Show with no window
    // (closed to tray): a window::open task with the boot settings. Exit
    // requests a graceful daemon stop; the ready message exits the runtime.
    // Tasks are not polled here — no side effects, state stays consistent.
    let _ = update(&mut state, Message::TrayShow);
    let _ = update(&mut state, Message::TrayShowReady(None));
    let _ = update(
        &mut state,
        Message::TrayShowReady(Some(iced::window::Id::unique())),
    );
    let _ = update(&mut state, Message::TrayExit);
    let _ = update(&mut state, Message::TrayExitReady);
    assert!(state.tray_active);
}

#[test]
fn main_window_settings_handle_close_in_app() {
    // The boot window and the tray-recreated window share these settings;
    // exit_on_close_request must stay false so Message::WindowCloseRequested
    // decides (close to tray / exit), not the iced runtime.
    let settings = main_window_settings();
    assert!(!settings.exit_on_close_request);
    assert_eq!(settings.size, iced::Size::new(1440.0, 900.0));
    assert_eq!(settings.min_size, Some(iced::Size::new(1024.0, 720.0)));
}
