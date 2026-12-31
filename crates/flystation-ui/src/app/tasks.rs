use super::*;

pub(crate) fn snapshot_task(state: &mut FlyStation, force: bool) -> Task<Message> {
    if state.snapshot_in_flight && !force {
        return Task::none();
    }
    state.snapshot_in_flight = true;
    state.snapshot_seq = state.snapshot_seq.wrapping_add(1);
    let seq = state.snapshot_seq;
    Task::perform(state.backend.load_snapshot(), move |snap| {
        Message::SnapshotLoaded(seq, Box::new(snap))
    })
}

/// Reload after a service operation: the profile is not reloaded into the draft
/// while it is dirty (audit stage 4) — the user's edits
/// are not silently lost.
pub(crate) fn reload_after_service_task(state: &mut FlyStation) -> Task<Message> {
    let dirty = state.draft.as_ref().map(|d| d.is_dirty()).unwrap_or(false);
    let mut tasks = vec![
        snapshot_task(state, true),
        motion_task(state, true),
        profiles_task(state, true),
    ];
    if dirty {
        push_toast(
            state,
            crate::i18n::tr(
                "сервис перезапущен, но профиль не перезагружен: в черновике несохранённые правки",
                "service restarted, but the profile was not reloaded: the draft has unsaved edits",
            )
            .into(),
        );
    } else {
        tasks.push(profile_task(state, true));
    }
    Task::batch(tasks)
}

pub(crate) fn daemon_task() -> Task<Message> {
    Task::perform(daemon_launch::ensure_daemon(), Message::DaemonStarted)
}

pub(crate) fn macro_events_task(
    state: &mut FlyStation,
    since_seq: u64,
    force: bool,
) -> Task<Message> {
    if state.macro_poll_in_flight && !force {
        return Task::none();
    }
    state.macro_poll_in_flight = true;
    state.macro_poll_seq = state.macro_poll_seq.wrapping_add(1);
    let seq = state.macro_poll_seq;
    Task::perform(state.backend.load_input_events(since_seq), move |result| {
        Message::MacroEventsLoaded(seq, result)
    })
}

pub(crate) fn button_events_task(
    state: &mut FlyStation,
    since_seq: u64,
    force: bool,
) -> Task<Message> {
    if state.button_poll_in_flight && !force {
        return Task::none();
    }
    state.button_poll_in_flight = true;
    state.button_poll_seq = state.button_poll_seq.wrapping_add(1);
    let seq = state.button_poll_seq;
    Task::perform(state.backend.load_input_events(since_seq), move |result| {
        Message::ComboButtonEventsLoaded(seq, result)
    })
}

/// Cancel gamepad button capture with mute lift (previously clearing
/// the capture via navigation left the output muted until auto-expiry).
pub(crate) fn cancel_button_capture(state: &mut FlyStation) -> Task<Message> {
    state.combo_button_armed = false;
    if state.combo_button_capture.take().is_none() {
        return Task::none();
    }
    macro_mute_task(&state.backend, false)
}

/// Finish gamepad button capture: the code is written into the step, the mute is lifted.
pub(crate) fn finish_button_capture(state: &mut FlyStation, code: String) -> Task<Message> {
    use input_engine::combos::ComboStep;
    let Some((idx, j)) = state.combo_button_capture.take() else {
        return macro_mute_task(&state.backend, false);
    };
    state.combo_button_armed = false;
    if let Some(draft) = &mut state.draft {
        draft.edit(|p| {
            if let Some(ComboStep::PressButton { code: c } | ComboStep::ReleaseButton { code: c }) =
                p.combos.get_mut(idx).and_then(|c| c.steps.get_mut(j))
            {
                *c = code.clone();
            }
        });
    }
    push_toast(
        state,
        crate::tr_format!("кнопка записана: {code}", "button recorded: {code}"),
    );
    macro_mute_task(&state.backend, false)
}

pub(crate) fn macro_mute_task(
    backend: &std::sync::Arc<dyn DeviceBackend>,
    muted: bool,
) -> Task<Message> {
    Task::perform(backend.set_output_mute(muted), move |result| {
        Message::MacroMuteSet { muted, result }
    })
}

