use super::*;
use iced::widget::column;

/// Human label for the daemon-applied output standard (IPC status):
/// what games actually see right now.
fn applied_output_label(status: &flystation_ipc::DaemonStatus) -> String {
    match status.output_device.as_str() {
        "switch-pro" => "виртуальный Switch Pro".into(),
        "native" => "прямой (родной пад)".into(),
        other => {
            if other == "xinput" || other.is_empty() {
                if status.virtual_pad_present {
                    "виртуальный XInput".into()
                } else if other == "xinput" {
                    "виртуальный XInput (пад не создан)".into()
                } else {
                    "виртуальный XInput".into()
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
    let dirty = state.draft.as_ref().map(|d| d.is_dirty()).unwrap_or(false);
    let applied = state.profile_name.clone();
    let name_text = applied.clone().unwrap_or_else(|| "не применён".to_string());
    let mut info = row![
        text("Профиль").size(12).style(theme::muted_style),
        text(name_text).size(14).width(Length::FillPortion(2)),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    if dirty {
        info = info.push(
            row![
                icon::dot(theme::WARNING, 8.0),
                text("изменён")
                    .size(12)
                    .style(|_| iced::widget::text::Style {
                        color: Some(theme::WARNING),
                    }),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        );
    }
    if let Some(draft) = &state.draft {
        let output = draft.current().output_device.as_str();
        info = info.push(text("Вывод").size(12).style(theme::muted_style));
        info = info.push(app_chip(
            "Вирт. XInput".to_string(),
            output == "xinput",
            Message::SetOutputDevice("xinput".to_string()),
        ));
        info = info.push(app_chip(
            "Вирт. Switch Pro".to_string(),
            output == "switch-pro",
            Message::SetOutputDevice("switch-pro".to_string()),
        ));
        info = info.push(app_chip(
            "Прямой".to_string(),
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
                    text(format!("· в игре: {applied}"))
                        .size(11)
                        .style(theme::muted_style),
                );
                if status.output_device != output {
                    info = info.push(text("≠ черновик — нужен «Применить»").size(11).style(|_| {
                        iced::widget::text::Style {
                            color: Some(theme::WARNING),
                        }
                    }));
                }
            }
            if let Some(err) = &status.output_error {
                info = info.push(text(format!("виртуальный пад: {err}")).size(11).style(|_| {
                    iced::widget::text::Style {
                        color: Some(theme::WARNING),
                    }
                }));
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
                        "Windows: физический XInput-пад не скрывается — игра может видеть два пада",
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
            DeviceChoice::Auto => f.write_str("Авто"),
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
            label.push_str(" · активен");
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
        .placeholder("Геймпад…")
        .padding([6, 10])
        .width(Length::Fixed(230.0))
        .into(),
    )
}

/// Top bar (56px, redesign): logo → device → profile (combo
/// with the daemon's list) → applied indicator → Undo/Redo →
/// Tester → output pause → command palette (Ctrl+K).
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
    .placeholder("Профиль…")
    .padding([6, 10]);
    let dirty = state.draft.as_ref().map(|d| d.is_dirty()).unwrap_or(false);
    let applied_text = if dirty {
        format!(
            "● {} {}",
            state.draft.as_ref().map(|d| d.diff_count()).unwrap_or(0),
            if lang == Lang::En {
                "changes"
            } else {
                "изменений"
            }
        )
    } else {
        i18n::t(lang, "changes_saved").to_string()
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
                button(text(i18n::t(lang, "nav_tester")).size(12))
                    .style(theme::chip_style(
                        state.mapping_panel == MappingPanel::Tester && state.page == Page::Mapping,
                    ))
                    .padding([6, 12])
                    .on_press(Message::ActivateSection(NavSection::Tester)),
            )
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
                        text(i18n::t(lang, "pause_output")).size(12),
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
    let all: [(PaletteAction, &str, &str); 19] = [
        (PaletteAction::GoDevice, "Устройство", "Device"),
        (PaletteAction::GoButtons, "Кнопки", "Buttons"),
        (PaletteAction::GoSticks, "Стики", "Sticks"),
        (PaletteAction::GoTriggers, "Триггеры", "Triggers"),
        (PaletteAction::GoGyro, "Гироскоп", "Gyro"),
        (PaletteAction::GoMacros, "Макросы", "Macros"),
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
        list = list.push(text("Ничего не найдено").size(12).style(theme::muted_style));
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

/// Mapping sub-navigation (redesign): Radial, binding list, tester.
pub(crate) fn header(state: &FlyStation) -> Element<'_, Message> {
    if state.page != Page::Mapping {
        return row![].into();
    }
    let Some(draft) = &state.draft else {
        return row![].into();
    };
    let profile = draft.current();
    let panel = state.mapping_panel;
    // Sub-navigation inside mapping: sidebar sections lead to panels,
    // here remain Radial (no separate section in the mockup),
    // the binding list and the tester.
    let row = row![
        app_chip(
            format!("Radial ({})", profile.radial_menus.len()),
            panel == MappingPanel::Radial,
            Message::SetPanel(MappingPanel::Radial),
        ),
        app_chip(
            "Список биндов".to_string(),
            panel == MappingPanel::Bindings,
            Message::FocusLayoutSearch,
        ),
        app_chip(
            "Тестер".to_string(),
            panel == MappingPanel::Tester,
            Message::SetPanel(MappingPanel::Tester),
        ),
    ]
    .spacing(6)
    .wrap();
    container(row)
        .style(theme::card_style)
        .padding(10)
        .width(Length::Fill)
        .into()
}

/// Draft actions: Reset / Save / Apply (user request 2026-12-20). Save and
/// Apply are independent — Apply pushes the draft to the gamepad without
/// saving and disables until the next edit; Save/Discard stay enabled while
/// there are unsaved changes. Shown when there is anything to save OR apply.
/// `vertical` renders the left-sidebar panel (full mode); the horizontal bar
/// is the narrow-window fallback kept in the main column.
pub(crate) fn apply_bar(state: &FlyStation, vertical: bool) -> Element<'_, Message> {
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
        "изменений"
    };
    let status = if dirty && needs_apply {
        format!("{n} {changes_word} · {}", i18n::t(lang, "not_applied"))
    } else if dirty {
        format!("{n} {changes_word}")
    } else {
        i18n::t(lang, "not_applied").to_string()
    };
    let dot_color = if dirty { theme::WARNING } else { theme::INFO };

    if vertical {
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
                    text("геймпад не подключён — только сохранить")
                        .size(11)
                        .style(theme::muted_style),
                );
            } else {
                col = col.push(
                    text(format!(
                        "профиль для {} — подключён {}",
                        input_engine::profile::device_label(&draft.current().device),
                        connected_model_label(state),
                    ))
                    .size(11)
                    .style(theme::muted_style),
                );
                col = col.push(
                    button(text(format!("Привязать к {}", connected_model_label(state))).size(12))
                        .style(theme::secondary_style)
                        .padding([5, 12])
                        .width(Length::Fill)
                        .on_press(Message::DraftRetarget),
                );
            }
        }
        return container(col)
            .style(theme::surface2_style)
            .padding(10)
            .width(Length::Fill)
            .into();
    }

    // Horizontal bar (narrow-window fallback, kept in the main column).
    let mut row = row![]
        .spacing(8)
        .align_y(Alignment::Center)
        .push(icon::dot(dot_color, 8.0))
        .push(text(status).size(12).font(theme::MONO))
        .push(iced::widget::horizontal_space().width(Length::Fill));
    row = row.push(reset).push(save).push(apply);
    if !can_apply {
        // Dead-end fix (user request 2026-12-20): a profile stamped with
        // a transport mode the pad has left (XInput → DInput) is not
        // appliable — offer an explicit re-bind to the connected device
        // instead of a silent "save only".
        if kind.is_empty() {
            row = row.push(
                text("геймпад не подключён — только сохранить")
                    .size(11)
                    .style(theme::muted_style),
            );
        } else {
            row = row
                .push(
                    text(format!(
                        "профиль для {} — подключён {}",
                        input_engine::profile::device_label(&draft.current().device),
                        connected_model_label(state),
                    ))
                    .size(11)
                    .style(theme::muted_style),
                )
                .push(
                    button(text(format!("Привязать к {}", connected_model_label(state))).size(12))
                        .style(theme::secondary_style)
                        .padding([5, 12])
                        .on_press(Message::DraftRetarget),
                );
        }
    }
    container(row)
        .style(theme::surface2_style)
        .padding([8, 12])
        .width(Length::Fill)
        .into()
}

pub(crate) fn service_status_sidebar(state: &FlyStation) -> Element<'_, Message> {
    let running = state.status.is_some();
    let label = if state.service_busy || state.daemon_starting {
        "Сервис: выполняется…"
    } else if running && state.service_installed {
        "Сервис: работает · в автозапуске"
    } else if running {
        "Сервис: работает"
    } else if state.service_installed {
        "Сервис: остановлен · в автозапуске"
    } else {
        "Сервис: остановлен"
    };
    let mut col = column![text(label).size(11).style(theme::faint_style)].spacing(2);
    // Global mute indicator (audit stage 4): visible on any page
    // while macro recording/button capture is running or the daemon confirmed the mute.
    if state.output_muted || state.macro_recording.is_some() || state.combo_button_capture.is_some()
    {
        col = col.push(text("● Вывод заглушён (запись)").size(11).style(|_| {
            iced::widget::text::Style {
                color: Some(theme::WARNING),
            }
        }));
    }
    col.into()
}

/// Redesign sidebar: capability-driven sections (no gyro — no
/// section), dirty/conflict/macro-count badges, gamepad navigation
/// focus ring. <900px — 64px rail (icons only).
pub(crate) fn sidebar(state: &FlyStation) -> Element<'_, Message> {
    let rail = state.window_width < 900.0;
    let width = if rail {
        theme::RAIL_W
    } else {
        theme::SIDEBAR_W
    };
    let sections = nav_sections(state);
    let mut nav = column![].spacing(4);
    for section in sections {
        nav = nav.push(section_button(state, section, rail));
    }
    let mut col = column![nav, vertical_space().height(Length::Fill)].spacing(6);
    if rail {
        let connected = state
            .status
            .as_ref()
            .map(|s| s.device_connected)
            .unwrap_or(false);
        col = col.push(
            container(icon::dot(
                if connected {
                    theme::SUCCESS
                } else {
                    theme::TEXT_MUTED
                },
                10.0,
            ))
            .width(Length::Fill)
            .align_x(Alignment::Center),
        );
    } else {
        // Draft actions (Reset/Save/Apply) sit at the bottom of the left block,
        // right above the service status (user request 2026-12-20).
        col = col.push(apply_bar(state, true));
        col = col.push(service_status_sidebar(state));
    }
    let col = col
        .padding(if rail { 8 } else { 12 })
        .width(Length::Fixed(width))
        .height(Length::Fill);
    container(col).style(theme::card_style).into()
}

