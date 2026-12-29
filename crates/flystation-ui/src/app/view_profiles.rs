use super::*;
use iced::widget::column;

/// "Profiles": preview pad (with profile/layer info above
/// the gamepad) and the profile library. The "Device" screen
/// intentionally does not contain this information.
pub(crate) fn profiles_view(state: &FlyStation) -> Element<'_, Message> {
    let pressed = state
        .live_state
        .as_ref()
        .map(|s| s.buttons.clone())
        .unwrap_or_default();
    let layer_name = layout_layer_name(state);
    // Viewing someone else's profile: badges are taken from it, and the pad layout —
    // from its gamepad type, not from the connected one.
    let preview = state.preview_profile.as_ref();
    // The preview layer is selected from the profile's own layers, not the
    // draft's: otherwise a layer missing from the draft could not be shown.
    let preview_layer_name: Option<String> = preview.and_then(|profile| {
        state
            .layout_layer
            .as_deref()
            .filter(|name| profile.layers.iter().any(|l| l.name == *name))
            .map(|name| name.to_string())
            .or_else(|| profile.layers.first().map(|l| l.name.clone()))
    });
    let mapped: Vec<(String, String)> = preview
        .map(|profile| {
            profile
                .layers
                .iter()
                .find(|l| Some(l.name.as_str()) == preview_layer_name.as_deref())
                .or(profile.layers.first())
                .map(|l| {
                    l.map
                        .iter()
                        .map(|(name, action)| (name.clone(), layout::action_badge(action)))
                        .collect()
                })
                .unwrap_or_default()
        })
        .unwrap_or_else(|| {
            state
                .draft
                .as_ref()
                .and_then(|d| {
                    let profile = d.current();
                    profile
                        .layers
                        .iter()
                        .find(|l| l.name == layer_name)
                        .or(profile.layers.first())
                        .map(|l| {
                            l.map
                                .iter()
                                .map(|(name, action)| (name.clone(), layout::action_badge(action)))
                                .collect()
                        })
                })
                .unwrap_or_default()
        });
    let xinput = match preview {
        Some(p) => input_engine::profile::connected_kind_of(&p.device) == Some("xinput"),
        None => is_xinput(state),
    };
    let switch_pro = match preview {
        Some(p) => input_engine::profile::connected_kind_of(&p.device) == Some("switch-pro"),
        None => is_switch_pro(state),
    };
    let sony = match preview {
        Some(p) => matches!(
            input_engine::profile::connected_kind_of(&p.device),
            Some("dualshock4" | "dualsense" | "dualsense-edge")
        ),
        None => is_sony(state),
    };
    let sony_edge = match preview {
        Some(p) => p.device == input_engine::profile::DEVICE_DUALSENSE_EDGE,
        None => is_sony_edge(state),
    };
    let pad_view = if xinput || switch_pro || (sony && !sony_edge) {
        PadView::Top
    } else {
        state.layout_view
    };
    let diagram = PadDiagram {
        pressed,
        selected: None,
        view: pad_view,
        mapped,
        live: state.live_state.as_ref().map(PadLive::from_live),
        xinput,
        switch_pro,
        sony,
        sony_edge,
        has_cz: preview
            .map(|p| p.device != input_engine::profile::DEVICE_APEX4)
            .unwrap_or_else(|| {
                connected_v1_model(state)
                    .map(|m| m.has_cz())
                    .unwrap_or(true)
            }),
        badge_color: theme::layer_color(match preview {
            Some(p) => p
                .layers
                .iter()
                .position(|l| Some(l.name.as_str()) == preview_layer_name.as_deref())
                .unwrap_or(0),
            None => state
                .draft
                .as_ref()
                .and_then(|d| d.current().layers.iter().position(|l| l.name == layer_name))
                .unwrap_or(0),
        }),
        interactive: false,
    };
    let pad_canvas: Element<'_, String> = canvas::Canvas::new(diagram)
        .width(Length::Fill)
        .height(Length::Fill)
        .into();
    let pad_canvas = pad_canvas.map(|name| Message::Layout(LayoutMessage::SelectButton(name)));
    let back_available = !xinput && !switch_pro && !(sony && !sony_edge);
    let pad_tab = |label: &'static str, kind: Icon, view: PadView| {
        button(
            container(
                row![
                    icon::icon(
                        kind,
                        18.0,
                        if pad_view == view {
                            Tone::Accent
                        } else {
                            Tone::Muted
                        },
                    ),
                    text(label).size(13),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .height(Length::Fixed(40.0))
        .style(theme::chip_style(pad_view == view))
        .padding([0, 12])
        .on_press(Message::Layout(LayoutMessage::SetView(view)))
    };
    let mut view_row = if back_available {
        row![
            pad_tab(
                crate::i18n::tr("Сверху", "Top"),
                Icon::PadFront,
                PadView::Top
            ),
            pad_tab(
                crate::i18n::tr("Сзади (M1–M4)", "Back (M1–M4)"),
                Icon::PadBack,
                PadView::Back
            ),
        ]
        .spacing(8)
    } else {
        row![pad_tab(
            crate::i18n::tr("Сверху", "Top"),
            Icon::PadFront,
            PadView::Top
        )]
    };
    if preview.is_some() {
        view_row = view_row.push(app_chip(
            crate::i18n::tr("Назад", "Back").to_string(),
            false,
            Message::Profiles(ProfilesMessage::ClosePreview),
        ));
    }
    let view_row = view_row.wrap();
    let pad_col = column![view_row, pad_canvas]
        .spacing(10)
        .align_x(Alignment::Center)
        .height(Length::Fill);
    let pad = pad_col;
    // Profile/layer info — only here, in the right column
    // of the "Profiles" tab; it is not above the gamepad drawing.
    let mut profiles_head = column![].spacing(8);
    if let Some(profile) = preview {
        let kind = connected_kind(state);
        let matches = input_engine::profile::profile_matches_connected(&profile.device, kind);
        let note = if !matches {
            crate::i18n::tr(
                "только просмотр, применить нельзя",
                "preview only, cannot apply",
            )
        } else {
            crate::i18n::tr(
                "применённый профиль не изменён",
                "applied profile unchanged",
            )
        };
        profiles_head = profiles_head.push(
            text(crate::tr_format!(
                "Просмотр профиля «{}» ({}) — {}",
                "Profile preview “{}” ({}) — {}",
                profile.name,
                input_engine::profile::device_label(&profile.device),
                note
            ))
            .size(12)
            .style(theme::muted_style),
        );
        // Re-bind a foreign profile to the connected device (user request
        // 2026-12-20): loads it into the draft with the new device so it
        // can be edited, saved and applied — e.g. a profile created while
        // the pad was in XInput mode, after switching it to DInput.
        if !matches && !kind.is_empty() {
            profiles_head = profiles_head.push(
                button(
                    text(crate::tr_format!(
                        "Привязать к подключённому ({})",
                        "Bind to connected ({})",
                        connected_model_label(state)
                    ))
                    .size(12),
                )
                .style(theme::secondary_style)
                .padding([5, 12])
                .on_press(Message::Profiles(ProfilesMessage::RetargetPreview)),
            );
        }
        let mut layer_row = row![text(crate::i18n::tr("Слой", "Layer"))
            .size(13)
            .style(theme::muted_style)]
        .spacing(6)
        .align_y(Alignment::Center);
        for l in &profile.layers {
            layer_row = layer_row.push(app_chip(
                l.name.clone(),
                Some(l.name.as_str()) == preview_layer_name.as_deref(),
                Message::Layout(LayoutMessage::SelectLayer(l.name.clone())),
            ));
        }
        profiles_head = profiles_head.push(layer_row.wrap());
    } else if let Some(draft) = &state.draft {
        profiles_head = profiles_head.push(profile_info_row(state)).push(
            layout::layer_strip(draft.current(), &layer_name, &state.layout_new_layer)
                .map(Message::Layout),
        );
    }
    let mut profiles_col = column![
        profiles_head,
        profiles::view(profiles::ProfilesView {
            profiles: &state.profiles,
            active: state.profile_name.as_deref(),
            active_stem: state.active_stem.as_deref(),
            connected_kind: connected_kind(state),
            preview_stem: state.preview_stem.as_deref(),
            new_name: &state.new_profile_name,
            confirm_delete: state.confirm_delete.as_deref(),
            export_path: &state.export_path,
            import_path: &state.import_path,
        })
        .map(Message::Profiles)
    ]
    .spacing(8);
    if let Some(err) = &state.profiles_error {
        profiles_col = profiles_col.push(
            text(crate::tr_format!(
                "ошибка списка профилей: {err}",
                "profile list error: {err}"
            ))
            .size(13)
            .style(theme::danger_style),
        );
    }
    overview::view(pad.into(), profiles_col.into())
}
