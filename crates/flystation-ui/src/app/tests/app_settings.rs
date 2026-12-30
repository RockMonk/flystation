use super::*;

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
