//! Handler for the "Rumble patterns" panel: local editing
//! of a pattern (`rumble_edit`) and exchange with the daemon's global library
//! (load/save/delete via IPC). Binding to buttons is in
//! the layout inspector (stage 4), here only the library and the builder.

use super::*;
use input_engine::rumble::{RumblePattern, RumbleStep};

fn default_rumble_step() -> RumbleStep {
    RumbleStep::Rumble {
        left: 200,
        right: 200,
        left_trigger: 0,
        right_trigger: 0,
        duration_ms: 100,
    }
}

pub(crate) fn update_rumble_patterns(
    state: &mut FlyStation,
    msg: RumblePatternsMessage,
) -> Task<Message> {
    match msg {
        RumblePatternsMessage::Select(i) => {
            state.rumble_sel = Some(i);
            state.rumble_edit = state.rumble_lib.get(i).cloned();
            state.number_edit = None;
            Task::none()
        }
        RumblePatternsMessage::Add => {
            let n = state.rumble_lib.len() + 1;
            state.rumble_sel = None;
            state.rumble_edit = Some(RumblePattern {
                name: format!("pattern{n}"),
                steps: vec![default_rumble_step()],
                looped: false,
                description: None,
            });
            Task::none()
        }
        RumblePatternsMessage::Delete(i) => {
            let Some(p) = state.rumble_lib.get(i) else {
                return Task::none();
            };
            let name = p.name.clone();
            if state.rumble_sel == Some(i) {
                state.rumble_sel = None;
                state.rumble_edit = None;
            }
            rumble_delete_task(state, name)
        }
        RumblePatternsMessage::Save => {
            let Some(p) = state.rumble_edit.clone() else {
                return Task::none();
            };
            if let Err(e) = p.validate() {
                push_toast(
                    state,
                    crate::tr_format!("паттерн не сохранён: {e}", "pattern not saved: {e}"),
                );
                return Task::none();
            }
            rumble_save_task(state, p)
        }
        RumblePatternsMessage::Preview => {
            let Some(p) = state.rumble_edit.clone() else {
                return Task::none();
            };
            if let Err(e) = p.validate() {
                push_toast(state, crate::tr_format!("превью: {e}", "preview: {e}"));
                return Task::none();
            }
            rumble_preview_task(state, p.steps, p.looped)
        }
        RumblePatternsMessage::StopPreview => rumble_stop_preview_task(state),
        RumblePatternsMessage::NameChanged(s) => {
            if let Some(p) = &mut state.rumble_edit {
                p.name = s;
            }
            Task::none()
        }
        RumblePatternsMessage::DescriptionChanged(s) => {
            if let Some(p) = &mut state.rumble_edit {
                p.description = if s.trim().is_empty() { None } else { Some(s) };
            }
            Task::none()
        }
        RumblePatternsMessage::AddRumbleStep => {
            if let Some(p) = &mut state.rumble_edit {
                p.steps.push(default_rumble_step());
            }
            Task::none()
        }
        RumblePatternsMessage::AddPauseStep => {
            if let Some(p) = &mut state.rumble_edit {
                p.steps.push(RumbleStep::Pause { ms: 100 });
            }
            Task::none()
        }
        RumblePatternsMessage::DeleteStep(j) => {
            if let Some(p) = &mut state.rumble_edit {
                if j < p.steps.len() {
                    p.steps.remove(j);
                }
            }
            Task::none()
        }
        RumblePatternsMessage::MoveStepUp(j) => {
            if let Some(p) = &mut state.rumble_edit {
                if j > 0 && j < p.steps.len() {
                    p.steps.swap(j, j - 1);
                }
            }
            Task::none()
        }
        RumblePatternsMessage::MoveStepDown(j) => {
            if let Some(p) = &mut state.rumble_edit {
                if j + 1 < p.steps.len() {
                    p.steps.swap(j, j + 1);
                }
            }
            Task::none()
        }
        RumblePatternsMessage::StrengthChanged(j, v) => {
            if let Some(p) = &mut state.rumble_edit {
                if let Some(RumbleStep::Rumble { left, right, .. }) = p.steps.get_mut(j) {
                    let v = v.clamp(0.0, 255.0) as u8;
                    *left = v;
                    *right = v;
                }
            }
            Task::none()
        }
        RumblePatternsMessage::DurationChanged(j, v) => {
            if let Some(p) = &mut state.rumble_edit {
                if let Some(RumbleStep::Rumble { duration_ms, .. }) = p.steps.get_mut(j) {
                    *duration_ms = v.clamp(1.0, 10_000.0) as u64;
                }
            }
            Task::none()
        }
        RumblePatternsMessage::PauseChanged(j, v) => {
            if let Some(p) = &mut state.rumble_edit {
                if let Some(RumbleStep::Pause { ms }) = p.steps.get_mut(j) {
                    *ms = v.clamp(0.0, 60_000.0) as u64;
                }
            }
            Task::none()
        }
        RumblePatternsMessage::LoopChanged(b) => {
            if let Some(p) = &mut state.rumble_edit {
                p.looped = b;
            }
            Task::none()
        }
        RumblePatternsMessage::ToggleAdvanced => {
            state.rumble_advanced = !state.rumble_advanced;
            Task::none()
        }
        RumblePatternsMessage::MotorChanged(j, mi, v) => {
            if let Some(p) = &mut state.rumble_edit {
                if let Some(RumbleStep::Rumble {
                    left,
                    right,
                    left_trigger,
                    right_trigger,
                    ..
                }) = p.steps.get_mut(j)
                {
                    let v = v.clamp(0.0, 255.0) as u8;
                    match mi {
                        0 => *left = v,
                        1 => *right = v,
                        2 => *left_trigger = v,
                        3 => *right_trigger = v,
                        _ => {}
                    }
                }
            }
            Task::none()
        }
        RumblePatternsMessage::NumberEditStarted(target) => start_number_edit(state, target),
        RumblePatternsMessage::NumberTextChanged(text) => {
            if let Some(e) = &mut state.number_edit {
                e.text = text;
            }
            Task::none()
        }
        RumblePatternsMessage::NumberSubmitted => submit_number_edit(state),
    }
}

