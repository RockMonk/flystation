use super::*;

#[test]
fn landing_is_mapping() {
    assert_eq!(FlyStation::default().page, Page::Mapping);
    assert_eq!(FlyStation::default().mapping_panel, MappingPanel::Button);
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
        mapping_panel: MappingPanel::Bindings,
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
fn first_tick_autostarts_daemon_only_once() {
    let mut state = FlyStation::default();
    let _ = update(&mut state, Message::Tick);
    assert!(state.daemon_autostart_done);
    assert!(state.daemon_starting);
    let _ = update(&mut state, Message::DaemonStarted(Ok(false)));
    assert!(!state.daemon_starting);
    // Демон так и не ответил, но повторного автозапуска нет.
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
    // Старт в прошлом — события тестов проходят фильтр по времени.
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
    let _ = update(&mut state, Message::MacroEventsLoaded(Ok(events)));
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
    let _ = update(&mut state, Message::MacroEventsLoaded(Ok(vec![])));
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
        Message::MacroEventsLoaded(Err("сервис недоступен".into())),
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
    // Шаг PressButton добавляется в конец (индекс 3).
    let _ = update(
        &mut state,
        Message::Combos(CombosMessage::AddStep(
            0,
            combos::StepKindChoice::PressButton,
        )),
    );
    // Первый запрос (since 0) только продвигает seq за историю буфера.
    let _ = update(
        &mut state,
        Message::Combos(CombosMessage::CaptureButton(0, 3)),
    );
    assert_eq!(state.combo_button_capture, Some((0, 3)));
    assert!(!state.combo_button_armed);
    let _ = update(
        &mut state,
        Message::ComboButtonEventsLoaded(Ok(vec![InputEvent {
            seq: 5,
            timestamp_ms: 100,
            button: "B".into(),
            pressed: true,
            analog: None,
        }])),
    );
    assert!(state.combo_button_armed);
    assert_eq!(state.combo_button_seq, 5);
    // Новое нажатие после armed записывает кнопку в шаг.
    let _ = update(
        &mut state,
        Message::ComboButtonEventsLoaded(Ok(vec![InputEvent {
            seq: 6,
            timestamp_ms: 200,
            button: "A".into(),
            pressed: true,
            analog: None,
        }])),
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
    // По умолчанию две цели (Ctrl+C).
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
    // Перетаскивание interior точки меняет y, концы закреплены.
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
fn number_edit_applies_and_clamps_to_engine_limits() {
    use input_engine::combos::ComboStep;
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(Profile::default())),
        ..Default::default()
    };
    let _ = update(&mut state, Message::Combos(CombosMessage::AddCombo));
    // Повторы: слайдер до 100, ручной ввод до 1000 (лимит движка).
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
    // Пауза: слайдер до 10000, ручной ввод до 60000.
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
    // Нечисло → тост, значение не меняется.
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
fn navigate_overview_clears_profiles_error() {
    let mut state = FlyStation {
        profiles_error: Some("сервис недоступен".into()),
        page: Page::Settings,
        ..Default::default()
    };
    let _ = update(&mut state, Message::Navigate(Page::Overview));
    assert_eq!(state.page, Page::Overview);
    assert!(state.profiles_error.is_none());
}

#[test]
fn toasts_expire_after_ttl_and_dismiss_by_cross() {
    let mut state = FlyStation::default();
    push_toast(&mut state, "профиль применён: test".into());
    assert_eq!(state.toasts.len(), 1);
    // Крестик закрывает сразу.
    let _ = update(&mut state, Message::DismissToast(0));
    assert!(state.toasts.is_empty());
    // Автопропадание через 10 секунд, свежие остаются.
    push_toast(&mut state, "старый тост".into());
    state.toasts[0].born_ms = macro_recorder::now_wall_ms().saturating_sub(TOAST_TTL_MS + 1);
    push_toast(&mut state, "свежий тост".into());
    let _ = update(&mut state, Message::Tick);
    assert_eq!(state.toasts.len(), 1);
    assert_eq!(state.toasts[0].text, "свежий тост");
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
    // Лимит 3 маппинга на зону.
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
fn number_edit_routes_to_analog_device_and_motion() {
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(Profile::default())),
        motion: Some(MotionSettings::from(&Profile::default())),
        ..Default::default()
    };
    // Deadzone аналога: запятая как разделитель тоже принимается.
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
    // Яркость LED: кламп 0..100.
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
    // Чувствительность gyro: ручной ввод до 100 (лимит движка).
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