/// Content section header: title + one-line description
/// (redesign; shell strings go through the i18n dictionary).
pub(crate) fn section_header(state: &FlyStation) -> Element<'_, Message> {
    let lang = state.app_settings.lang;
    let (title_key, desc_ru, desc_en) = match state.page {
        Page::Overview => (
            "nav_device",
            "Состояние устройства и живой ввод",
            "Device state and live input",
        ),
        Page::Profiles => (
            "nav_profiles",
            "Библиотека профилей и предпросмотр слоёв",
            "Profile library and layer preview",
        ),
        Page::Device => (
            "nav_light",
            "Подсветка устройства (steady/streamlined)",
            "Device lighting (steady/streamlined)",
        ),
        Page::Settings => (
            "nav_settings",
            "Приложение, сервис и диагностика",
            "App, service and diagnostics",
        ),
        Page::Mapping => match state.mapping_panel {
            MappingPanel::Button => (
                "nav_buttons",
                "Назначение действий кнопкам и слоям",
                "Assign actions to buttons and layers",
            ),
            MappingPanel::Analog => (
                "nav_sticks",
                "Стики и триггеры: мёртвые зоны, кривые, зоны",
                "Sticks and triggers: deadzones, curves, zones",
            ),
            MappingPanel::Gyro => (
                "nav_gyro",
                "Гироскоп, прицеливание и stick↔mouse",
                "Gyro, aiming and stick↔mouse",
            ),
            MappingPanel::Combos => (
                "nav_macros",
                "Макросы и комбо с таймлайном шагов",
                "Macros and combos with a step timeline",
            ),
            MappingPanel::Radial => (
                "nav_macros",
                "Radial-меню: сектора по правому стику",
                "Radial menus: sectors via right stick",
            ),
            MappingPanel::Rumble => (
                "nav_rumble",
                "Уровень и тест вибрации",
                "Rumble level and test",
            ),
            MappingPanel::RumblePatterns => (
                "nav_rumble_patterns",
                "Библиотека паттернов вибрации и конструктор шагов",
                "Rumble pattern library and step constructor",
            ),
            MappingPanel::Bindings => (
                "nav_buttons",
                "Полный список назначений слоя",
                "Full binding list of the layer",
            ),
            MappingPanel::Tester => (
                "nav_tester",
                "Живой ввод: кнопки, оси, gyro, Hz и latency",
                "Live input: buttons, axes, gyro, Hz, latency",
            ),
        },
    };
    let desc = if lang == Lang::En { desc_en } else { desc_ru };
    // Offline state: the device was disconnected mid-work.
    let offline = state.status.is_some()
        && !state
            .status
            .as_ref()
            .map(|s| s.device_connected)
            .unwrap_or(false);
    let mut col = column![
        text(i18n::t(lang, title_key)).size(theme::T_TITLE),
        text(desc).size(12).style(theme::muted_style),
    ]
    .spacing(2);
    if offline {
        col = col.push(
            text(i18n::t(lang, "offline_editing"))
                .size(12)
                .style(theme::warning_style),
        );
    }
    col.into()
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
                .map(|i| format!("код {}", i.battery))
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
        .map(|s| format!("{} мс", s.latency_p50_us / 1000))
        .unwrap_or_else(|| "—".into());
    let remap = if state.output_muted
        || state.macro_recording.is_some()
        || state.combo_button_capture.is_some()
    {
        i18n::t(lang, "output_muted_recording")
    } else {
        i18n::t(lang, "remap_active")
    };
    let line = format!(
        "{kind} · батарея {battery} · {hz} Hz · fw {fw} · {} {layer} · latency {lat} · {remap}",
        i18n::t(lang, "active_layer")
    );
    container(
        text(line)
            .size(theme::T_HINT)
            .font(theme::MONO)
            .style(theme::muted_style),
    )
    .height(Length::Fixed(theme::STATUSBAR_H))
    .width(Length::Fill)
    .align_y(iced::Alignment::Center)
    .into()
}