/// Start macro recording: requires a daemon with a connected device and
/// a loaded draft. Mute silences the engine output, the first event
/// request (since_seq=0) also advances last_seq past the buffer history.
pub(crate) fn start_macro_recording(state: &mut FlyStation) -> Task<Message> {
    if state.macro_recording.is_some() {
        return Task::none();
    }
    let connected = state
        .status
        .as_ref()
        .map(|s| s.device_connected)
        .unwrap_or(false);
    if !connected {
        push_toast(
            state,
            crate::i18n::tr(
                "запись недоступна: сервис не запущен или геймпад не подключён",
                "recording unavailable: the service is not running or the gamepad is not connected",
            )
            .into(),
        );
        return Task::none();
    }
    if state.draft.is_none() {
        push_toast(
            state,
            crate::i18n::tr(
                "профиль не загружен — запись недоступна",
                "profile not loaded — recording unavailable",
            )
            .into(),
        );
        return Task::none();
    }
    state.macro_recording = Some(MacroRecording::new(macro_recorder::now_wall_ms()));
    state.page = Page::Mapping;
    state.mapping_panel = MappingPanel::Combos;
    let events = macro_events_task(state, 0, true);
    Task::batch([macro_mute_task(&state.backend, true), events])
}

/// Stop: final event request, conversion happens in MacroEventsLoaded.
pub(crate) fn stop_macro_recording(state: &mut FlyStation) -> Task<Message> {
    let Some(rec) = &mut state.macro_recording else {
        return Task::none();
    };
    if rec.finishing {
        return Task::none();
    }
    rec.finishing = true;
    let seq = rec.last_seq;
    macro_events_task(state, seq, true)
}

pub(crate) fn cancel_macro_recording(state: &mut FlyStation) -> Task<Message> {
    if state.macro_recording.take().is_none() {
        return Task::none();
    }
    push_toast(
        state,
        crate::i18n::tr("запись макроса отменена", "macro recording canceled").into(),
    );
    macro_mute_task(&state.backend, false)
}

/// Convert events into a draft combo, select the new macro, unmute.
pub(crate) fn finalize_macro_recording(state: &mut FlyStation, truncated: bool) -> Task<Message> {
    use input_engine::combos::Combo;
    let Some(rec) = state.macro_recording.take() else {
        return Task::none();
    };
    let steps = macro_recorder::events_to_steps(&rec.events);
    let unmute = macro_mute_task(&state.backend, false);
    if steps.is_empty() {
        push_toast(
            state,
            crate::i18n::tr(
                "запись пуста: нажатий кнопок геймпада не было",
                "recording is empty: no gamepad buttons were pressed",
            )
            .into(),
        );
        return unmute;
    }
    let Some(draft) = &mut state.draft else {
        push_toast(
            state,
            crate::i18n::tr(
                "профиль не загружен — макрос не сохранён",
                "profile not loaded — macro not saved",
            )
            .into(),
        );
        return unmute;
    };
    let mut new_idx = 0usize;
    let mut step_count = 0usize;
    draft.edit(|p| {
        let mut n = p.combos.len() + 1;
        let mut name = crate::tr_format!("макрос{n}", "macro{n}");
        while p.combos.iter().any(|c| c.name == name) {
            n += 1;
            name = crate::tr_format!("макрос{n}", "macro{n}");
        }
        new_idx = p.combos.len();
        step_count = steps.len();
        p.combos.push(Combo {
            name,
            steps,
            repeat: 1,
        });
    });
    state.combo_selected = Some(new_idx);
    let mut notice = crate::tr_format!(
        "макрос записан: {step_count} шагов — отредактируйте и назначьте на кнопку действием «Макрос (комбо)»", "macro recorded: {step_count} steps — edit it and assign it to a button with the “Macro (combo)” action"
    );
    if truncated {
        notice.push_str(crate::i18n::tr(
            " (достигнут лимит событий записи)",
            " (recording event limit reached)",
        ));
    }
    push_toast(state, notice);
    unmute
}

pub(crate) fn motion_task(state: &mut FlyStation, force: bool) -> Task<Message> {
    if state.motion_in_flight && !force {
        return Task::none();
    }
    state.motion_in_flight = true;
    state.motion_seq = state.motion_seq.wrapping_add(1);
    let seq = state.motion_seq;
    Task::perform(state.backend.load_motion(), move |result| {
        Message::MotionLoaded(seq, result)
    })
}

pub(crate) fn profile_task(state: &mut FlyStation, force: bool) -> Task<Message> {
    if state.profile_in_flight && !force {
        return Task::none();
    }
    state.profile_in_flight = true;
    state.profile_seq = state.profile_seq.wrapping_add(1);
    let seq = state.profile_seq;
    Task::perform(state.backend.load_profile(), move |result| {
        Message::ProfileLoaded(seq, result)
    })
}

