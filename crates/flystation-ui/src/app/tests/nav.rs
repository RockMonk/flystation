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