/// Toasts at the bottom right (redesign): stack of up to 5, kind dot, action
/// "Undo"/"Lift pause", close button. Auto-dismiss — by ttl_ms
/// in the Tick handler.
pub(crate) fn toasts_view(state: &FlyStation) -> Element<'_, Message> {
    let mut col = column![].spacing(8).align_x(Alignment::End);
    for (i, toast) in state.toasts.iter().enumerate() {
        let (dot_color, action_label) = match (toast.kind, &toast.action) {
            (ToastKind::Success, _) => (theme::SUCCESS, None),
            (ToastKind::Warning, _) => (theme::WARNING, Some("Снять паузу")),
            (ToastKind::Error, _) => (theme::DANGER, None),
            (ToastKind::Info, _) => (theme::INFO, None),
        };
        let action_label = match &toast.action {
            Some(ToastAction::RestoreProfile(_)) => Some("Отменить"),
            Some(ToastAction::UnmuteOutput) => Some("Снять паузу"),
            None => action_label,
        };
        let mut row = row![]
            .spacing(8)
            .align_y(Alignment::Center)
            .push(icon::dot(dot_color, 8.0))
            .push(text(toast.text.clone()).size(12))
            .push(iced::widget::horizontal_space().width(Length::Fixed(8.0)));
        if let Some(label) = action_label {
            row = row.push(
                button(text(label).size(12))
                    .style(theme::chip_style(true))
                    .padding([4, 10])
                    .on_press(Message::ToastActionPressed(i)),
            );
        }
        row = row.push(
            button(icon::icon(Icon::Close, 12.0, Tone::Text))
                .style(theme::ghost_style)
                .padding([4, 6])
                .on_press(Message::DismissToast(i)),
        );
        col = col.push(
            container(row.width(Length::Fixed(360.0)))
                .style(theme::overlay_style)
                .padding([8, 10]),
        );
    }
    container(col)
        .width(Length::Fill)
        .align_x(Alignment::End)
        .into()
}
