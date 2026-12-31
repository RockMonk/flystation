use super::*;
use crate::widgets::help_tip::help_tip;
use crate::widgets::sidebar_handle::sidebar_handle;
use iced::widget::column;

/// Human label for the daemon-applied output standard (IPC status):
/// what games actually see right now.
fn applied_output_label(status: &flystation_ipc::DaemonStatus) -> String {
    match status.output_device.as_str() {
        "switch-pro" => crate::i18n::tr("виртуальный Switch Pro", "virtual Switch Pro").into(),
        "native" => crate::i18n::tr("прямой (родной пад)", "direct (native pad)").into(),
        other => {
            if other == "xinput" || other.is_empty() {
                if status.virtual_pad_present {
                    crate::i18n::tr("виртуальный XInput", "virtual XInput").into()
                } else if other == "xinput" {
                    crate::i18n::tr(
                        "виртуальный XInput (пад не создан)",
                        "virtual XInput (pad not created)",
                    )
                    .into()
                } else {
                    crate::i18n::tr("виртуальный XInput", "virtual XInput").into()
                }
            } else {
                other.to_string()
            }
        }
    }
}

/// Profile row ("Profiles" tab, right column): name
/// of the applied profile, draft indicator and output standard.
/// Long error text is not placed here (it used to be squeezed into
/// a vertical strip and break the "Output" chips): instead — a short
/// "not applied" in the row and a muted error line below it.
pub(crate) fn profile_info_row(state: &FlyStation) -> Element<'_, Message> {
    let dark = state.app_settings.dark_theme;
    let dirty = state.draft.as_ref().map(|d| d.is_dirty()).unwrap_or(false);
    let applied = state.profile_name.clone();
    let name_text = applied
        .clone()
        .unwrap_or_else(|| crate::i18n::tr("не применён", "not applied").to_string());
    let mut info = row![
        text(crate::i18n::tr("Профиль", "Profile"))
            .size(12)
            .style(theme::muted_style),
        text(name_text).size(14).width(Length::FillPortion(2)),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    if dirty {
        info = info.push(
            row![
                icon::dot(theme::warning_for(dark), 8.0),
                text(crate::i18n::tr("изменён", "modified"))
                    .size(12)
                    .style(theme::warning_style),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        );
    }
    if let Some(draft) = &state.draft {
        let output = draft.current().output_device.as_str();
        info = info.push(
            text(crate::i18n::tr("Вывод", "Output"))
                .size(12)
                .style(theme::muted_style),
        );
        info = info.push(app_chip(
            crate::i18n::tr("Вирт. XInput", "Virtual XInput").to_string(),
            output == "xinput",
            Message::SetOutputDevice("xinput".to_string()),
        ));
        info = info.push(app_chip(
            crate::i18n::tr("Вирт. Switch Pro", "Virtual Switch Pro").to_string(),
            output == "switch-pro",
            Message::SetOutputDevice("switch-pro".to_string()),
        ));
        info = info.push(app_chip(
            crate::i18n::tr("Прямой", "Direct").to_string(),
            output == "native",
            Message::SetOutputDevice("native".to_string()),
        ));
        // Applied truth from the daemon (user request 2026-12-20): the
        // chips above edit only the draft; the daemon switches on Apply.
        // Show what games actually see right now, and flag a mismatch so
        // "I switched to Прямой but output stayed XInput" is diagnosable.
        if let Some(status) = &state.status {
            if !status.output_device.is_empty() {
                let applied = applied_output_label(status);
                info = info.push(
                    text(crate::tr_format!(
                        "· в игре: {applied}",
                        "· in game: {applied}"
                    ))
                    .size(11)
                    .style(theme::muted_style),
                );
                if status.output_device != output {
                    info = info.push(
                        text(crate::i18n::tr(
                            "≠ черновик — нужен «Применить»",
                            "≠ draft — click “Apply”",
                        ))
                        .size(11)
                        .style(theme::warning_style),
                    );
                }
            }
            if let Some(err) = &status.output_error {
                info = info.push(
                    text(crate::tr_format!(
                        "виртуальный пад: {err}",
                        "virtual pad: {err}"
                    ))
                    .size(11)
                    .style(theme::warning_style),
                );
            }
            // Windows cannot HidHide an XInput pad (it is not HID): with a
            // virtual output the game sees the physical pad too (README
            // caveat) — say it where the user picks the output.
            #[cfg(target_os = "windows")]
            if is_xinput(state)
                && !status.output_device.is_empty()
                && status.output_device != "native"
            {
                info = info.push(
                    text(
                        crate::i18n::tr("Windows: физический XInput-пад не скрывается — игра может видеть два пада", "Windows: the physical XInput pad is not hidden — the game may see two pads"),
                    )
                    .size(11)
                    .style(theme::muted_style),
                );
            }
        }
    }
    let mut col = column![info.wrap()].spacing(4);
    if applied.is_none() {
        if let Some(err) = &state.snapshot_profile_error {
            col = col.push(
                text(err.clone())
                    .size(11)
                    .style(theme::faint_style)
                    .width(Length::Fill),
            );
        }
    }
    col.into()
}

/// Multi-gamepad switcher option (Phase 2, user request 2026-12-20): automatic
/// priority selection, or a specific connected pad.
#[derive(Debug, Clone, PartialEq, Eq)]
enum DeviceChoice {
    Auto,
    Pad { id: String, label: String },
}

impl std::fmt::Display for DeviceChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DeviceChoice::Auto => f.write_str(crate::i18n::tr("Авто", "Auto")),
            DeviceChoice::Pad { label, .. } => f.write_str(label),
        }
    }
}

