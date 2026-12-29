use super::*;

pub(crate) fn update_combos(state: &mut FlyStation, msg: CombosMessage) -> Task<Message> {
    use input_engine::combos::ComboStep;
    match msg {
        CombosMessage::Select(idx) => {
            state.combo_selected = Some(idx);
            Task::none()
        }
        CombosMessage::StartRecording => start_macro_recording(state),
        CombosMessage::StopRecording => stop_macro_recording(state),
        CombosMessage::CancelRecording => cancel_macro_recording(state),
        CombosMessage::CaptureKey(idx, j) => {
            state.layout_key_capture = false;
            state.combo_key_capture = Some((idx, j));
            Task::none()
        }
        CombosMessage::CancelKeyCapture => {
            state.combo_key_capture = None;
            cancel_button_capture(state)
        }
        CombosMessage::KeyCaptured(code) => {
            let Some((idx, j)) = state.combo_key_capture.take() else {
                return Task::none();
            };
            if let Some(draft) = &mut state.draft {
                draft.edit(|p| {
                    if let Some(
                        ComboStep::PressKey { code: c } | ComboStep::ReleaseKey { code: c },
                    ) = p.combos.get_mut(idx).and_then(|c| c.steps.get_mut(j))
                    {
                        *c = code.clone();
                    }
                });
            }
            push_toast(
                state,
                crate::tr_format!("клавиша записана: {code}", "key recorded: {code}"),
            );
            Task::none()
        }
        CombosMessage::CaptureButton(idx, j) => {
            if state
                .status
                .as_ref()
                .map(|s| s.device_connected)
                .unwrap_or(false)
            {
                state.combo_key_capture = None;
                state.combo_button_capture = None;
                state.combo_button_capture = Some((idx, j));
                state.combo_button_armed = false;
                state.combo_button_seq = 0;
                // Mute silences the output, the first request skips the buffer history.
                Task::batch([
                    macro_mute_task(&state.backend, true),
                    button_events_task(state, 0, true),
                ])
            } else {
                push_toast(
                    state,
                    crate::i18n::tr(
                        "запись кнопки недоступна: устройство не подключено",
                        "button recording unavailable: device not connected",
                    )
                    .into(),
                );
                Task::none()
            }
        }
        CombosMessage::CancelButtonCapture => {
            state.combo_button_capture = None;
            state.combo_button_armed = false;
            macro_mute_task(&state.backend, false)
        }
        CombosMessage::NumberEditStarted(target) => start_number_edit(state, target),
        CombosMessage::NumberTextChanged(text) => {
            change_number_text(state, text);
            Task::none()
        }
        CombosMessage::SliderReleased => {
            if let Some(draft) = &mut state.draft {
                draft.commit_transient();
            }
            Task::none()
        }
        CombosMessage::NumberSubmitted => {
            let task = submit_number_edit(state);
            if let Some(draft) = &mut state.draft {
                draft.commit_transient();
            }
            task
        }
        CombosMessage::AddCombo => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            let mut new_idx = 0usize;
            draft.edit(|p| {
                let mut n = p.combos.len() + 1;
                let mut name = format!("combo{n}");
                while p.combos.iter().any(|c| c.name == name) {
                    n += 1;
                    name = format!("combo{n}");
                }
                new_idx = p.combos.len();
                p.combos.push(input_engine::combos::Combo {
                    name,
                    steps: vec![
                        ComboStep::PressKey {
                            code: "KEY_R".into(),
                        },
                        ComboStep::Pause { ms: 100 },
                        ComboStep::ReleaseKey {
                            code: "KEY_R".into(),
                        },
                    ],
                    repeat: 1,
                });
            });
            state.combo_selected = Some(new_idx);
            Task::none()
        }
        CombosMessage::Delete(idx) => {
            state.combo_key_capture = None;
            let unmute_task = cancel_button_capture(state);
            state.number_edit = None;
            let Some((name, used)) = state.draft.as_ref().and_then(|d| {
                let p = d.current();
                let c = p.combos.get(idx)?;
                let used = p
                    .layers
                    .iter()
                    .flat_map(|l| l.map.values())
                    .any(|a| matches!(a, Action::Combo { name: n } if n == &c.name));
                Some((c.name.clone(), used))
            }) else {
                return Task::none();
            };
            if used {
                push_toast(
                    state,
                    crate::tr_format!(
                        "комбо {name} используется в раскладке — сначала уберите действие Combo",
                        "combo {name} is used in the layout — remove the Combo action first"
                    ),
                );
                return Task::none();
            }
            if let Some(draft) = &mut state.draft {
                draft.edit(|p| {
                    if idx < p.combos.len() {
                        p.combos.remove(idx);
                    }
                });
            }
            if state.combo_selected == Some(idx) {
                state.combo_selected = None;
            }
            unmute_task
        }
        CombosMessage::NameChanged(idx, s) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(combo) = p.combos.get_mut(idx) {
                    let old = combo.name.clone();
                    combo.name = s.clone();
                    for layer in &mut p.layers {
                        for action in layer.map.values_mut() {
                            if let Action::Combo { name } = action {
                                if *name == old {
                                    *name = s.clone();
                                }
                            }
                        }
                    }
                }
            });
            Task::none()
        }
        CombosMessage::RepeatChanged(idx, v) => {
            if matches!(state.number_edit.as_ref().map(|e| &e.target), Some(NumberTarget::ComboRepeat(i)) if *i == idx)
            {
                state.number_edit = None;
            }
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| {
                if let Some(c) = p.combos.get_mut(idx) {
                    c.repeat = v.min(input_engine::combos::MAX_COMBO_REPEAT);
                }
            });
            Task::none()
        }
        CombosMessage::AddStep(idx, kind) => {
            let step = combos::default_step(kind);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(c) = p.combos.get_mut(idx) {
                    c.steps.push(step);
                }
            });
            Task::none()
        }
        CombosMessage::DeleteStep(idx, j) => {
            state.combo_key_capture = None;
            let unmute_task = cancel_button_capture(state);
            state.number_edit = None;
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(c) = p.combos.get_mut(idx) {
                    if j < c.steps.len() {
                        c.steps.remove(j);
                    }
                }
            });
            unmute_task
        }
        CombosMessage::MoveStepUp(idx, j) => {
            state.combo_key_capture = None;
            let unmute_task = cancel_button_capture(state);
            state.number_edit = None;
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(c) = p.combos.get_mut(idx) {
                    if j > 0 && j < c.steps.len() {
                        c.steps.swap(j - 1, j);
                    }
                }
            });
            unmute_task
        }
        CombosMessage::MoveStepDown(idx, j) => {
            state.combo_key_capture = None;
            let unmute_task = cancel_button_capture(state);
            state.number_edit = None;
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(c) = p.combos.get_mut(idx) {
                    if j + 1 < c.steps.len() {
                        c.steps.swap(j, j + 1);
                    }
                }
            });
            unmute_task
        }
        CombosMessage::StepTargetChanged(idx, j, s) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(step) = p.combos.get_mut(idx).and_then(|c| c.steps.get_mut(j)) {
                    match step {
                        ComboStep::PressButton { code }
                        | ComboStep::ReleaseButton { code }
                        | ComboStep::PressKey { code }
                        | ComboStep::ReleaseKey { code } => *code = s,
                        ComboStep::PressMouse { button } | ComboStep::ReleaseMouse { button } => {
                            *button = s
                        }
                        _ => {}
                    }
                }
            });
            Task::none()
        }
        CombosMessage::StepNumberChanged(idx, j, v) => {
            if matches!(state.number_edit.as_ref().map(|e| &e.target), Some(NumberTarget::ComboStep(i, k)) if *i == idx && *k == j)
            {
                state.number_edit = None;
            }
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| {
                if let Some(step) = p.combos.get_mut(idx).and_then(|c| c.steps.get_mut(j)) {
                    match step {
                        ComboStep::Pause { ms } => {
                            *ms = v.min(input_engine::combos::MAX_COMBO_PAUSE_MS)
                        }
                        ComboStep::Rumble { duration_ms, .. } => *duration_ms = v.min(10_000),
                        _ => {}
                    }
                }
            });
            Task::none()
        }
    }
}