pub(crate) fn profiles_task(state: &mut FlyStation, force: bool) -> Task<Message> {
    if state.profiles_in_flight && !force {
        return Task::none();
    }
    state.profiles_in_flight = true;
    state.profiles_seq = state.profiles_seq.wrapping_add(1);
    let seq = state.profiles_seq;
    Task::perform(state.backend.list_profiles(), move |result| {
        Message::ProfilesLoaded(seq, result)
    })
}

/// Multi-gamepad switcher (Phase 2): refresh the connected-pad list.
pub(crate) fn devices_task(state: &mut FlyStation, force: bool) -> Task<Message> {
    if state.devices_in_flight && !force {
        return Task::none();
    }
    state.devices_in_flight = true;
    state.devices_seq = state.devices_seq.wrapping_add(1);
    let seq = state.devices_seq;
    Task::perform(state.backend.list_devices(), move |result| {
        Message::DevicesLoaded(seq, result)
    })
}

/// Choose the active pad; on success the daemon switches sessions and the next
/// snapshot/devices refresh reflects it.
pub(crate) fn select_device_task(state: &mut FlyStation, id: Option<String>) -> Task<Message> {
    Task::perform(state.backend.select_device(id), Message::DeviceSelected)
}

/// Global rumble pattern library ("Rumble patterns" panel).
pub(crate) fn rumble_lib_task(state: &mut FlyStation, force: bool) -> Task<Message> {
    if state.rumble_lib_in_flight && !force {
        return Task::none();
    }
    state.rumble_lib_in_flight = true;
    Task::perform(
        state.backend.list_rumble_patterns(),
        Message::RumbleLibLoaded,
    )
}

pub(crate) fn rumble_save_task(
    state: &mut FlyStation,
    pattern: input_engine::rumble::RumblePattern,
) -> Task<Message> {
    Task::perform(
        state.backend.save_rumble_pattern(pattern),
        Message::RumblePatternSaved,
    )
}

pub(crate) fn rumble_delete_task(state: &mut FlyStation, name: String) -> Task<Message> {
    Task::perform(
        state.backend.delete_rumble_pattern(name),
        Message::RumblePatternDeleted,
    )
}

pub(crate) fn rumble_preview_task(
    state: &mut FlyStation,
    steps: Vec<input_engine::rumble::RumbleStep>,
    looped: bool,
) -> Task<Message> {
    Task::perform(
        state.backend.test_rumble_pattern(steps, looped),
        Message::RumblePreviewDone,
    )
}

pub(crate) fn rumble_stop_preview_task(state: &mut FlyStation) -> Task<Message> {
    Task::perform(
        state.backend.stop_rumble_preview(),
        Message::RumblePreviewStopped,
    )
}

pub(crate) fn named_for_apply_task(
    backend: &std::sync::Arc<dyn DeviceBackend>,
    stem: String,
) -> Task<Message> {
    Task::perform(backend.load_named_profile(stem.clone()), move |result| {
        Message::NamedProfileForApply {
            stem: stem.clone(),
            result,
        }
    })
}

pub(crate) fn named_for_preview_task(
    backend: &std::sync::Arc<dyn DeviceBackend>,
    stem: String,
) -> Task<Message> {
    Task::perform(backend.load_named_profile(stem.clone()), move |result| {
        Message::NamedProfileForPreview {
            source_stem: stem.clone(),
            result,
        }
    })
}

pub(crate) fn named_for_duplicate_task(
    backend: &std::sync::Arc<dyn DeviceBackend>,
    stem: String,
) -> Task<Message> {
    Task::perform(backend.load_named_profile(stem.clone()), move |result| {
        Message::NamedProfileForDuplicate {
            source_stem: stem.clone(),
            result,
        }
    })
}

pub(crate) fn delete_profile_task(
    backend: &std::sync::Arc<dyn DeviceBackend>,
    stem: String,
    toml: Option<String>,
) -> Task<Message> {
    Task::perform(backend.delete_profile(stem.clone()), move |result| {
        Message::ProfileDeleted {
            stem: stem.clone(),
            toml: toml.clone(),
            result,
        }
    })
}

pub(crate) fn live_state_task(state: &mut FlyStation) -> Task<Message> {
    if state.live_in_flight {
        return Task::none();
    }
    state.live_in_flight = true;
    state.live_seq = state.live_seq.wrapping_add(1);
    let seq = state.live_seq;
    Task::perform(state.backend.load_live_state(), move |result| {
        Message::LiveStateLoaded(seq, result)
    })
}

