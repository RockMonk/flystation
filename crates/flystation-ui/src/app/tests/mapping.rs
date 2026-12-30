use super::*;

#[test]
fn chord_editor_adds_changes_and_deletes_targets() {
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(Profile::default())),
        layout_selected: Some("M1".into()),
        ..Default::default()
    };
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::SetActionKind(ActionKindChoice::Chord)),
    );
    // Two targets by default (Ctrl+C).
    fn targets(state: &FlyStation) -> Vec<String> {
        match &state.draft.as_ref().unwrap().current().layers[0].map["M1"] {
            Action::Chord { targets } => targets.clone(),
            other => panic!("ожидался Chord, получен {other:?}"),
        }
    }
    assert_eq!(targets(&state).len(), 2);
    let _ = update(&mut state, Message::Layout(LayoutMessage::AddChordTarget));
    assert_eq!(targets(&state).len(), 3);
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::ChordTargetChanged(2, "KEY_V".into())),
    );
    assert_eq!(targets(&state)[2], "key:KEY_V");
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::ChordTargetKindChanged(
            2,
            layout::ChordTargetKind::Mouse,
        )),
    );
    assert_eq!(targets(&state)[2], "mouse:BTN_LEFT");
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::DeleteChordTarget(0)),
    );
    assert_eq!(targets(&state).len(), 2);
    assert!(state.draft.as_ref().unwrap().current().validate().is_ok());
}

#[test]
fn create_layer_copies_current_and_respects_limit() {
    use input_engine::layers::MAX_LAYERS;
    let mut p = Profile::default();
    p.layers[0].map.insert(
        "M1".into(),
        Action::Key {
            code: "KEY_A".into(),
        },
    );
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(p)),
        ..Default::default()
    };
    // Creation copies the current layer's bindings and switches to the new one.
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::NewLayerNameChanged("aim".into())),
    );
    let _ = update(&mut state, Message::Layout(LayoutMessage::CreateLayer));
    {
        let d = state.draft.as_ref().unwrap();
        assert_eq!(d.current().layers.len(), 2);
        assert_eq!(d.current().layers[1].name, "aim");
        assert_eq!(
            d.current().layers[1].map["M1"],
            Action::Key {
                code: "KEY_A".into()
            }
        );
        assert!(d.current().validate().is_ok());
    }
    assert_eq!(state.layout_layer.as_deref(), Some("aim"));
    assert!(state.layout_new_layer.is_empty());
    // A duplicate name is refused.
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::NewLayerNameChanged("aim".into())),
    );
    let _ = update(&mut state, Message::Layout(LayoutMessage::CreateLayer));
    assert_eq!(state.draft.as_ref().unwrap().current().layers.len(), 2);
    assert!(state
        .toasts
        .iter()
        .any(|t| t.text.contains("уже существует")));
    // t6: at MAX_LAYERS the creation is refused (the draft stays appliable).
    state.draft.as_mut().unwrap().edit(|p| {
        while p.layers.len() < MAX_LAYERS {
            let mut l = p.layers[0].clone();
            l.name = format!("L{}", p.layers.len());
            p.layers.push(l);
        }
    });
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::NewLayerNameChanged("extra".into())),
    );
    let _ = update(&mut state, Message::Layout(LayoutMessage::CreateLayer));
    let d = state.draft.as_ref().unwrap();
    assert_eq!(d.current().layers.len(), MAX_LAYERS);
    assert!(d.current().validate().is_ok());
    assert!(state
        .toasts
        .iter()
        .any(|t| t.text.contains(&format!("слоёв не больше {MAX_LAYERS}"))));
}