/// Library load result (called from the main dispatcher).
pub(crate) fn rumble_lib_loaded(
    state: &mut FlyStation,
    result: Result<Vec<RumblePattern>, String>,
) -> Task<Message> {
    state.rumble_lib_in_flight = false;
    match result {
        Ok(lib) => {
            state.rumble_lib = lib;
            state.rumble_lib_error = None;
            // Select the saved pattern by name if we were editing one.
            if let Some(edit) = &state.rumble_edit {
                state.rumble_sel = state.rumble_lib.iter().position(|p| p.name == edit.name);
            }
        }
        Err(e) => state.rumble_lib_error = Some(e),
    }
    Task::none()
}

pub(crate) fn rumble_pattern_saved(
    state: &mut FlyStation,
    result: Result<(), String>,
) -> Task<Message> {
    match result {
        Ok(()) => {
            push_toast(
                state,
                crate::i18n::tr(
                    "паттерн сохранён в библиотеку",
                    "pattern saved to the library",
                )
                .into(),
            );
            rumble_lib_task(state, true)
        }
        Err(e) => {
            push_toast(
                state,
                crate::tr_format!(
                    "не удалось сохранить паттерн: {e}",
                    "could not save the pattern: {e}"
                ),
            );
            Task::none()
        }
    }
}

pub(crate) fn rumble_pattern_deleted(
    state: &mut FlyStation,
    result: Result<(), String>,
) -> Task<Message> {
    match result {
        Ok(()) => {
            push_toast(
                state,
                crate::i18n::tr("паттерн удалён", "pattern deleted").into(),
            );
            rumble_lib_task(state, true)
        }
        Err(e) => {
            push_toast(
                state,
                crate::tr_format!(
                    "не удалось удалить паттерн: {e}",
                    "could not delete the pattern: {e}"
                ),
            );
            Task::none()
        }
    }
}

pub(crate) fn rumble_preview_done(
    state: &mut FlyStation,
    result: Result<(), String>,
) -> Task<Message> {
    match result {
        Ok(()) => push_toast(
            state,
            crate::i18n::tr(
                "превью запущено — «Стоп» останавливает",
                "preview started — “Stop” stops it",
            )
            .into(),
        ),
        Err(e) => push_toast(
            state,
            crate::tr_format!("превью не удалось: {e}", "preview failed: {e}"),
        ),
    }
    Task::none()
}

pub(crate) fn rumble_preview_stopped(
    state: &mut FlyStation,
    result: Result<(), String>,
) -> Task<Message> {
    if let Err(e) = result {
        push_toast(
            state,
            crate::tr_format!(
                "не удалось остановить превью: {e}",
                "could not stop the preview: {e}"
            ),
        );
    }
    Task::none()
}
