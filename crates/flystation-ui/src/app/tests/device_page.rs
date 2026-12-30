use super::*;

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
