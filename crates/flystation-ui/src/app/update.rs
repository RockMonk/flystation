use super::*;

pub fn update(state: &mut FlyStation, message: Message) -> Task<Message> {
    match message {
        Message::Tick => {
            // Toasts live 10 seconds and disappear on their own (the cross — sooner).
            let now = macro_recorder::now_wall_ms();
            state
                .toasts
                .retain(|t| now.saturating_sub(t.born_ms) < t.ttl_ms);
            let mut tasks = vec![snapshot_task(state, false)];
            if state.motion.is_none() && state.motion_error.is_none() {
                tasks.push(motion_task(state, false));
            }
            if state.draft.is_none() && state.draft_error.is_none() {
                tasks.push(profile_task(state, false));
            }
            if state.profiles.is_empty() && state.profiles_error.is_none() {
                tasks.push(profiles_task(state, false));
            }
            // Multi-gamepad switcher (Phase 2): keep the connected-pad list fresh
            // so newly plugged pads appear and the active marker follows reality.
            tasks.push(devices_task(state, false));
            if !state.app_settings_loaded {
                tasks.push(load_app_settings_task());
            }
            state.service_installed = service::is_installed();
            // First application start: if the service is not responding —
            // bring it up ourselves (once per UI session). ensure_daemon
            // checks IPC itself, so a race with the first snapshot is safe.
            if state.status.is_none()
                && !state.daemon_autostart_done
                && !state.daemon_starting
                && !state.service_busy
            {
                state.daemon_autostart_done = true;
                state.daemon_starting = true;
                if state.service_installed {
                    tasks.push(Task::perform(service::start(), Message::ServiceOpDone));
                } else {
                    tasks.push(daemon_task());
                }
            }
            let caps = capabilities(state);
            if state.page == Page::Device && !state.device_busy && caps.device_kind == "flydigi-v1"
            {
                // An error from the previous read blocks auto-retry: without
                // this the tick endlessly restarted failing reads
                // (the LED blob on V2 does not respond at all).
                if caps.has_led_config
                    && connected_device_type(state).is_some()
                    && state.led_summary.is_none()
                    && state.led_error.is_none()
                {
                    tasks.push(led_task(state, false, false));
                }
                if state.device_summary.is_none() && state.device_error.is_none() {
                    tasks.push(device_config_task(state, false, false));
                }
            }
            if state.page == Page::Settings
                && !state.device_busy
                && caps.has_sleep_timer
                && state.sleep_minutes.is_none()
                && state.sleep_error.is_none()
            {
                tasks.push(sleep_task(state, false, false));
            }
            Task::batch(tasks)
        }
        Message::Refresh => {
            state.draft_error = None;
            state.profiles_error = None;
            Task::batch([
                snapshot_task(state, true),
                motion_task(state, true),
                profile_task(state, true),
                profiles_task(state, true),
            ])
        }
        Message::Navigate(page) => {
            state.layout_key_capture = false;
            state.combo_key_capture = None;
            state.number_edit = None;
            // Navigation cancels macro recording and button capture (audit
            // stage 4): the mute is lifted explicitly rather than waiting for the implicit
            // auto-expiry in the daemon.
            let mut tasks = vec![cancel_button_capture(state)];
            if state.macro_recording.is_some() {
                tasks.push(cancel_macro_recording(state));
            }
            state.page = page;
            match page {
                Page::Mapping => {
                    if state.draft.is_none() && state.draft_error.is_none() {
                        tasks.push(profile_task(state, false));
                    }
                    if state.motion.is_none() && state.motion_error.is_none() && !is_xinput(state) {
                        tasks.push(motion_task(state, false));
                    }
                }
                Page::Device => {
                    let caps = capabilities(state);
                    if caps.device_kind == "flydigi-v1" {
                        if caps.has_led_config && state.led_error.is_none() {
                            tasks.push(led_task(state, false, false));
                        }
                        if state.device_error.is_none() {
                            tasks.push(device_config_task(state, false, false));
                        }
                    }
                }
                Page::Settings => {
                    state.service_installed = service::is_installed();
                    if !state.app_settings_loaded {
                        tasks.push(load_app_settings_task());
                    }
                    if !state.device_busy
                        && capabilities(state).has_sleep_timer
                        && state.sleep_minutes.is_none()
                        && state.sleep_error.is_none()
                    {
                        tasks.push(sleep_task(state, false, false));
                    }
                }
                Page::Profiles => {
                    state.profiles_error = None;
                    tasks.push(profiles_task(state, false));
                }
                Page::Overview => {}
            }
            Task::batch(tasks)
        }
        Message::SetPanel(panel) => {
            state.mapping_panel = if panel == MappingPanel::Gyro && is_xinput(state) {
                MappingPanel::Button
            } else {
                panel
            };
            state.layout_key_capture = false;
            state.combo_key_capture = None;
            state.number_edit = None;
            let mut tasks = vec![cancel_button_capture(state)];
            if panel != MappingPanel::Combos && state.macro_recording.is_some() {
                tasks.push(cancel_macro_recording(state));
            }
            if panel == MappingPanel::Gyro && state.motion.is_none() && !is_xinput(state) {
                state.motion_error = None;
                tasks.push(motion_task(state, false));
            }
            if matches!(panel, MappingPanel::RumblePatterns | MappingPanel::Button) {
                tasks.push(rumble_lib_task(state, false));
            }
            Task::batch(tasks)
        }
        Message::ToggleGyroAdvanced => {
            state.gyro_advanced_open = !state.gyro_advanced_open;
            Task::none()
        }
        Message::LiveTick => {
            if matches!(state.page, Page::Overview | Page::Mapping | Page::Profiles) {
                live_state_task(state)
            } else {
                Task::none()
            }
        }
        Message::LiveStateLoaded(seq, result) => {
            if seq != state.live_seq {
                return Task::none();
            }
            state.live_in_flight = false;
            match result {
                Ok(live) => {
                    // Tester: write a row on every recording frame.
                    if state.tester_recording {
                        state.tester_samples.push(tester_sample_row(&live));
                    }
                    // Gamepad navigation of the UI: D-pad/A/B edges
                    // (LiveState.buttons — ALL_BUTTONS names).
                    let task = gamepad_nav_edges(state, &live);
                    state.prev_nav_buttons = live.buttons.clone();
                    state.live_state = Some(live);
                    state.live_error = None;
                    // Auto-stop tester recording after 10 s with export.
                    if state.tester_recording
                        && macro_recorder::now_wall_ms()
                            .saturating_sub(state.tester_started_wall_ms)
                            >= 10_000
                    {
                        return update(state, Message::TesterToggleRecord);
                    }
                    return task;
                }
                Err(e) => {
                    state.live_state = None;
                    state.live_error = Some(e);
                }
            }
            Task::none()
        }
        Message::SnapshotLoaded(seq, snap) => {
            if seq != state.snapshot_seq {
                return Task::none();
            }
            state.snapshot_in_flight = false;
            let snap = *snap;
            let prev_kind = state
                .status
                .as_ref()
                .map(|s| s.device_kind.clone())
                .unwrap_or_default();
            let new_kind = snap
                .status
                .as_ref()
                .map(|s| s.device_kind.clone())
                .unwrap_or_default();
            state.status = snap.status;
            state.error = snap.error;
            state.profile_name = snap.profile_name;
            state.active_stem = snap.profile_stem;
            state.snapshot_profile_error = snap.profile_error;
            state.device_info = snap.device_info;
            state.snapshot_device_info_error = snap.device_info_error;
            // Do not overwrite fresh live from LiveTick with the snapshot's emptiness
            // (audit stage 4: SnapshotLoaded previously flickered live to None).
            if snap.live_state.is_some() {
                state.live_state = snap.live_state;
                state.live_error = snap.live_error;
            } else if state.live_state.is_none() {
                state.live_error = snap.live_error;
            }
            if new_kind != prev_kind {
                state.sleep_minutes = None;
                state.sleep_draft = None;
                state.sleep_error = None;
                state.sleep_in_flight = false;
                state.sleep_seq = state.sleep_seq.wrapping_add(1);
            }
            // Auto-switch (user request 2026-12-20): when the connected device
            // type changes, the daemon auto-selects the matching profile; reload
            // it into the draft so the editing surface follows the hardware. A
            // dirty draft is protected — the user's edits are not silently lost.
            if !new_kind.is_empty() && new_kind != prev_kind {
                if state.draft.as_ref().map(|d| d.is_dirty()).unwrap_or(false) {
                    push_toast(
                        state,
                        "устройство сменилось, но в черновике несохранённые правки — профиль не перезагружен".into(),
                    );
                } else {
                    return Task::batch([profile_task(state, true), motion_task(state, true)]);
                }
            }
            Task::none()
        }
        Message::ServiceOpDone(result) => {
            state.service_busy = false;
            state.daemon_starting = false;
            state.service_installed = service::is_installed();
            match result {
                Ok(notice) => {
                    push_toast(state, notice);
                    state.draft_error = None;
                    state.profiles_error = None;
                    state.motion_error = None;
                    reload_after_service_task(state)
                }
                Err(e) => {
                    push_toast(state, format!("ошибка операции с сервисом: {e}"));
                    snapshot_task(state, false)
                }
            }
        }
        Message::DaemonStarted(result) => {
            state.daemon_starting = false;
            match result {
                Ok(spawned) => {
                    if spawned {
                        push_toast(state, "сервис запущен".into());
                    }
                    state.draft_error = None;
                    state.profiles_error = None;
                    state.motion_error = None;
                    reload_after_service_task(state)
                }
                Err(e) => {
                    push_toast(state, format!("не удалось запустить сервис: {e}"));
                    snapshot_task(state, false)
                }
            }
        }
        Message::ActivateSection(section) => activate_nav_section(state, section),
        Message::PollingRateDone(result) => match result {
            Ok(()) => {
                push_toast_kind(
                    state,
                    ToastKind::Success,
                    "Частота опроса геймпада обновлена".to_string(),
                    TOAST_TTL_DEFAULT_MS,
                    None,
                );
                snapshot_task(state, true)
            }
            Err(e) => {
                push_toast_kind(
                    state,
                    ToastKind::Error,
                    format!("Частота опроса не изменилась: {e}"),
                    TOAST_TTL_DEFAULT_MS,
                    None,
                );
                Task::none()
            }
        },
        Message::WindowResized(width) => {
            state.window_width = width;
            Task::none()
        }
        Message::TogglePalette => {
            state.palette_open = !state.palette_open;
            if !state.palette_open {
                state.palette_query.clear();
            }
            Task::none()
        }
        Message::PaletteQuery(query) => {
            state.palette_query = query;
            Task::none()
        }
        Message::PaletteRun(action) => {
            state.palette_open = false;
            state.palette_query.clear();
            run_palette_action(state, action)
        }
        Message::ToastActionPressed(idx) => {
            let Some(toast) = state.toasts.get(idx).cloned() else {
                return Task::none();
            };
            state.toasts.remove(idx);
            match toast.action {
                Some(ToastAction::RestoreProfile(toml)) => {
                    Task::perform(state.backend.save_profile_file(toml), Message::ProfileSaved)
                }
                Some(ToastAction::UnmuteOutput) => macro_mute_task(&state.backend, false),
                None => Task::none(),
            }
        }
        Message::ToggleOutputPause => {
            let target = !state.output_muted;
            if target {
                push_toast_kind(
                    state,
                    ToastKind::Warning,
                    "Пауза вывода включена: демон защитно снимет её через 10 с".to_string(),
                    TOAST_TTL_DEFAULT_MS,
                    Some(ToastAction::UnmuteOutput),
                );
            }
            Task::perform(state.backend.set_output_mute(target), move |result| {
                Message::MacroMuteSet {
                    muted: target,
                    result,
                }
            })
        }
        Message::TesterToggleRecord => {
            if state.tester_recording {
                state.tester_recording = false;
                let mut csv = String::from(
                    "timestamp_ms,buttons,hat,lx,ly,rx,ry,lt,rt,gyro_x,gyro_y,gyro_z,battery,layer\n",
                );
                for row in state.tester_samples.drain(..) {
                    csv.push_str(&row);
                    csv.push('\n');
                }
                let path = if state.export_path.trim().is_empty() {
                    "flystation-tester.csv".to_string()
                } else {
                    format!("{}.csv", state.export_path.trim())
                };
                Task::perform(
                    state.backend.export_profile_file(path, csv),
                    Message::TesterExportDone,
                )
            } else {
                state.tester_recording = true;
                state.tester_samples.clear();
                state.tester_started_wall_ms = macro_recorder::now_wall_ms();
                push_toast_kind(
                    state,
                    ToastKind::Info,
                    "Запись тестера: 10 с живого ввода, затем экспорт CSV".to_string(),
                    TOAST_TTL_DEFAULT_MS,
                    None,
                );
                Task::none()
            }
        }
        Message::TesterExportDone(result) => {
            match result {
                Ok(path) => push_toast_kind(
                    state,
                    ToastKind::Success,
                    format!("Тестер: CSV записан в {path}"),
                    TOAST_TTL_DEFAULT_MS,
                    None,
                ),
                Err(e) => push_toast_kind(
                    state,
                    ToastKind::Error,
                    format!("Тестер: экспорт CSV не удался: {e}"),
                    TOAST_TTL_DEFAULT_MS,
                    None,
                ),
            }
            Task::none()
        }
        Message::MacroRecordTick => {
            let (expired, finishing, seq, ticks) = match &mut state.macro_recording {
                Some(rec) => {
                    rec.ticks += 1;
                    rec.elapsed_ms =
                        macro_recorder::now_wall_ms().saturating_sub(rec.start_wall_ms);
                    (rec.is_expired(), rec.finishing, rec.last_seq, rec.ticks)
                }
                None => return Task::none(),
            };
            // Duration cap (audit stage 4): the recording finishes as
            // truncated, the mute is not extended indefinitely.
            if expired && !finishing {
                if let Some(rec) = &mut state.macro_recording {
                    rec.finishing = true;
                }
                push_toast(
                    state,
                    "запись остановлена по лимиту длительности (2 минуты)".into(),
                );
                return macro_events_task(state, seq, true);
            }
            let mut tasks = vec![macro_events_task(state, seq, false)];
            // Extend the mute every 2 s (the daemon lifts it itself after 10 s).
            if ticks % 20 == 0 && !finishing {
                tasks.push(macro_mute_task(&state.backend, true));
            }
            Task::batch(tasks)
        }
        Message::MacroEventsLoaded(seq, result) => {
            if seq != state.macro_poll_seq {
                return Task::none();
            }
            state.macro_poll_in_flight = false;
            if state.macro_recording.is_none() {
                return Task::none();
            }
            match result {
                Ok(events) => {
                    let mut done = None;
                    if let Some(rec) = state.macro_recording.as_mut() {
                        rec.extend(events);
                        if rec.finishing || rec.is_full() {
                            done = Some(rec.is_full());
                        }
                    }
                    match done {
                        Some(truncated) => finalize_macro_recording(state, truncated),
                        None => Task::none(),
                    }
                }
                Err(e) => {
                    state.macro_recording = None;
                    push_toast(state, format!("запись прервана: {e}"));
                    macro_mute_task(&state.backend, false)
                }
            }
        }
        Message::MacroMuteSet { muted, result } => {
            match result {
                Ok(()) => state.output_muted = muted,
                Err(e) => push_toast(state, format!("mute вывода: {e}")),
            }
            Task::none()
        }
        Message::ComboButtonTick => {
            if state.combo_button_capture.is_none() {
                return Task::none();
            }
            button_events_task(state, state.combo_button_seq, false)
        }
        Message::ComboButtonEventsLoaded(seq, result) => {
            if seq != state.button_poll_seq {
                return Task::none();
            }
            state.button_poll_in_flight = false;
            if state.combo_button_capture.is_none() {
                return Task::none();
            }
            match result {
                Ok(events) => {
                    let max_seq = events.iter().map(|e| e.seq).max();
                    if !state.combo_button_armed {
                        // First request: skip the buffer history, wait for new events.
                        if let Some(seq) = max_seq {
                            state.combo_button_seq = seq;
                        }
                        state.combo_button_armed = true;
                        return Task::none();
                    }
                    if let Some(ev) = events.iter().find(|e| e.pressed) {
                        let code = ev.button.clone();
                        if let Some(seq) = max_seq {
                            state.combo_button_seq = seq;
                        }
                        return finish_button_capture(state, code);
                    }
                    if let Some(seq) = max_seq {
                        state.combo_button_seq = seq;
                    }
                    Task::none()
                }
                Err(e) => {
                    state.combo_button_capture = None;
                    state.combo_button_armed = false;
                    push_toast(state, format!("запись кнопки прервана: {e}"));
                    macro_mute_task(&state.backend, false)
                }
            }
        }
        Message::MotionLoaded(seq, result) => {
            if seq != state.motion_seq {
                return Task::none();
            }
            state.motion_in_flight = false;
            match result {
                Ok(settings) => apply_motion(state, settings),
                Err(e) => state.motion_error = Some(e),
            }
            Task::none()
        }
        Message::ProfileLoaded(seq, result) => {
            if seq != state.profile_seq {
                return Task::none();
            }
            state.profile_in_flight = false;
            match result {
                Ok((name, toml, stem)) => match Profile::from_toml(&toml) {
                    Ok(profile) => {
                        // Do not overwrite a dirty draft with a reload (audit
                        // stage 4): the profile name is updated, edits and undo
                        // stay with the user; reset — via the
                        // "Discard" button or after save/apply.
                        if state.draft.as_ref().map(|d| d.is_dirty()).unwrap_or(false) {
                            state.profile_name = Some(name);
                            push_toast(
                                state,
                                "профиль сервиса не перезагружен в черновик: несохранённые правки сохранены".into(),
                            );
                            return Task::none();
                        }
                        match &mut state.draft {
                            Some(draft) => draft.reset_to(profile),
                            None => state.draft = Some(ProfileDraft::new(profile)),
                        }
                        state.draft_error = None;
                        state.profile_name = Some(name);
                        state.draft_stem = stem;
                        sync_motion_from_draft(state);
                    }
                    Err(e) => {
                        state.draft_error = Some(format!("активный профиль не парсится: {e}"));
                    }
                },
                Err(e) => state.draft_error = Some(e),
            }
            Task::none()
        }
        Message::MotionSaved { result, notice } => {
            match result {
                Ok(settings) => {
                    apply_motion(state, settings);
                    push_toast(state, notice);
                    return profile_task(state, true);
                }
                Err(e) => {
                    state.motion_error = Some(e.clone());
                    push_toast(state, format!("ошибка сохранения: {e}"));
                }
            }
            Task::none()
        }
        Message::Motion(msg) => update_motion(state, msg),
        Message::DraftApply => {
            let Some(draft) = &state.draft else {
                push_toast(state, "нет загруженного профиля для применения".into());
                return Task::none();
            };
            let kind = connected_kind(state);
            if !input_engine::profile::profile_matches_connected(&draft.current().device, kind) {
                push_toast(
                    state,
                    format!(
                        "профиль '{}' создан для {} и не подходит для подключённого геймпада — нажмите «Привязать к подключённому», чтобы сменить устройство профиля",
                        draft.current().name,
                        input_engine::profile::device_label(&draft.current().device)
                    ),
                );
                return Task::none();
            }
            match resolved_profile(state, draft.current()).to_toml() {
                Ok(toml) => apply_profile_task(&state.backend, toml, state.draft_stem.clone()),
                Err(e) => {
                    push_toast(state, format!("не удалось сериализовать профиль: {e}"));
                    Task::none()
                }
            }
        }
        Message::DraftSave => {
            let Some(draft) = &state.draft else {
                push_toast(state, "нет загруженного профиля для сохранения".into());
                return Task::none();
            };
            match resolved_profile(state, draft.current()).to_toml() {
                Ok(toml) => save_profile_task(&state.backend, toml),
                Err(e) => {
                    push_toast(state, format!("не удалось сериализовать профиль: {e}"));
                    Task::none()
                }
            }
        }
        Message::DraftRevert => {
            if let Some(draft) = &mut state.draft {
                draft.revert();
            }
            sync_motion_from_draft(state);
            push_toast(
                state,
                "изменения отменены, возвращён сохранённый профиль".into(),
            );
            Task::none()
        }
        Message::DraftUndo => {
            if let Some(draft) = &mut state.draft {
                if draft.undo() {
                    sync_motion_from_draft(state);
                }
            }
            Task::none()
        }
        Message::DraftRedo => {
            if let Some(draft) = &mut state.draft {
                if draft.redo() {
                    sync_motion_from_draft(state);
                }
            }
            Task::none()
        }
        Message::DraftRetarget => {
            let kind = connected_kind(state);
            if kind.is_empty() {
                push_toast(state, "геймпад не подключён — привязывать не к чему".into());
                return Task::none();
            }
            if state.draft.is_none() {
                return Task::none();
            }
            let device = device_for_connected(state);
            let label = input_engine::profile::device_label(&device).to_string();
            let hidden = capabilities(state).hidden_buttons;
            let inactive = state
                .draft
                .as_ref()
                .map(|d| inactive_mapping_count(d.current(), hidden))
                .unwrap_or(0);
            if let Some(draft) = &mut state.draft {
                draft.edit(|p| p.device = device);
            }
            sync_motion_from_draft(state);
            let mut notice = format!("профиль привязан к {label} — сохраните и примените");
            if inactive > 0 {
                notice.push_str(&format!(
                    "; {inactive} назначений на кнопки, которых нет на этом устройстве, останутся неактивными"
                ));
            }
            push_toast(state, notice);
            Task::none()
        }
        Message::SetOutputDevice(output) => {
            if let Some(draft) = &mut state.draft {
                draft.edit(|profile| {
                    profile.output_device = output;
                });
            }
            Task::none()
        }
        Message::FocusLayoutSearch => {
            state.page = Page::Mapping;
            state.mapping_panel = MappingPanel::Bindings;
            let focus =
                iced::widget::text_input::focus(iced::widget::text_input::Id::new("layout-search"));
            if state.draft.is_none() && state.draft_error.is_none() {
                return Task::batch([profile_task(state, false), focus]);
            }
            focus
        }
        Message::ProfileApplied(result) => {
            match result {
                Ok(name) => {
                    state.profile_name = Some(name.clone());
                    state.active_stem = state.draft_stem.clone();
                    state.preview_profile = None;
                    state.preview_stem = None;
                    // Apply ≠ save (user request 2026-12-20): the applied draft
                    // becomes the APPLIED baseline only. The saved baseline and
                    // undo/redo are untouched, so "Save"/"Discard" stay available
                    // for unsaved edits and "Apply" disables until the next edit.
                    if let Some(draft) = &mut state.draft {
                        draft.mark_applied();
                    }
                    sync_motion_from_draft(state);
                    push_toast(state, format!("профиль применён: {name}"));
                    // Native mode on Vader (DInput): the daemon returns
                    // the game interface to the system automatically, but an already
                    // running game will not re-enumerate the device.
                    let native_v1 = state
                        .draft
                        .as_ref()
                        .map(|d| d.current().output_device == "native")
                        .unwrap_or(false)
                        && !is_xinput(state)
                        && !is_switch_pro(state)
                        && !is_sony(state);
                    if native_v1 {
                        push_toast(state, "родной режим: игровой интерфейс возвращён системе; если игра уже запущена, перезапустите её; если игра не видит геймпад — проверьте environment.d (SDL ignore)".into());
                    }
                    // Native semantics made explicit at apply time (user
                    // request 2026-12-20): pad→pad bindings cannot take
                    // effect when the physical pad goes to games directly.
                    let ignored_pad = state
                        .draft
                        .as_ref()
                        .map(|d| {
                            let p = d.current();
                            if p.output_device != "native" {
                                return 0;
                            }
                            let mut n = 0usize;
                            for layer in &p.layers {
                                for action in layer.map.values() {
                                    n += match action {
                                        Action::Button { .. }
                                        | Action::Turbo { .. }
                                        | Action::Toggle { .. } => 1,
                                        Action::Chord { targets } => targets
                                            .iter()
                                            .filter(|t| t.starts_with("button:"))
                                            .count(),
                                        _ => 0,
                                    };
                                }
                            }
                            n
                        })
                        .unwrap_or(0);
                    if ignored_pad > 0 {
                        push_toast(
                            state,
                            format!(
                                "прямой вывод: {ignored_pad} назначений на кнопки геймпада не работают (физический пад напрямую); клавиши/мышь работают"
                            ),
                        );
                    }
                }
                Err(e) => push_toast(state, format!("сервис отклонил профиль: {e}")),
            }
            Task::none()
        }
        Message::ProfileSaved(result) => {
            match result {
                Ok((name, stem)) => {
                    // Only a save of the CURRENT draft updates its file identity;
                    // create/duplicate/import write a different file and must not
                    // repoint the draft's stem.
                    let is_current = state
                        .draft
                        .as_ref()
                        .map(|d| d.current().name == name)
                        .unwrap_or(false);
                    // Save ≠ apply (user request 2026-12-20): saving only clears
                    // the unsaved-changes flag of the CURRENT draft; it does not
                    // apply to the gamepad. Create/duplicate/import save a
                    // different file and must not touch the current draft.
                    if is_current {
                        if let Some(draft) = &mut state.draft {
                            draft.mark_saved();
                        }
                        state.draft_stem = stem;
                    }
                    push_toast(state, format!("профиль сохранён в файл: {name}"));
                    // A new/duplicated/imported profile appears
                    // in the list immediately — without "Refresh list".
                    return profiles_task(state, true);
                }
                Err(e) => {
                    push_toast(state, format!("не удалось сохранить профиль: {e}"));
                }
            }
            Task::none()
        }
        Message::ProfilesLoaded(seq, result) => {
            if seq != state.profiles_seq {
                return Task::none();
            }
            state.profiles_in_flight = false;
            match result {
                Ok(names) => {
                    state.profiles = names;
                    state.profiles_error = None;
                }
                Err(e) => state.profiles_error = Some(e),
            }
            Task::none()
        }
        Message::DevicesLoaded(seq, result) => {
            if seq != state.devices_seq {
                return Task::none();
            }
            state.devices_in_flight = false;
            match result {
                Ok((devices, selected)) => {
                    state.devices = devices;
                    state.selected_device = selected;
                }
                // Old daemon without ListDevices: keep the single-device UI
                // (no switcher); do not toast on every tick.
                Err(_) => state.devices = Vec::new(),
            }
            Task::none()
        }
        Message::SelectDevice(id) => select_device_task(state, id),
        Message::DeviceSelected(result) => {
            match result {
                Ok(()) => {
                    push_toast(state, "активный геймпад переключён".into());
                    // The daemon tears down the old session and starts the chosen
                    // pad; refresh the list and the snapshot (which also follows
                    // the device-kind change into the draft, Phase 1 auto-switch).
                    return Task::batch([devices_task(state, true), snapshot_task(state, true)]);
                }
                Err(e) => push_toast(state, format!("не удалось переключить геймпад: {e}")),
            }
            Task::none()
        }
        Message::Profiles(msg) => update_profiles(state, msg),
        Message::Layout(msg) => update_layout(state, msg),
        Message::Analog(msg) => update_analog(state, msg),
        Message::Device(msg) => update_device(state, msg),
        Message::Combos(msg) => update_combos(state, msg),
        Message::Radial(msg) => update_radial(state, msg),
        Message::Rumble(msg) => update_rumble(state, msg),
        Message::RumblePatterns(msg) => update_rumble_patterns(state, msg),
        Message::Settings(msg) => update_settings(state, msg),
        m @ (Message::TrayShow
        | Message::TrayShowReady(_)
        | Message::TrayExit
        | Message::TrayExitReady
        | Message::WindowCloseRequested(_)) => update_tray(state, m),
        Message::AppSettingsLoaded(settings) => {
            state.app_settings = settings;
            state.app_settings_loaded = true;
            Task::none()
        }
        Message::AppSettingsSaved(result) => {
            match result {
                Ok(()) => push_toast(state, "настройки приложения сохранены".into()),
                Err(e) => push_toast(state, format!("не удалось сохранить настройки: {e}")),
            }
            Task::none()
        }
        Message::LogLoaded(result) => {
            match result {
                Ok(log) => {
                    state.app_log = Some(log);
                    state.app_log_error = None;
                }
                Err(e) => state.app_log_error = Some(e),
            }
            Task::none()
        }
        Message::LedLoaded(seq, result) => {
            if seq != state.led_seq {
                return Task::none();
            }
            state.led_in_flight = false;
            match result {
                Ok(summary) => {
                    state.led_summary = Some(summary);
                    state.led_error = None;
                }
                Err(e) => state.led_error = Some(e),
            }
            Task::none()
        }
        Message::DeviceConfigLoaded(seq, result) => {
            if seq != state.device_seq {
                return Task::none();
            }
            state.device_in_flight = false;
            match result {
                Ok(summary) => {
                    state.device_summary = Some(summary);
                    state.device_error = None;
                }
                Err(e) => state.device_error = Some(e),
            }
            Task::none()
        }
        Message::SleepLoaded(seq, result) => {
            if seq != state.sleep_seq {
                return Task::none();
            }
            state.sleep_in_flight = false;
            match result {
                Ok(minutes) => {
                    state.sleep_minutes = Some(minutes);
                    state.sleep_draft = Some(minutes);
                    state.sleep_error = None;
                }
                Err(e) => {
                    state.sleep_error = Some(e);
                    state.sleep_minutes = None;
                    state.sleep_draft = None;
                }
            }
            Task::none()
        }
        Message::SleepWriteDone(result) => {
            state.device_busy = false;
            match result {
                Ok(minutes) => {
                    state.sleep_minutes = Some(minutes);
                    state.sleep_draft = Some(minutes);
                    state.sleep_error = None;
                    push_toast(
                        state,
                        format!(
                            "таймер сна установлен и подтверждён: {}",
                            settings_page::sleep_label(minutes)
                        ),
                    );
                }
                Err(e) => {
                    state.sleep_minutes = None;
                    state.sleep_draft = None;
                    state.sleep_error = Some(e.clone());
                    push_toast(state, format!("запись таймера сна не удалась: {e}"));
                }
            }
            Task::none()
        }
        Message::LedWriteDone(result) => {
            state.device_busy = false;
            match result {
                Ok(()) => {
                    push_toast(
                        state,
                        "LED записан: бэкап, запись и read-back выполнены сервисом".into(),
                    );
                    state.led_summary = None;
                    state.led_error = None;
                    // V1 models (V2/V2P): no LED blob, refresh the main config
                    // card where the lighting is shown.
                    if capabilities(state).has_led_blob {
                        led_task(state, false, true)
                    } else {
                        device_config_task(state, false, true)
                    }
                }
                Err(e) => {
                    push_toast(state, format!("запись LED не удалась: {e}"));
                    Task::none()
                }
            }
        }
        Message::RumbleTestDone(result) => match result {
            Ok(()) => {
                push_toast(state, "вибрация отправлена на геймпад".into());
                Task::none()
            }
            Err(e) => {
                push_toast(state, format!("вибрация не удалась: {e}"));
                Task::none()
            }
        },
        Message::RumbleLibLoaded(result) => rumble_lib_loaded(state, result),
        Message::RumblePatternSaved(result) => rumble_pattern_saved(state, result),
        Message::RumblePatternDeleted(result) => rumble_pattern_deleted(state, result),
        Message::RumblePreviewDone(result) => rumble_preview_done(state, result),
        Message::RumblePreviewStopped(result) => rumble_preview_stopped(state, result),
        Message::NamedProfileForApply { stem, result } => match result {
            Ok((_name, toml)) => {
                // Protect unsaved edits: switching the applied profile replaces
                // the draft, so a dirty draft must be saved or discarded first.
                if state.draft.as_ref().map(|d| d.is_dirty()).unwrap_or(false) {
                    push_toast(
                        state,
                        "в черновике несохранённые правки — сохраните или отмените их перед применением другого профиля".into(),
                    );
                    return Task::none();
                }
                // Load the applied profile into the draft so the editing surface
                // matches what the daemon runs. Fixes the revert-to-default bug:
                // previously list-apply left the draft on the old profile, so a
                // later edit + Apply re-applied that old (default) profile.
                match Profile::from_toml(&toml) {
                    Ok(profile) => {
                        state.draft = Some(ProfileDraft::new(profile));
                        state.draft_stem = Some(stem.clone());
                        state.draft_error = None;
                        state.preview_profile = None;
                        state.preview_stem = None;
                        sync_motion_from_draft(state);
                    }
                    Err(e) => {
                        push_toast(state, format!("профиль не парсится: {e}"));
                        return Task::none();
                    }
                }
                apply_profile_task(&state.backend, toml, Some(stem))
            }
            Err(e) => {
                push_toast(state, format!("не удалось загрузить профиль: {e}"));
                Task::none()
            }
        },
        Message::NamedProfileForPreview {
            source_stem,
            result,
        } => match result {
            Ok((_name, toml)) => match Profile::from_toml(&toml) {
                Ok(profile) => {
                    state.preview_profile = Some(profile);
                    state.preview_stem = Some(source_stem);
                    Task::none()
                }
                Err(e) => {
                    push_toast(state, format!("профиль не парсится: {e}"));
                    Task::none()
                }
            },
            Err(e) => {
                push_toast(state, format!("не удалось загрузить профиль: {e}"));
                Task::none()
            }
        },
        Message::NamedProfileForDuplicate {
            source_stem,
            result,
        } => match result {
            Ok((_name, toml)) => match Profile::from_toml(&toml) {
                Ok(mut profile) => {
                    profile.name = format!("{}-copy", profile.name);
                    match profile.to_toml() {
                        Ok(new_toml) => Task::perform(
                            state.backend.save_profile_file(new_toml),
                            Message::ProfileSaved,
                        ),
                        Err(e) => {
                            push_toast(state, format!("не удалось сериализовать копию: {e}"));
                            Task::none()
                        }
                    }
                }
                Err(e) => {
                    push_toast(state, format!("профиль {source_stem} не парсится: {e}"));
                    Task::none()
                }
            },
            Err(e) => {
                push_toast(state, format!("не удалось загрузить профиль: {e}"));
                Task::none()
            }
        },
        Message::ProfileForDelete { stem, result } => {
            match result {
                Ok((_name, toml)) => delete_profile_task(&state.backend, stem, Some(toml)),
                Err(e) => {
                    push_toast_kind(
                    state,
                    ToastKind::Warning,
                    format!("профиль не прочитан перед удалением ({e}) — удаление без отмены доступно"),
                    TOAST_TTL_DEFAULT_MS,
                    None,
                );
                    delete_profile_task(&state.backend, stem, None)
                }
            }
        }
        Message::ProfileDeleted { stem, toml, result } => {
            state.confirm_delete = None;
            match result {
                Ok(()) => match toml {
                    Some(toml) => push_toast_kind(
                        state,
                        ToastKind::Success,
                        format!("профиль удалён: {stem}"),
                        TOAST_TTL_MS,
                        Some(ToastAction::RestoreProfile(toml)),
                    ),
                    None => push_toast(state, format!("профиль удалён: {stem}")),
                },
                Err(e) => push_toast_kind(
                    state,
                    ToastKind::Error,
                    format!("не удалось удалить профиль: {e}"),
                    TOAST_TTL_DEFAULT_MS,
                    None,
                ),
            }
            profiles_task(state, true)
        }
        Message::ProfileExported(result) => {
            match result {
                Ok(path) => push_toast(state, format!("профиль экспортирован: {path}")),
                Err(e) => push_toast(state, format!("экспорт не удался: {e}")),
            }
            Task::none()
        }
        Message::ProfileImported(result) => match result {
            Ok((_name, toml)) => {
                Task::perform(state.backend.save_profile_file(toml), Message::ProfileSaved)
            }
            Err(e) => {
                push_toast(state, format!("импорт не удался: {e}"));
                Task::none()
            }
        },
        Message::DismissToast(index) => {
            if index < state.toasts.len() {
                state.toasts.remove(index);
            }
            Task::none()
        }
    }
}