/// Short disambiguating handle for a pad id (two identical models share a label):
/// the last path component, or the XInput slot.
fn short_handle(id: &str) -> String {
    if let Some(slot) = id.strip_prefix("xinput:") {
        return format!("slot {slot}");
    }
    id.rsplit('/').next().unwrap_or(id).to_string()
}

/// The device switcher dropdown, shown only when more than one pad is connected
/// (single-pad UI stays unchanged). Auto = the historical priority selection.
fn device_switcher(state: &FlyStation) -> Option<Element<'_, Message>> {
    if state.devices.len() < 2 {
        return None;
    }
    let mut choices = vec![DeviceChoice::Auto];
    for d in &state.devices {
        let mut label = d.label.clone();
        if d.active {
            label.push_str(crate::i18n::tr(" · активен", " · active"));
        }
        label.push_str(&format!(" [{}]", short_handle(&d.id)));
        choices.push(DeviceChoice::Pad {
            id: d.id.clone(),
            label,
        });
    }
    let selected = state
        .selected_device
        .as_ref()
        .and_then(|id| {
            choices
                .iter()
                .find(|c| matches!(c, DeviceChoice::Pad { id: cid, .. } if cid == id))
                .cloned()
        })
        .unwrap_or(DeviceChoice::Auto);
    Some(
        pick_list(choices, Some(selected), |choice| match choice {
            DeviceChoice::Auto => Message::SelectDevice(None),
            DeviceChoice::Pad { id, .. } => Message::SelectDevice(Some(id)),
        })
        .placeholder(crate::i18n::tr("Геймпад…", "Gamepad…"))
        .padding([6, 10])
        .width(Length::Fixed(230.0))
        .into(),
    )
}

