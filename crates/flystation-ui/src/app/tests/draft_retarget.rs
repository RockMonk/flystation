use super::*;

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