pub(crate) fn led_task(
    state: &mut FlyStation,
    force_request: bool,
    force_poll: bool,
) -> Task<Message> {
    if state.led_in_flight && !force_poll {
        return Task::none();
    }
    state.led_in_flight = true;
    state.led_seq = state.led_seq.wrapping_add(1);
    let seq = state.led_seq;
    Task::perform(
        state.backend.load_led_config(force_request),
        move |result| Message::LedLoaded(seq, result),
    )
}

pub(crate) fn device_config_task(
    state: &mut FlyStation,
    force_request: bool,
    force_poll: bool,
) -> Task<Message> {
    if state.device_in_flight && !force_poll {
        return Task::none();
    }
    state.device_in_flight = true;
    state.device_seq = state.device_seq.wrapping_add(1);
    let seq = state.device_seq;
    Task::perform(
        state.backend.load_device_config(force_request),
        move |result| Message::DeviceConfigLoaded(seq, result),
    )
}

pub(crate) fn sleep_task(
    state: &mut FlyStation,
    force_request: bool,
    force_poll: bool,
) -> Task<Message> {
    if state.sleep_in_flight && !force_poll {
        return Task::none();
    }
    state.sleep_in_flight = true;
    state.sleep_seq = state.sleep_seq.wrapping_add(1);
    let seq = state.sleep_seq;
    Task::perform(
        state.backend.load_sleep_timeout(force_request),
        move |result| Message::SleepLoaded(seq, result),
    )
}

pub(crate) fn apply_profile_task(
    backend: &std::sync::Arc<dyn DeviceBackend>,
    toml: String,
    stem: Option<String>,
) -> Task<Message> {
    Task::perform(backend.apply_profile(toml, stem), Message::ProfileApplied)
}

pub(crate) fn save_profile_task(
    backend: &std::sync::Arc<dyn DeviceBackend>,
    toml: String,
) -> Task<Message> {
    Task::perform(backend.save_profile_file(toml), Message::ProfileSaved)
}

/// Home directory the OS way (audit 2026-12-10, stage 6): HOME on unix,
/// USERPROFILE on Windows; neither present — `.` (previous behavior).
pub(crate) fn home_dir() -> std::path::PathBuf {
    #[cfg(windows)]
    if let Some(profile) = std::env::var_os("USERPROFILE").filter(|v| !v.is_empty()) {
        return std::path::PathBuf::from(profile);
    }
    std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("."))
}

/// UI settings file: `dirs::config_dir()/flystation/ui-settings.toml` — the
/// same base as profiles/patterns (%APPDATA%\flystation on Windows,
/// ~/.config/flystation on Linux). Audit 2026-12-18, P3-9: it used to be
/// hardcoded to home/.config, which on Windows diverged from the %APPDATA%
/// location the daemon uses for profiles.
pub(crate) fn app_settings_path() -> std::path::PathBuf {
    app_settings_path_from(&dirs::config_dir().unwrap_or_else(home_dir))
}

/// Pure layout helper (testable without the environment).
fn app_settings_path_from(config_base: &std::path::Path) -> std::path::PathBuf {
    config_base.join("flystation").join("ui-settings.toml")
}

/// The pre-P3-9 location (home/.config/flystation). Read once as a migration
/// fallback when the new file does not exist yet, so existing Windows users
/// keep their settings; the next save writes the new location.
fn legacy_app_settings_path() -> std::path::PathBuf {
    legacy_app_settings_path_from(&home_dir())
}

fn legacy_app_settings_path_from(home: &std::path::Path) -> std::path::PathBuf {
    home.join(".config")
        .join("flystation")
        .join("ui-settings.toml")
}

pub(crate) fn load_app_settings() -> AppSettings {
    // New location first, then the legacy file (migration fallback).
    let content = std::fs::read_to_string(app_settings_path())
        .or_else(|_| std::fs::read_to_string(legacy_app_settings_path()));
    match content {
        Ok(s) => AppSettings::from_toml(&s),
        Err(_) => AppSettings::default(),
    }
}

pub(crate) fn load_app_settings_task() -> Task<Message> {
    Task::perform(async { load_app_settings() }, Message::AppSettingsLoaded)
}

fn write_app_settings(settings: &AppSettings) -> Result<(), String> {
    let path = app_settings_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    flystation_ipc::write_file_atomic(&path, &settings.to_toml()).map_err(|e| e.to_string())
}

pub(crate) fn save_app_settings_task(settings: AppSettings) -> Task<Message> {
    Task::perform(
        async move { write_app_settings(&settings) },
        Message::AppSettingsSaved,
    )
}