/// Top bar (56px, redesign): logo → device → profile (combo
/// with the daemon's list) → applied indicator → Undo/Redo →
/// output pause → command palette (Ctrl+K).
pub(crate) fn topbar(state: &FlyStation) -> Element<'_, Message> {
    let lang = state.app_settings.lang;
    let rail = state.window_width < 900.0;
    // Profile: the daemon's list of names; selecting applies the whole profile.
    let names: Vec<String> = state.profiles.iter().map(|p| p.name.clone()).collect();
    let current_name = state
        .profile_name
        .clone()
        .or_else(|| state.draft.as_ref().map(|d| d.current().name.clone()));
    let profile_pick = pick_list(names.clone(), current_name.clone(), |name: String| {
        let stem = state
            .profiles
            .iter()
            .find(|p| p.name == name)
            .map(|p| p.stem.clone())
            .unwrap_or_else(|| name.clone());
        Message::Profiles(ProfilesMessage::Apply(stem))
    })
    .placeholder(crate::i18n::tr("Профиль…", "Profile…"))
    .padding([6, 10]);
    let dirty = state.draft.as_ref().map(|d| d.is_dirty()).unwrap_or(false);
    let applied_text = if dirty {
        format!(
            "● {} {}",
            state.draft.as_ref().map(|d| d.diff_count()).unwrap_or(0),
            if lang == Lang::En {
                "changes"
            } else {
                crate::i18n::tr("изменений", "changes")
            }
        )
    } else {
        i18n::t_key(lang, i18n::ShellKey::ChangesSaved).to_string()
    };
    let mut undo_btn = button(icon::icon(Icon::Undo, 14.0, Tone::Text))
        .style(theme::ghost_style)
        .padding([6, 8]);
    if state.draft.as_ref().map(|d| d.can_undo()).unwrap_or(false) {
        undo_btn = undo_btn.on_press(Message::DraftUndo);
    }
    let mut redo_btn = button(icon::icon(Icon::Redo, 14.0, Tone::Text))
        .style(theme::ghost_style)
        .padding([6, 8]);
    if state.draft.as_ref().map(|d| d.can_redo()).unwrap_or(false) {
        redo_btn = redo_btn.on_press(Message::DraftRedo);
    }
    let pause_active = state.output_muted;
    let mut row = row![]
        .spacing(10)
        .align_y(Alignment::Center)
        .push(
            row![
                icon::icon(Icon::Mapping, 20.0, Tone::Accent),
                text("FlyStation").size(16).style(theme::accent_style),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .push(
            button(text(device_chip_text(state)).size(theme::T_SMALL))
                .style(theme::chip_style(false))
                .padding([6, 10])
                .on_press(Message::ActivateSection(NavSection::Device)),
        );
    if !rail {
        if let Some(switcher) = device_switcher(state) {
            row = row.push(switcher);
        }
        row = row
            .push(profile_pick.width(Length::Fixed(200.0)))
            .push(
                text(applied_text)
                    .size(12)
                    .font(theme::MONO)
                    .style(if dirty {
                        theme::warning_style
                    } else {
                        theme::success_style
                    }),
            )
            .push(undo_btn)
            .push(redo_btn)
            .push(iced::widget::horizontal_space().width(Length::Fill))
            .push(
                button(
                    row![
                        icon::icon(
                            Icon::Pause,
                            13.0,
                            if pause_active {
                                Tone::Accent
                            } else {
                                Tone::Muted
                            }
                        ),
                        text(i18n::t_key(lang, i18n::ShellKey::PauseOutput)).size(12),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .style(theme::chip_style(pause_active))
                .padding([6, 12])
                .on_press(Message::ToggleOutputPause),
            )
            .push(
                button(
                    row![
                        icon::icon(Icon::Search, 13.0, Tone::Muted),
                        text("Ctrl+K").size(12).font(theme::MONO),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .style(theme::ghost_style)
                .padding([6, 10])
                .on_press(Message::TogglePalette),
            );
    } else {
        row = row
            .push(iced::widget::horizontal_space().width(Length::Fill))
            .push(undo_btn)
            .push(
                button(icon::icon(Icon::Pause, 14.0, Tone::Muted))
                    .style(theme::chip_style(pause_active))
                    .padding([6, 8])
                    .on_press(Message::ToggleOutputPause),
            )
            .push(
                button(icon::icon(Icon::Search, 14.0, Tone::Muted))
                    .style(theme::ghost_style)
                    .padding([6, 8])
                    .on_press(Message::TogglePalette),
            );
    }
    container(row)
        .style(theme::card_style)
        .height(Length::Fixed(theme::TOPBAR_H))
        .width(Length::Fill)
        .padding([0, 14])
        .align_y(iced::Alignment::Center)
        .into()
}

/// Command palette (Ctrl+K): search across shell actions,
/// run by clicking; Esc/Ctrl+K close it (see palette_key_event).
pub(crate) fn palette_panel(state: &FlyStation) -> Element<'_, Message> {
    let lang = state.app_settings.lang;
    let query = state.palette_query.to_lowercase();
    let all: [(PaletteAction, &str, &str); 20] = [
        (PaletteAction::GoDevice, "Устройство", "Device"),
        (PaletteAction::GoButtons, "Кнопки", "Buttons"),
        (PaletteAction::GoSticks, "Стики", "Sticks"),
        (PaletteAction::GoTriggers, "Триггеры", "Triggers"),
        (PaletteAction::GoGyro, "Гироскоп", "Gyro"),
        (PaletteAction::GoMacros, "Макросы", "Macros"),
        (PaletteAction::GoRadial, "Radial", "Radial"),
        (PaletteAction::GoRumble, "Вибрация", "Rumble"),
        (
            PaletteAction::GoRumblePatterns,
            "Паттерны вибрации",
            "Rumble patterns",
        ),
        (PaletteAction::GoLight, "Подсветка", "Lighting"),
        (PaletteAction::GoProfiles, "Профили", "Profiles"),
        (PaletteAction::GoSettings, "Настройки", "Settings"),
        (PaletteAction::GoTester, "Тестер ввода", "Input tester"),
        (PaletteAction::Apply, "Применить профиль", "Apply profile"),
        (
            PaletteAction::SaveProfile,
            "Сохранить профиль в файл",
            "Save profile to file",
        ),
        (
            PaletteAction::Discard,
            "Сбросить изменения",
            "Discard changes",
        ),
        (PaletteAction::Undo, "Отменить правку", "Undo edit"),
        (PaletteAction::Redo, "Вернуть правку", "Redo edit"),
        (PaletteAction::TogglePause, "Пауза вывода", "Pause output"),
        (
            PaletteAction::Refresh,
            "Обновить состояние",
            "Refresh state",
        ),
    ];
    let mut list = column![].spacing(2);
    let mut shown = 0usize;
    for (action, ru, en) in all {
        let label = if lang == Lang::En { en } else { ru };
        if !query.is_empty()
            && !label.to_lowercase().contains(&query)
            && !ru.to_lowercase().contains(&query)
            && !en.to_lowercase().contains(&query)
        {
            continue;
        }
        shown += 1;
        list = list.push(
            button(text(label.to_string()).size(theme::T_BODY))
                .width(Length::Fill)
                .style(theme::ghost_style)
                .padding([7, 12])
                .on_press(Message::PaletteRun(action)),
        );
    }
    if shown == 0 {
        list = list.push(
            text(crate::i18n::tr("Ничего не найдено", "Nothing found"))
                .size(12)
                .style(theme::muted_style),
        );
    }
    let card = container(
        column![
            text_input(i18n::t(lang, "palette_hint"), &state.palette_query)
                .on_input(Message::PaletteQuery)
                .style(theme::text_input_style)
                .padding([8, 12]),
            theme::thin_scrollable(list).height(Length::Fixed(280.0)),
        ]
        .spacing(8),
    )
    .style(theme::overlay_style)
    .padding(12)
    .width(Length::Fixed(560.0));
    container(card)
        .width(Length::Fill)
        .align_x(Alignment::Center)
        .into()
}

/// Offline state banner. Page titles live in the sidebar selection;
/// this banner only appears while editing without a connected pad.
pub(crate) fn offline_banner(state: &FlyStation) -> Option<Element<'_, Message>> {
    let offline = state.status.is_some()
        && !state
            .status
            .as_ref()
            .map(|s| s.device_connected)
            .unwrap_or(false);
    if !offline {
        return None;
    }
    Some(
        container(
            text(i18n::t(state.app_settings.lang, "offline_editing"))
                .size(12)
                .style(theme::warning_style),
        )
        .style(theme::surface2_style)
        .padding([8, 12])
        .width(Length::Fill)
        .into(),
    )
}

/// Draft actions: Reset / Save / Apply (user request 2026-12-20). Save and
/// Apply are independent — Apply pushes the draft to the gamepad without
/// saving and disables until the next edit; Save/Discard stay enabled while
/// there are unsaved changes. Shown when there is anything to save OR apply.
/// Full left-sidebar panel; the compact sidebar uses `apply_bar_compact`.
pub(crate) fn apply_bar(state: &FlyStation) -> Element<'_, Message> {
    let Some(draft) = &state.draft else {
        return column![].into();
    };
    let dirty = draft.is_dirty();
    let needs_apply = draft.needs_apply();
    if !dirty && !needs_apply {
        return column![].into();
    }
    let lang = state.app_settings.lang;
    let n = draft.diff_count();
    let kind = connected_kind(state);
    let can_apply = input_engine::profile::profile_matches_connected(&draft.current().device, kind);

    // Apply: enabled only while there are unapplied changes and the profile
    // matches the connected pad. After applying it disables (apply ≠ save).
    let apply_label = if needs_apply {
        i18n::apply_changes_label(lang, n)
    } else {
        i18n::t(lang, "applied").to_string()
    };
    let mut apply = button(text(apply_label).size(13))
        .style(theme::primary_style)
        .padding([7, 16]);
    if needs_apply && can_apply && !kind.is_empty() {
        apply = apply.on_press(Message::DraftApply);
    }
    // Save / Discard: enabled only while there are unsaved changes.
    let mut save = button(text(i18n::t(lang, "save")).size(13))
        .style(theme::secondary_style)
        .padding([7, 14]);
    if dirty {
        save = save.on_press(Message::DraftSave);
    }
    let mut reset = button(text(i18n::t(lang, "discard")).size(13))
        .style(theme::secondary_style)
        .padding([7, 14]);
    if dirty {
        reset = reset.on_press(Message::DraftRevert);
    }

    let changes_word = if lang == Lang::En {
        "changes"
    } else {
        crate::i18n::tr("изменений", "changes")
    };
    let status = if dirty && needs_apply {
        format!("{n} {changes_word} · {}", i18n::t(lang, "not_applied"))
    } else if dirty {
        format!("{n} {changes_word}")
    } else {
        i18n::t(lang, "not_applied").to_string()
    };
    let dark = state.app_settings.dark_theme;
    let dot_color = if dirty {
        theme::warning_for(dark)
    } else {
        theme::info_for(dark)
    };

    let mut col = column![].spacing(6).width(Length::Fill);
    col = col.push(
        row![
            icon::dot(dot_color, 8.0),
            text(status).size(11).font(theme::MONO)
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    );
    col = col.push(reset.width(Length::Fill));
    col = col.push(save.width(Length::Fill));
    col = col.push(apply.width(Length::Fill));
    if !can_apply {
        if kind.is_empty() {
            col = col.push(
                text(crate::i18n::tr(
                    "геймпад не подключён — только сохранить",
                    "gamepad not connected — save only",
                ))
                .size(11)
                .style(theme::muted_style),
            );
        } else {
            col = col.push(
                text(crate::tr_format!(
                    "профиль для {} — подключён {}",
                    "profile for {} — connected {}",
                    input_engine::profile::device_label(&draft.current().device),
                    connected_model_label(state),
                ))
                .size(11)
                .style(theme::muted_style),
            );
            col = col.push(
                button(
                    text(crate::tr_format!(
                        "Привязать к {}",
                        "Bind to {}",
                        connected_model_label(state)
                    ))
                    .size(12),
                )
                .style(theme::secondary_style)
                .padding([5, 12])
                .width(Length::Fill)
                .on_press(Message::DraftRetarget),
            );
        }
    }
    container(col)
        .style(theme::surface2_style)
        .padding(10)
        .width(Length::Fill)
        .into()
}

/// Compact draft actions for the narrow sidebar: icon buttons with
/// the same enablement rules as the full panel, explanations behind
/// help marks.
pub(crate) fn apply_bar_compact(state: &FlyStation) -> Element<'_, Message> {
    let Some(draft) = &state.draft else {
        return column![].into();
    };
    let dirty = draft.is_dirty();
    let needs_apply = draft.needs_apply();
    if !dirty && !needs_apply {
        return column![].into();
    }
    let lang = state.app_settings.lang;
    let n = draft.diff_count();
    let kind = connected_kind(state);
    let can_apply = input_engine::profile::profile_matches_connected(&draft.current().device, kind);
    let changes_word = if lang == Lang::En {
        "changes"
    } else {
        crate::i18n::tr("изменений", "changes")
    };
    let status = if dirty && needs_apply {
        format!("{n} {changes_word} · {}", i18n::t(lang, "not_applied"))
    } else if dirty {
        format!("{n} {changes_word}")
    } else {
        i18n::t(lang, "not_applied").to_string()
    };
    let dark = state.app_settings.dark_theme;
    let dot_color = if dirty {
        theme::warning_for(dark)
    } else {
        theme::info_for(dark)
    };
    let mut apply = button(
        container(icon::icon(Icon::Check, 16.0, Tone::Text))
            .width(Length::Fill)
            .align_x(Alignment::Center),
    )
    .width(Length::Fill)
    .style(theme::primary_style)
    .padding([7, 0]);
    if needs_apply && can_apply && !kind.is_empty() {
        apply = apply.on_press(Message::DraftApply);
    }
    let mut save = button(
        container(icon::icon(Icon::Save, 16.0, Tone::Text))
            .width(Length::Fill)
            .align_x(Alignment::Center),
    )
    .width(Length::Fill)
    .style(theme::secondary_style)
    .padding([7, 0]);
    if dirty {
        save = save.on_press(Message::DraftSave);
    }
    let mut reset = button(
        container(icon::icon(Icon::Close, 16.0, Tone::Text))
            .width(Length::Fill)
            .align_x(Alignment::Center),
    )
    .width(Length::Fill)
    .style(theme::secondary_style)
    .padding([7, 0]);
    if dirty {
        reset = reset.on_press(Message::DraftRevert);
    }
    let mut col = column![
        row![
            container(icon::dot(dot_color, 8.0))
                .width(Length::Fill)
                .align_x(Alignment::Center),
            help_tip(status),
        ]
        .spacing(4)
        .align_y(Alignment::Center),
        row![apply, help_tip(i18n::t(lang, "apply"))]
            .spacing(4)
            .align_y(Alignment::Center),
        row![save, help_tip(i18n::t(lang, "save"))]
            .spacing(4)
            .align_y(Alignment::Center),
        row![reset, help_tip(i18n::t(lang, "discard"))]
            .spacing(4)
            .align_y(Alignment::Center),
    ]
    .spacing(6)
    .width(Length::Fill);
    if !can_apply {
        let warning = if kind.is_empty() {
            crate::i18n::tr(
                "геймпад не подключён — только сохранить",
                "gamepad not connected — save only",
            )
            .to_string()
        } else {
            crate::tr_format!(
                "профиль для {} — подключён {}",
                "profile for {} — connected {}",
                input_engine::profile::device_label(&draft.current().device),
                connected_model_label(state),
            )
        };
        col = col.push(
            row![
                container(icon::dot(
                    theme::warning_for(state.app_settings.dark_theme),
                    8.0
                ))
                .width(Length::Fill)
                .align_x(Alignment::Center),
                help_tip(warning),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        );
        if !kind.is_empty() {
            col = col.push(
                row![
                    button(
                        container(icon::icon(Icon::Profiles, 16.0, Tone::Text))
                            .width(Length::Fill)
                            .align_x(Alignment::Center),
                    )
                    .width(Length::Fill)
                    .style(theme::secondary_style)
                    .padding([7, 0])
                    .on_press(Message::DraftRetarget),
                    help_tip(crate::tr_format!(
                        "Привязать к {}",
                        "Bind to {}",
                        connected_model_label(state)
                    )),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            );
        }
    }
    container(col)
        .style(theme::surface2_style)
        .padding(8)
        .width(Length::Fill)
        .into()
}

pub(crate) fn service_status_sidebar(state: &FlyStation) -> Element<'_, Message> {
    let running = state.status.is_some();
    let label = if state.service_busy || state.daemon_starting {
        crate::i18n::tr("Сервис: выполняется…", "Service: working…")
    } else if running && state.service_installed {
        crate::i18n::tr(
            "Сервис: работает · в автозапуске",
            "Service: running · autostart on",
        )
    } else if running {
        crate::i18n::tr("Сервис: работает", "Service: running")
    } else if state.service_installed {
        crate::i18n::tr(
            "Сервис: остановлен · в автозапуске",
            "Service: stopped · autostart on",
        )
    } else {
        crate::i18n::tr("Сервис: остановлен", "Service: stopped")
    };
    let mut col = column![text(label).size(11).style(theme::faint_style)].spacing(2);
    // Global mute indicator (audit stage 4): visible on any page
    // while macro recording/button capture is running or the daemon confirmed the mute.
    if state.output_muted || state.macro_recording.is_some() || state.combo_button_capture.is_some()
    {
        col = col.push(
            text(crate::i18n::tr(
                "● Вывод заглушён (запись)",
                "● Output muted (recording)",
            ))
            .size(11)
            .style(theme::warning_style),
        );
    }
    col.into()
}

pub(crate) fn sidebar_width(state: &FlyStation) -> f32 {
    if state.window_width < 900.0 {
        theme::SIDEBAR_MIN_W
    } else {
        (state.app_settings.sidebar_width_px as f32).clamp(theme::SIDEBAR_MIN_W, theme::SIDEBAR_W)
    }
}

pub(crate) fn sidebar_labels_visible(state: &FlyStation) -> bool {
    state.window_width >= 900.0 && sidebar_width(state) >= theme::SIDEBAR_LABEL_MIN_W
}

/// Resizable sidebar: drag the right edge between 76 and 232 px.
/// Labels are visible from 212 px; below that icons, badges and help
/// marks remain. A narrow window temporarily forces the compact width.
/// The section list takes the remaining height and scrolls with the
/// mouse wheel when it does not fit, so the draft actions below it
/// (Reset / Save / Apply) always stay on screen.
pub(crate) fn sidebar(state: &FlyStation) -> Element<'_, Message> {
    let width = sidebar_width(state);
    let labels = sidebar_labels_visible(state);
    let sections = nav_sections(state);
    let mut nav = column![].spacing(4).width(Length::Fill);
    for section in sections {
        nav = nav.push(section_button(state, section, labels));
    }
    let nav = theme::thin_scrollable(nav)
        .width(Length::Fill)
        .height(Length::Fill);
    let mut col = column![nav].spacing(6);
    if labels {
        col = col.push(apply_bar(state));
        col = col.push(service_status_sidebar(state));
    } else {
        col = col.push(apply_bar_compact(state));
        let running = state.status.is_some();
        let label = if state.service_busy || state.daemon_starting {
            crate::i18n::tr("Сервис: выполняется…", "Service: working…")
        } else if running && state.service_installed {
            crate::i18n::tr(
                "Сервис: работает · в автозапуске",
                "Service: running · autostart on",
            )
        } else if running {
            crate::i18n::tr("Сервис: работает", "Service: running")
        } else if state.service_installed {
            crate::i18n::tr(
                "Сервис: остановлен · в автозапуске",
                "Service: stopped · autostart on",
            )
        } else {
            crate::i18n::tr("Сервис: остановлен", "Service: stopped")
        };
        let dark = state.app_settings.dark_theme;
        let dot_color = if state.service_busy || state.daemon_starting {
            theme::warning_for(dark)
        } else if running {
            theme::success_for(dark)
        } else {
            theme::muted_for(dark)
        };
        col = col.push(
            row![
                container(icon::dot(dot_color, 10.0))
                    .width(Length::Fill)
                    .align_x(Alignment::Center),
                help_tip(label),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        );
        if state.output_muted
            || state.macro_recording.is_some()
            || state.combo_button_capture.is_some()
        {
            col = col.push(
                row![
                    container(icon::dot(
                        theme::warning_for(state.app_settings.dark_theme),
                        10.0
                    ))
                    .width(Length::Fill)
                    .align_x(Alignment::Center),
                    help_tip(crate::i18n::tr(
                        "Вывод заглушён на время записи.",
                        "Output is muted while recording."
                    )),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            );
        }
    }
    let col = col
        .padding(if labels { 12 } else { 8 })
        .width(Length::Fixed((width - 8.0).max(0.0)))
        .height(Length::Fill);
    row![
        container(col).style(theme::card_style).height(Length::Fill),
        sidebar_handle(width).map(Message::SidebarHandle),
    ]
    .spacing(0)
    .height(Length::Fill)
    .into()
}

/// Status bar (28px, redesign): connection, battery, measured
/// polling Hz, firmware version, active layer, latency p50, remap
/// status — all in monospace from the daemon's real snapshots.
pub(crate) fn status_bar(state: &FlyStation) -> Element<'_, Message> {
    let lang = state.app_settings.lang;
    let status = state.status.as_ref();
    let kind = if is_xinput(state) {
        "XInput"
    } else if is_switch_pro(state) {
        "Switch Pro"
    } else if is_sony(state) {
        input_engine::profile::device_label(connected_kind(state))
    } else if connected_v1_model(state).is_some() {
        connected_model_label(state)
    } else if status.is_some() {
        "Vader 4 Pro"
    } else {
        "—"
    };
    let battery = state
        .live_state
        .as_ref()
        .and_then(|l| l.battery)
        .map(|b| format!("{b}%"))
        .or_else(|| {
            state
                .device_info
                .as_ref()
                .filter(|_| !is_xinput(state))
                .map(|i| crate::tr_format!("код {}", "code {}", i.battery))
        })
        .unwrap_or_else(|| "—".into());
    let hz = status.map(|s| s.frames_hz).unwrap_or(0);
    let fw = state
        .device_info
        .as_ref()
        .map(|i| format!("0x{:04X}", i.firmware))
        .unwrap_or_else(|| "—".into());
    let layer = state
        .live_state
        .as_ref()
        .map(|l| l.active_layer.clone())
        .unwrap_or_else(|| "—".into());
    let lat = status
        .map(|s| crate::tr_format!("{} мс", "{} ms", s.latency_p50_us / 1000))
        .unwrap_or_else(|| "—".into());
    let remap = if state.output_muted
        || state.macro_recording.is_some()
        || state.combo_button_capture.is_some()
    {
        i18n::t(lang, "output_muted_recording")
    } else {
        i18n::t(lang, "remap_active")
    };
    let line = crate::tr_format!(
        "{kind} · батарея {battery} · {hz} Hz · fw {fw} · {} {layer} · latency {lat} · {remap}",
        "{kind} · battery {battery} · {hz} Hz · fw {fw} · {} {layer} · latency {lat} · {remap}",
        i18n::t(lang, "active_layer")
    );
    let info: Element<'_, Message> = container(
        text(line)
            .size(theme::T_HINT)
            .font(theme::MONO)
            .style(theme::muted_style),
    )
    .height(Length::Fixed(theme::STATUSBAR_H))
    .width(Length::Fill)
    .align_y(Alignment::Center)
    .into();
    let Some(toast) = state.toasts.first() else {
        return info;
    };
    // The active notification is overlaid on the right side of the status
    // bar and clipped to its height by the slide viewport.
    let offset = toast_offset_y(state) * theme::STATUSBAR_H;
    let notification = crate::widgets::slide_clip::slide_clip(
        status_toast(state, toast, 0),
        theme::STATUSBAR_H,
        offset,
    );
    iced::widget::Stack::new()
        .width(Length::Fill)
        .height(Length::Fixed(theme::STATUSBAR_H))
        .push(info)
        .push(notification)
        .into()
}

fn ellipsize(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        let mut out: String = text.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

/// One compact status-bar notification: kind dot, one-line message,
/// optional Undo/Unmute action and the close cross.
fn status_toast<'a>(state: &'a FlyStation, toast: &'a Toast, index: usize) -> Element<'a, Message> {
    let dark = state.app_settings.dark_theme;
    let dot_color = match toast.kind {
        ToastKind::Success => theme::success_for(dark),
        ToastKind::Warning => theme::warning_for(dark),
        ToastKind::Error => theme::danger_for(dark),
        ToastKind::Info => theme::info_for(dark),
    };
    let action_label = match &toast.action {
        Some(ToastAction::RestoreProfile(_)) => Some(crate::i18n::tr("Отменить", "Undo")),
        Some(ToastAction::UnmuteOutput) => Some(crate::i18n::tr("Снять паузу", "Unmute")),
        None => None,
    };
    let max_pill_w = (state.window_width - sidebar_width(state) - 90.0).clamp(260.0, 560.0);
    let action_px = action_label
        .map(|label| label.chars().count() as f32 * 6.4 + 26.0)
        .unwrap_or(0.0);
    let text_px = (max_pill_w - 16.0 - 7.0 - 16.0 - 20.0 - action_px - 24.0).max(60.0);
    let max_chars = (text_px / 6.4).floor().max(8.0) as usize;
    let label = ellipsize(&toast.text, max_chars);
    let mut row = row![]
        .spacing(8)
        .align_y(Alignment::Center)
        .push(icon::dot(dot_color, 7.0))
        .push(
            text(label)
                .size(12)
                .wrapping(iced::widget::text::Wrapping::None),
        );
    if let Some(action_label) = action_label {
        row = row.push(
            button(text(action_label).size(11))
                .style(theme::chip_style(true))
                .padding([2, 8])
                .on_press(Message::ToastActionPressed(index)),
        );
    }
    row = row.push(
        button(icon::icon(Icon::Close, 11.0, Tone::Text))
            .style(theme::ghost_style)
            .padding([2, 4])
            .on_press(Message::DismissToast(index)),
    );
    let pill = container(row)
        .style(theme::status_toast_style(dot_color))
        .padding([2, 8]);
    container(pill)
        .width(Length::Fill)
        .height(Length::Fixed(theme::STATUSBAR_H))
        .align_x(Alignment::End)
        .align_y(Alignment::Center)
        .into()
}