#[test]
fn delete_layer_refuses_while_shift_refs_exist() {
    use input_engine::analog::{AnalogZone, ZoneDirection};
    let mut p = Profile::default();
    // base: M1 holds the "aim" layer.
    p.layers[0].map.insert(
        "M1".into(),
        Action::Shift {
            layer: "aim".into(),
        },
    );
    let mut aim = p.layers[0].clone();
    aim.name = "aim".into();
    aim.map.clear();
    p.layers.push(aim);
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(p)),
        layout_layer: Some("aim".into()),
        ..Default::default()
    };
    // t6: a button Shift reference refuses the deletion and is named in the toast.
    let _ = update(&mut state, Message::Layout(LayoutMessage::DeleteLayer));
    assert_eq!(state.draft.as_ref().unwrap().current().layers.len(), 2);
    assert!(state
        .toasts
        .iter()
        .any(|t| t.text.contains("используется") && t.text.contains("M1")));
    // Drop the button reference, add a zone one — still refused.
    state.draft.as_mut().unwrap().edit(|p| {
        p.layers[0].map.remove("M1");
        p.analog.left_stick.zones.push(AnalogZone {
            name: "z".into(),
            min: 0.9,
            max: 1.0,
            mappings: vec!["shift:aim".into()],
            direction: ZoneDirection::Any,
        });
    });
    let _ = update(&mut state, Message::Layout(LayoutMessage::DeleteLayer));
    assert_eq!(state.draft.as_ref().unwrap().current().layers.len(), 2);
    assert!(state.toasts.iter().any(|t| t.text.contains("зона z")));
    // No references left — the deletion succeeds and the draft stays valid.
    state.draft.as_mut().unwrap().edit(|p| {
        p.analog.left_stick.zones.clear();
    });
    let _ = update(&mut state, Message::Layout(LayoutMessage::DeleteLayer));
    let d = state.draft.as_ref().unwrap();
    assert_eq!(d.current().layers.len(), 1);
    assert!(d.current().validate().is_ok());
    assert_eq!(state.layout_layer, None);
    // The base layer itself cannot be deleted.
    let _ = update(&mut state, Message::Layout(LayoutMessage::DeleteLayer));
    assert_eq!(state.draft.as_ref().unwrap().current().layers.len(), 1);
    assert!(state
        .toasts
        .iter()
        .any(|t| t.text.contains("базовый слой удалить нельзя")));
}

#[test]
fn activator_bindings_add_edit_guard_and_delete() {
    use input_engine::activators::ActivatorKind;
    let mut p = Profile::default();
    p.layers[0].map.insert(
        "M1".into(),
        Action::Key {
            code: "KEY_A".into(),
        },
    );
    let mut state = FlyStation {
        draft: Some(ProfileDraft::new(p)),
        layout_selected: Some("M1".into()),
        ..Default::default()
    };
    let bindings = |state: &FlyStation| {
        state.draft.as_ref().unwrap().current().layers[0]
            .activator_bindings
            .clone()
    };
    // Adding: the first free kind is Single, default action KEY_A.
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::AddActivatorBinding),
    );
    assert_eq!(bindings(&state).len(), 1);
    assert_eq!(bindings(&state)[0].kind, ActivatorKind::Single);
    assert_eq!(
        bindings(&state)[0].action,
        Action::Key {
            code: "KEY_A".into()
        }
    );
    // Binding action: Button B + Turbo rate via kind change.
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::BindingActionKind(
            0,
            ActionKindChoice::Button,
        )),
    );
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::BindingTargetChanged(0, "B".into())),
    );
    assert_eq!(
        bindings(&state)[0].action,
        Action::Button { code: "B".into() }
    );
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::BindingActivatorKind(
            0,
            ActivatorKind::Double,
        )),
    );
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::BindingWindow(0, 400.0)),
    );
    assert_eq!(bindings(&state)[0].kind, ActivatorKind::Double);
    assert_eq!(bindings(&state)[0].window_ms, 400);
    // The second binding gets the next free kind (Single).
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::AddActivatorBinding),
    );
    assert_eq!(bindings(&state).len(), 2);
    assert_eq!(bindings(&state)[1].kind, ActivatorKind::Single);
    // Duplicate kinds are forbidden: trying to switch the second back to Double — a toast, no changes.
    let toasts_before = state.toasts.len();
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::BindingActivatorKind(
            1,
            ActivatorKind::Double,
        )),
    );
    assert_eq!(bindings(&state)[1].kind, ActivatorKind::Single);
    assert!(state.toasts.len() > toasts_before);
    // The legacy activator of the main action also will not let Double be taken.
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::ActivatorKind(ActivatorKind::Double)),
    );
    assert!(state.toasts.iter().any(|t| t.text.contains("уже назначен")));
    assert!(state.draft.as_ref().unwrap().current().validate().is_ok());
    // Deleting the binding.
    let _ = update(
        &mut state,
        Message::Layout(LayoutMessage::DeleteActivatorBinding(0)),
    );
    assert_eq!(bindings(&state).len(), 1);
    assert_eq!(bindings(&state)[0].kind, ActivatorKind::Single);
    assert!(state.draft.as_ref().unwrap().current().validate().is_ok());
}
