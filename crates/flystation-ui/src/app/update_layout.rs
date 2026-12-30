use super::*;

pub(crate) fn layout_layer_name(state: &FlyStation) -> String {
    if let Some(name) = &state.layout_layer {
        let exists = state
            .draft
            .as_ref()
            .map(|d| d.current().layers.iter().any(|l| &l.name == name))
            .unwrap_or(true);
        if exists {
            return name.clone();
        }
    }
    state
        .draft
        .as_ref()
        .and_then(|d| d.current().layers.first().map(|l| l.name.clone()))
        .unwrap_or_else(|| "base".to_string())
}

pub(crate) fn update_layout(state: &mut FlyStation, msg: LayoutMessage) -> Task<Message> {
    match msg {
        LayoutMessage::SelectButton(name) => {
            state.layout_key_capture = false;
            state.layout_selected = Some(name);
            state.mapping_panel = MappingPanel::Button;
            Task::none()
        }
        LayoutMessage::ToggleAdvanced => {
            state.advanced_open = !state.advanced_open;
            Task::none()
        }
        LayoutMessage::SelectLayer(name) => {
            state.layout_key_capture = false;
            state.layout_layer = Some(name);
            Task::none()
        }
        LayoutMessage::SearchChanged(s) => {
            state.layout_search = s;
            Task::none()
        }
        LayoutMessage::SetView(view) => {
            state.layout_view = view;
            Task::none()
        }
        LayoutMessage::NewLayerNameChanged(s) => {
            state.layout_new_layer = s;
            Task::none()
        }
        LayoutMessage::SetActionKind(kind) => {
            state.layout_key_capture = false;
            let Some(selected) = state.layout_selected.clone() else {
                return Task::none();
            };
            let layer_name = layout_layer_name(state);
            if kind == ActionKindChoice::Combo
                && state
                    .draft
                    .as_ref()
                    .map(|d| d.current().combos.is_empty())
                    .unwrap_or(true)
            {
                push_toast(
                    state,
                    crate::i18n::tr(
                        "в профиле нет комбо — сначала создайте комбо",
                        "the profile has no combos — create a combo first",
                    )
                    .into(),
                );
                return Task::none();
            }
            if kind == ActionKindChoice::Radial
                && state
                    .draft
                    .as_ref()
                    .map(|d| d.current().radial_menus.is_empty())
                    .unwrap_or(true)
            {
                push_toast(
                    state,
                    crate::i18n::tr(
                        "в профиле нет radial-меню — сначала создайте radial-меню",
                        "the profile has no radial menu — create a radial menu first",
                    )
                    .into(),
                );
                return Task::none();
            }
            let shift_target = state
                .draft
                .as_ref()
                .and_then(|d| {
                    d.current()
                        .layers
                        .iter()
                        .find(|l| l.name != layer_name)
                        .map(|l| l.name.clone())
                })
                .unwrap_or_else(|| layer_name.clone());
            let combo_name = state
                .draft
                .as_ref()
                .and_then(|d| d.current().combos.first().map(|c| c.name.clone()));
            let radial_name = state
                .draft
                .as_ref()
                .and_then(|d| d.current().radial_menus.first().map(|m| m.name.clone()));
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) else {
                    return;
                };
                if kind == ActionKindChoice::None {
                    layer.map.remove(&selected);
                    layer.activators.remove(&selected);
                    return;
                }
                let existing = layer.map.get(&selected).cloned();
                let action = match kind {
                    ActionKindChoice::None => return, // guarded by the early return above
                    ActionKindChoice::Button => Action::Button {
                        code: match &existing {
                            Some(Action::Button { code }) => code.clone(),
                            _ => "A".to_string(),
                        },
                    },
                    ActionKindChoice::Key => Action::Key {
                        code: match &existing {
                            Some(Action::Key { code }) => code.clone(),
                            _ => "KEY_A".to_string(),
                        },
                    },
                    ActionKindChoice::MouseButton => Action::MouseButton {
                        button: match &existing {
                            Some(Action::MouseButton { button }) => button.clone(),
                            _ => "BTN_LEFT".to_string(),
                        },
                    },
                    ActionKindChoice::Turbo => Action::Turbo {
                        code: match &existing {
                            Some(Action::Turbo { code, .. }) | Some(Action::Button { code }) => {
                                code.clone()
                            }
                            _ => "A".to_string(),
                        },
                        rate_hz: match &existing {
                            Some(Action::Turbo { rate_hz, .. }) => *rate_hz,
                            _ => 10,
                        },
                    },
                    ActionKindChoice::Toggle => Action::Toggle {
                        code: match &existing {
                            Some(Action::Toggle { code }) => code.clone(),
                            _ => "A".to_string(),
                        },
                    },
                    ActionKindChoice::Shift => Action::Shift {
                        layer: shift_target.clone(),
                    },
                    ActionKindChoice::Combo => Action::Combo {
                        name: combo_name.clone().unwrap_or_default(),
                    },
                    ActionKindChoice::Chord => Action::Chord {
                        targets: match &existing {
                            Some(Action::Chord { targets }) => targets.clone(),
                            _ => vec!["key:KEY_LEFTCTRL".into(), "key:KEY_C".into()],
                        },
                    },
                    ActionKindChoice::Radial => Action::Radial {
                        menu: match &existing {
                            Some(Action::Radial { menu }) => menu.clone(),
                            _ => radial_name.clone().unwrap_or_default(),
                        },
                    },
                    ActionKindChoice::GyroToggle => Action::GyroToggle,
                    ActionKindChoice::GyroOn => Action::GyroOn,
                    ActionKindChoice::GyroOff => Action::GyroOff,
                };
                layer.map.insert(selected.clone(), action);
            });
            // "Key" immediately starts recording: the user presses
            // a physical key instead of typing KEY_* manually.
            if kind == ActionKindChoice::Key {
                state.layout_key_capture = true;
            }
            Task::none()
        }
        LayoutMessage::TargetChanged(target) => {
            let target = target.trim().to_string();
            if target.is_empty() {
                return Task::none();
            }
            let Some(selected) = state.layout_selected.clone() else {
                return Task::none();
            };
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) else {
                    return;
                };
                if let Some(action) = layer.map.get_mut(&selected) {
                    match action {
                        Action::Button { code }
                        | Action::Key { code }
                        | Action::Turbo { code, .. }
                        | Action::Toggle { code } => *code = target.clone(),
                        Action::MouseButton { button } => *button = target.clone(),
                        Action::Shift { layer } => *layer = target.clone(),
                        Action::Combo { name } => *name = target.clone(),
                        Action::Radial { menu } => *menu = target.clone(),
                        // Chord targets are edited by separate messages,
                        // gyro actions have no target.
                        Action::Chord { .. }
                        | Action::GyroToggle
                        | Action::GyroOn
                        | Action::GyroOff => {}
                    }
                }
            });
            Task::none()
        }
        LayoutMessage::StartKeyCapture => {
            state.layout_key_capture = true;
            Task::none()
        }
        LayoutMessage::CancelKeyCapture => {
            state.layout_key_capture = false;
            Task::none()
        }
        LayoutMessage::KeyCaptured(code) => {
            state.layout_key_capture = false;
            let Some(selected) = state.layout_selected.clone() else {
                return Task::none();
            };
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    layer.map.insert(selected, Action::Key { code });
                }
            });
            Task::none()
        }
        LayoutMessage::TurboRateChanged(rate) => {
            let rate_hz = (rate as u32).clamp(1, 50);
            let Some(selected) = state.layout_selected.clone() else {
                return Task::none();
            };
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|profile| {
                let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) else {
                    return;
                };
                if let Some(Action::Turbo { rate_hz: r, .. }) = layer.map.get_mut(&selected) {
                    *r = rate_hz;
                }
            });
            Task::none()
        }
        LayoutMessage::ActivatorKind(kind) => {
            let Some(selected) = state.layout_selected.clone() else {
                return Task::none();
            };
            let layer_name = layout_layer_name(state);
            let has_action = state
                .draft
                .as_ref()
                .and_then(|d| {
                    d.current()
                        .layers
                        .iter()
                        .find(|l| l.name == layer_name)
                        .map(|l| l.map.contains_key(&selected))
                })
                .unwrap_or(false);
            if !has_action {
                push_toast(
                    state,
                    crate::i18n::tr(
                        "сначала задайте действие для кнопки",
                        "set a button action first",
                    )
                    .into(),
                );
                return Task::none();
            }
            if kind != ActivatorKind::Start
                && state
                    .draft
                    .as_ref()
                    .map(|d| {
                        d.current()
                            .layers
                            .iter()
                            .find(|l| l.name == layer_name)
                            .map(|l| {
                                l.activator_bindings
                                    .iter()
                                    .any(|b| b.button == selected && b.kind == kind)
                            })
                            .unwrap_or(false)
                    })
                    .unwrap_or(false)
            {
                push_toast(
                    state,
                    crate::tr_format!(
                        "активатор {} уже назначен дополнительным действием",
                        "activator {} is already assigned as an extra action",
                        layout::activator_label(kind)
                    ),
                );
                return Task::none();
            }
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) else {
                    return;
                };
                if kind == ActivatorKind::Start {
                    layer.activators.remove(&selected);
                } else {
                    let cfg = layer.activators.get(&selected).copied().unwrap_or_default();
                    layer.activators.insert(
                        selected.clone(),
                        ActivatorConfig {
                            kind,
                            window_ms: cfg.window_ms,
                            long_ms: cfg.long_ms,
                        },
                    );
                }
            });
            Task::none()
        }
        LayoutMessage::ActivatorWindow(value) => {
            let window_ms = (value as u64).clamp(1, 5000);
            let Some(selected) = state.layout_selected.clone() else {
                return Task::none();
            };
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|profile| {
                let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) else {
                    return;
                };
                let cfg = layer.activators.get(&selected).copied().unwrap_or_default();
                layer
                    .activators
                    .insert(selected.clone(), ActivatorConfig { window_ms, ..cfg });
            });
            Task::none()
        }
        LayoutMessage::ActivatorLong(value) => {
            let long_ms = (value as u64).clamp(1, 10000);
            let Some(selected) = state.layout_selected.clone() else {
                return Task::none();
            };
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|profile| {
                let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) else {
                    return;
                };
                let cfg = layer.activators.get(&selected).copied().unwrap_or_default();
                layer
                    .activators
                    .insert(selected.clone(), ActivatorConfig { long_ms, ..cfg });
            });
            Task::none()
        }
        LayoutMessage::ClearActivator => {
            let Some(selected) = state.layout_selected.clone() else {
                return Task::none();
            };
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    layer.activators.remove(&selected);
                }
            });
            Task::none()
        }
        LayoutMessage::CreateLayer => {
            let name = state.layout_new_layer.trim().to_string();
            if name.is_empty() {
                push_toast(
                    state,
                    crate::i18n::tr("укажите имя нового слоя", "enter a name for the new layer")
                        .into(),
                );
                return Task::none();
            }
            if state
                .draft
                .as_ref()
                .map(|d| d.current().layers.iter().any(|l| l.name == name))
                .unwrap_or(false)
            {
                push_toast(
                    state,
                    crate::tr_format!("слой {name} уже существует", "layer {name} already exists"),
                );
                return Task::none();
            }
            // t6 (2026-12-19): the engine caps layers at MAX_LAYERS and
            // profile validation rejects an over-limit draft — stop here
            // with a clear message instead of creating an unappliable layer.
            let layer_count = state
                .draft
                .as_ref()
                .map(|d| d.current().layers.len())
                .unwrap_or(0);
            if layer_count >= input_engine::layers::MAX_LAYERS {
                push_toast(
                    state,
                    crate::tr_format!(
                        "слоёв не больше {} — удалите ненужный слой",
                        "no more than {} layers — delete a layer you do not need",
                        input_engine::layers::MAX_LAYERS
                    ),
                );
                return Task::none();
            }
            let source_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                if let Some(src) = profile
                    .layers
                    .iter()
                    .find(|l| l.name == source_name)
                    .cloned()
                {
                    let mut new_layer = src;
                    new_layer.name = name.clone();
                    profile.layers.push(new_layer);
                }
            });
            state.layout_layer = Some(name);
            state.layout_new_layer.clear();
            Task::none()
        }
        LayoutMessage::DeleteLayer => {
            let layer_name = layout_layer_name(state);
            let (len, is_first) = match state.draft.as_ref() {
                Some(d) => (
                    d.current().layers.len(),
                    d.current()
                        .layers
                        .first()
                        .map(|l| l.name == layer_name)
                        .unwrap_or(false),
                ),
                None => return Task::none(),
            };
            if len <= 1 || is_first {
                push_toast(
                    state,
                    crate::i18n::tr(
                        "базовый слой удалить нельзя",
                        "the base layer cannot be deleted",
                    )
                    .into(),
                );
                return Task::none();
            }
            // t6 (2026-12-19): deleting a layer used to leave dangling Shift
            // references (button actions in other layers and `shift:<name>`
            // zone mappings) — the draft then failed validation on apply.
            // Refuse and point at the referencing bindings/zones instead.
            let mut refs: Vec<String> = Vec::new();
            if let Some(d) = state.draft.as_ref() {
                let p = d.current();
                for l in &p.layers {
                    if l.name == layer_name {
                        continue;
                    }
                    for (src, action) in &l.map {
                        if matches!(action, Action::Shift { layer } if layer == &layer_name) {
                            refs.push(crate::tr_format!(
                                "{src} (слой {})",
                                "{src} (layer {})",
                                l.name
                            ));
                        }
                    }
                }
                for (src_label, zones) in [
                    ("LS", &p.analog.left_stick.zones),
                    ("RS", &p.analog.right_stick.zones),
                    ("LT", &p.analog.left_trigger.zones),
                    ("RT", &p.analog.right_trigger.zones),
                ] {
                    for z in zones.iter() {
                        let hit = z.mappings.iter().any(|m| {
                            matches!(
                                input_engine::analog::parse_zone_action(m),
                                Some(input_engine::analog::ZoneAction::Shift(t))
                                    if t.trim() == layer_name
                            )
                        });
                        if hit {
                            refs.push(crate::tr_format!(
                                "зона {} ({src_label})",
                                "zone {} ({src_label})",
                                z.name
                            ));
                        }
                    }
                }
            }
            if !refs.is_empty() {
                let shown = if refs.len() > 3 {
                    format!("{}, … (+{})", refs[..3].join(", "), refs.len() - 3)
                } else {
                    refs.join(", ")
                };
                push_toast(
                    state,
                    crate::tr_format!(
                        "слой {layer_name} используется: {shown} — сначала уберите Shift-ссылки на него", "layer {layer_name} is in use: {shown} — remove Shift references to it first"
                    ),
                );
                return Task::none();
            }
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                profile.layers.retain(|l| l.name != layer_name);
            });
            state.layout_layer = None;
            Task::none()
        }
        LayoutMessage::ClearBinding => {
            let Some(selected) = state.layout_selected.clone() else {
                return Task::none();
            };
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    layer.map.remove(&selected);
                    layer.activators.remove(&selected);
                }
            });
            Task::none()
        }
        LayoutMessage::SetRumblePattern(pattern) => {
            let Some(selected) = state.layout_selected.clone() else {
                return Task::none();
            };
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) else {
                    return;
                };
                match pattern {
                    Some(name) => {
                        let mode = layer
                            .rumble
                            .get(&selected)
                            .map(|b| b.mode)
                            .unwrap_or_default();
                        layer.rumble.insert(
                            selected.clone(),
                            input_engine::rumble::RumbleBinding {
                                pattern: name,
                                mode,
                            },
                        );
                    }
                    None => {
                        layer.rumble.remove(&selected);
                    }
                }
            });
            Task::none()
        }
        LayoutMessage::SetRumbleMode(mode) => {
            let Some(selected) = state.layout_selected.clone() else {
                return Task::none();
            };
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    if let Some(b) = layer.rumble.get_mut(&selected) {
                        b.mode = mode;
                    }
                }
            });
            Task::none()
        }
        LayoutMessage::NumberEditStarted(target) => start_number_edit(state, target),
        LayoutMessage::NumberTextChanged(text) => {
            change_number_text(state, text);
            Task::none()
        }
        LayoutMessage::SliderReleased => {
            // Slider release: the whole drag series is one undo step.
            if let Some(draft) = &mut state.draft {
                draft.commit_transient();
            }
            Task::none()
        }
        LayoutMessage::NumberSubmitted => {
            let task = submit_number_edit(state);
            if let Some(draft) = &mut state.draft {
                draft.commit_transient();
            }
            task
        }
        LayoutMessage::ChordTargetKindChanged(i, kind) => {
            let Some(selected) = state.layout_selected.clone() else {
                return Task::none();
            };
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    if let Some(Action::Chord { targets }) = layer.map.get_mut(&selected) {
                        if let Some(t) = targets.get_mut(i) {
                            let old = layout::ChordTargetKind::from_mapping(t);
                            let code = input_engine::profile::parse_target(t)
                                .map(|(_, c)| c.to_string())
                                .unwrap_or_default();
                            let new_code = if old == kind {
                                code
                            } else {
                                kind.default_code().to_string()
                            };
                            *t = format!("{}{new_code}", kind.prefix());
                        }
                    }
                }
            });
            Task::none()
        }
        LayoutMessage::ChordTargetChanged(i, code) => {
            let Some(selected) = state.layout_selected.clone() else {
                return Task::none();
            };
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    if let Some(Action::Chord { targets }) = layer.map.get_mut(&selected) {
                        if let Some(t) = targets.get_mut(i) {
                            let kind = layout::ChordTargetKind::from_mapping(t);
                            *t = format!("{}{code}", kind.prefix());
                        }
                    }
                }
            });
            Task::none()
        }
        LayoutMessage::AddChordTarget => {
            let Some(selected) = state.layout_selected.clone() else {
                return Task::none();
            };
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    if let Some(Action::Chord { targets }) = layer.map.get_mut(&selected) {
                        if targets.len() < input_engine::profile::MAX_CHORD_TARGETS {
                            targets.push("key:KEY_A".into());
                        }
                    }
                }
            });
            Task::none()
        }
        LayoutMessage::DeleteChordTarget(i) => {
            let Some(selected) = state.layout_selected.clone() else {
                return Task::none();
            };
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    if let Some(Action::Chord { targets }) = layer.map.get_mut(&selected) {
                        if i < targets.len() {
                            targets.remove(i);
                        }
                    }
                }
            });
            Task::none()
        }
        LayoutMessage::AddActivatorBinding => {
            let Some(selected) = state.layout_selected.clone() else {
                return Task::none();
            };
            let layer_name = layout_layer_name(state);
            // The primary binding must exist (it masks the button
            // and sets the default action); otherwise the activator is invalid.
            let (has_action, used_kinds) = state
                .draft
                .as_ref()
                .map(|d| {
                    let layer = d.current().layers.iter().find(|l| l.name == layer_name);
                    match layer {
                        Some(l) => {
                            let mut used: Vec<ActivatorKind> = l
                                .activators
                                .get(&selected)
                                .filter(|c| c.kind != ActivatorKind::Start)
                                .map(|c| c.kind)
                                .into_iter()
                                .collect();
                            used.extend(
                                l.activator_bindings
                                    .iter()
                                    .filter(|b| b.button == selected)
                                    .map(|b| b.kind),
                            );
                            (l.map.contains_key(&selected), used)
                        }
                        None => (false, Vec::new()),
                    }
                })
                .unwrap_or((false, Vec::new()));
            if !has_action {
                push_toast(
                    state,
                    crate::i18n::tr(
                        "сначала задайте основное действие кнопки",
                        "set the button's main action first",
                    )
                    .into(),
                );
                return Task::none();
            }
            let free_kind = [
                ActivatorKind::Single,
                ActivatorKind::Double,
                ActivatorKind::Triple,
                ActivatorKind::Long,
                ActivatorKind::Release,
            ]
            .iter()
            .find(|k| !used_kinds.contains(k))
            .copied();
            let Some(kind) = free_kind else {
                push_toast(
                    state,
                    crate::i18n::tr(
                        "все активаторы этой кнопки уже назначены",
                        "all activators for this button are already assigned",
                    )
                    .into(),
                );
                return Task::none();
            };
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    layer
                        .activator_bindings
                        .push(input_engine::profile::ActivatorBinding {
                            button: selected.clone(),
                            kind,
                            window_ms: 300,
                            long_ms: 500,
                            action: Action::Key {
                                code: "KEY_A".into(),
                            },
                        });
                }
            });
            Task::none()
        }
        LayoutMessage::DeleteActivatorBinding(bi) => {
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    if bi < layer.activator_bindings.len() {
                        layer.activator_bindings.remove(bi);
                    }
                }
            });
            Task::none()
        }
        LayoutMessage::BindingActivatorKind(bi, kind) => {
            // The kind must not duplicate the legacy activator or another
            // binding of the same button (profile validation rejects duplicates).
            let conflict = state
                .draft
                .as_ref()
                .and_then(|d| {
                    let layer_name = layout_layer_name(state);
                    let layer = d.current().layers.iter().find(|l| l.name == layer_name)?;
                    let binding = layer.activator_bindings.get(bi)?;
                    let button = &binding.button;
                    let legacy = layer
                        .activators
                        .get(button)
                        .filter(|c| c.kind != ActivatorKind::Start)
                        .map(|c| c.kind);
                    let dup = legacy == Some(kind)
                        || layer
                            .activator_bindings
                            .iter()
                            .enumerate()
                            .any(|(j, b)| j != bi && b.button == *button && b.kind == kind);
                    Some(dup)
                })
                .unwrap_or(false);
            if conflict {
                push_toast(
                    state,
                    crate::tr_format!(
                        "активатор {} уже назначен на эту кнопку",
                        "activator {} is already assigned to this button",
                        layout::activator_label(kind)
                    ),
                );
                return Task::none();
            }
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    if let Some(b) = layer.activator_bindings.get_mut(bi) {
                        b.kind = kind;
                    }
                }
            });
            Task::none()
        }
        LayoutMessage::BindingWindow(bi, value) => {
            let window_ms = (value as u64).clamp(1, 5000);
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    if let Some(b) = layer.activator_bindings.get_mut(bi) {
                        b.window_ms = window_ms;
                    }
                }
            });
            Task::none()
        }
        LayoutMessage::BindingLong(bi, value) => {
            let long_ms = (value as u64).clamp(1, 10000);
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    if let Some(b) = layer.activator_bindings.get_mut(bi) {
                        b.long_ms = long_ms;
                    }
                }
            });
            Task::none()
        }
        LayoutMessage::BindingActionKind(bi, kind) => {
            if kind == ActionKindChoice::Shift {
                push_toast(
                    state,
                    crate::i18n::tr(
                        "Shift в дополнительном активаторе не поддерживается",
                        "Shift is not supported in an extra activator",
                    )
                    .into(),
                );
                return Task::none();
            }
            if kind == ActionKindChoice::Combo
                && state
                    .draft
                    .as_ref()
                    .map(|d| d.current().combos.is_empty())
                    .unwrap_or(true)
            {
                push_toast(
                    state,
                    crate::i18n::tr(
                        "в профиле нет комбо — сначала создайте комбо",
                        "the profile has no combos — create a combo first",
                    )
                    .into(),
                );
                return Task::none();
            }
            if kind == ActionKindChoice::Radial
                && state
                    .draft
                    .as_ref()
                    .map(|d| d.current().radial_menus.is_empty())
                    .unwrap_or(true)
            {
                push_toast(
                    state,
                    crate::i18n::tr(
                        "в профиле нет radial-меню — сначала создайте radial-меню",
                        "the profile has no radial menu — create a radial menu first",
                    )
                    .into(),
                );
                return Task::none();
            }
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                let combo_name = profile
                    .combos
                    .first()
                    .map(|c| c.name.clone())
                    .unwrap_or_default();
                let radial_name = profile
                    .radial_menus
                    .first()
                    .map(|m| m.name.clone())
                    .unwrap_or_default();
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    if let Some(b) = layer.activator_bindings.get_mut(bi) {
                        let existing = b.action.clone();
                        b.action = match kind {
                            ActionKindChoice::None | ActionKindChoice::Shift => return, // guarded above
                            ActionKindChoice::Button => Action::Button {
                                code: match &existing {
                                    Action::Button { code } => code.clone(),
                                    _ => "A".to_string(),
                                },
                            },
                            ActionKindChoice::Key => Action::Key {
                                code: match &existing {
                                    Action::Key { code } => code.clone(),
                                    _ => "KEY_A".to_string(),
                                },
                            },
                            ActionKindChoice::MouseButton => Action::MouseButton {
                                button: match &existing {
                                    Action::MouseButton { button } => button.clone(),
                                    _ => "BTN_LEFT".to_string(),
                                },
                            },
                            ActionKindChoice::Turbo => Action::Turbo {
                                code: match &existing {
                                    Action::Turbo { code, .. } | Action::Button { code } => {
                                        code.clone()
                                    }
                                    _ => "A".to_string(),
                                },
                                rate_hz: match &existing {
                                    Action::Turbo { rate_hz, .. } => *rate_hz,
                                    _ => 10,
                                },
                            },
                            ActionKindChoice::Toggle => Action::Toggle {
                                code: match &existing {
                                    Action::Toggle { code } => code.clone(),
                                    _ => "A".to_string(),
                                },
                            },
                            ActionKindChoice::Combo => Action::Combo { name: combo_name },
                            ActionKindChoice::Chord => Action::Chord {
                                targets: match &existing {
                                    Action::Chord { targets } => targets.clone(),
                                    _ => {
                                        vec!["key:KEY_LEFTCTRL".into(), "key:KEY_C".into()]
                                    }
                                },
                            },
                            ActionKindChoice::Radial => Action::Radial {
                                menu: match &existing {
                                    Action::Radial { menu } => menu.clone(),
                                    _ => radial_name,
                                },
                            },
                            ActionKindChoice::GyroToggle => Action::GyroToggle,
                            ActionKindChoice::GyroOn => Action::GyroOn,
                            ActionKindChoice::GyroOff => Action::GyroOff,
                        };
                    }
                }
            });
            Task::none()
        }
        LayoutMessage::BindingTargetChanged(bi, target) => {
            let target = target.trim().to_string();
            if target.is_empty() {
                return Task::none();
            }
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    if let Some(b) = layer.activator_bindings.get_mut(bi) {
                        match &mut b.action {
                            Action::Button { code }
                            | Action::Key { code }
                            | Action::Turbo { code, .. }
                            | Action::Toggle { code } => *code = target.clone(),
                            Action::MouseButton { button } => *button = target.clone(),
                            Action::Combo { name } => *name = target.clone(),
                            Action::Radial { menu } => *menu = target.clone(),
                            Action::Chord { .. }
                            | Action::Shift { .. }
                            | Action::GyroToggle
                            | Action::GyroOn
                            | Action::GyroOff => {}
                        }
                    }
                }
            });
            Task::none()
        }
        LayoutMessage::BindingTurboRateChanged(bi, rate) => {
            let rate_hz = (rate as u32).clamp(1, 50);
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    if let Some(b) = layer.activator_bindings.get_mut(bi) {
                        if let Action::Turbo { rate_hz: r, .. } = &mut b.action {
                            *r = rate_hz;
                        }
                    }
                }
            });
            Task::none()
        }
        LayoutMessage::BindingChordTargetKindChanged(bi, i, kind) => {
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    if let Some(b) = layer.activator_bindings.get_mut(bi) {
                        if let Action::Chord { targets } = &mut b.action {
                            if let Some(t) = targets.get_mut(i) {
                                let old = layout::ChordTargetKind::from_mapping(t);
                                let code = input_engine::profile::parse_target(t)
                                    .map(|(_, c)| c.to_string())
                                    .unwrap_or_default();
                                let new_code = if old == kind {
                                    code
                                } else {
                                    kind.default_code().to_string()
                                };
                                *t = format!("{}{new_code}", kind.prefix());
                            }
                        }
                    }
                }
            });
            Task::none()
        }
        LayoutMessage::BindingChordTargetChanged(bi, i, code) => {
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    if let Some(b) = layer.activator_bindings.get_mut(bi) {
                        if let Action::Chord { targets } = &mut b.action {
                            if let Some(t) = targets.get_mut(i) {
                                let kind = layout::ChordTargetKind::from_mapping(t);
                                *t = format!("{}{code}", kind.prefix());
                            }
                        }
                    }
                }
            });
            Task::none()
        }
        LayoutMessage::BindingAddChordTarget(bi) => {
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    if let Some(b) = layer.activator_bindings.get_mut(bi) {
                        if let Action::Chord { targets } = &mut b.action {
                            if targets.len() < input_engine::profile::MAX_CHORD_TARGETS {
                                targets.push("key:KEY_A".into());
                            }
                        }
                    }
                }
            });
            Task::none()
        }
        LayoutMessage::BindingDeleteChordTarget(bi, i) => {
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    if let Some(b) = layer.activator_bindings.get_mut(bi) {
                        if let Action::Chord { targets } = &mut b.action {
                            if i < targets.len() {
                                targets.remove(i);
                            }
                        }
                    }
                }
            });
            Task::none()
        }
    }
}
