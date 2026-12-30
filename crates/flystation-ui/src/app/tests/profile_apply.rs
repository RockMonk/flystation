use super::*;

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