/// Autosave for choices that must survive closing the app without an
/// explicit "Save settings" press (language, sidebar width).
pub(crate) fn save_app_settings_silent_task(settings: AppSettings) -> Task<Message> {
    Task::perform(
        async move { write_app_settings(&settings) },
        Message::AppSettingsAutosaved,
    )
}

/// Daemon log directory: flystation_ipc::log_dir (XDG state on Linux,
/// %LOCALAPPDATA%\flystation\logs on Windows) — same as the daemon itself.
pub(crate) fn daemon_log_dir() -> std::path::PathBuf {
    flystation_ipc::log_dir().unwrap_or_else(|| std::path::PathBuf::from("flystation").join("logs"))
}

/// The last 40 lines of the newest daemon log file. File reading is
/// in spawn_blocking inside a Task, not in update/view and not on a runtime thread.
pub(crate) fn load_log_task() -> Task<Message> {
    Task::perform(
        async move {
            tokio::task::spawn_blocking(|| {
                let dir = daemon_log_dir();
                let mut newest: Option<(std::time::SystemTime, std::path::PathBuf)> = None;
                let entries = std::fs::read_dir(&dir).map_err(|e| {
                    crate::tr_format!(
                        "не удалось открыть {}: {e}",
                        "could not open {}: {e}",
                        dir.display()
                    )
                })?;
                for entry in entries.flatten() {
                    let path = entry.path();
                    let is_log = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map(|n| n.starts_with("flystation.log"))
                        .unwrap_or(false);
                    if !is_log {
                        continue;
                    }
                    let Ok(meta) = entry.metadata() else { continue };
                    let Ok(modified) = meta.modified() else {
                        continue;
                    };
                    if newest.as_ref().map(|(t, _)| modified > *t).unwrap_or(true) {
                        newest = Some((modified, path));
                    }
                }
                let Some((_, path)) = newest else {
                    return Err(crate::tr_format!(
                        "в {} нет файлов flystation.log*",
                        "no flystation.log* files in {}",
                        dir.display()
                    ));
                };
                // Bounded tail: seek to the last 64 KiB instead of reading
                // the whole (potentially multi-MB) log file.
                use std::io::{Read as _, Seek as _, SeekFrom};
                let mut file = std::fs::File::open(&path).map_err(|e| {
                    crate::tr_format!(
                        "не удалось прочитать {}: {e}",
                        "could not read {}: {e}",
                        path.display()
                    )
                })?;
                let len = file.metadata().map(|m| m.len()).unwrap_or(0);
                let skip = len.saturating_sub(64 * 1024);
                if skip > 0 {
                    file.seek(SeekFrom::Start(skip))
                        .map_err(|e| e.to_string())?;
                }
                let mut text = String::new();
                file.read_to_string(&mut text).map_err(|e| e.to_string())?;
                // Drop a partial first line left by the seek.
                if skip > 0 {
                    if let Some(idx) = text.find('\n') {
                        text.drain(..=idx);
                    }
                }
                let lines: Vec<&str> = text.lines().collect();
                let start = lines.len().saturating_sub(40);
                Ok(crate::tr_format!(
                    "{} (последние {} строк)\n{}",
                    "{} (last {} lines)\n{}",
                    path.display(),
                    lines.len() - start,
                    lines[start..].join("\n")
                ))
            })
            .await
            .map_err(|e| {
                crate::tr_format!(
                    "задача чтения лога прервана: {e}",
                    "log reading task interrupted: {e}"
                )
            })?
        },
        Message::LogLoaded,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn app_settings_path_uses_config_dir_with_legacy_layout() {
        // Audit 2026-12-18, P3-9: the new file lives under config_dir
        // (alongside profiles), the legacy one under home/.config. On Linux
        // config_dir == home/.config so they coincide (no migration needed);
        // on Windows they differ (%APPDATA% vs %USERPROFILE%\.config).
        assert_eq!(
            app_settings_path_from(Path::new("/cfg")),
            Path::new("/cfg/flystation/ui-settings.toml")
        );
        assert_eq!(
            legacy_app_settings_path_from(Path::new("/home/u")),
            Path::new("/home/u/.config/flystation/ui-settings.toml")
        );
        // Same base name, different roots — the migration fallback reads the
        // legacy root only when the new file is absent.
        assert_eq!(
            app_settings_path_from(Path::new("/home/u/.config")),
            legacy_app_settings_path_from(Path::new("/home/u"))
        );
    }
}
