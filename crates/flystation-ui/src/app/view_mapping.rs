use super::*;
use iced::widget::column;

/// Compact device chip for the top bar: name, connection kind,
/// battery, status — text is taken from the daemon's real snapshots.
pub(crate) fn device_chip_text(state: &FlyStation) -> String {
    let lang = state.app_settings.lang;
    let connected = state
        .status
        .as_ref()
        .map(|s| s.device_connected)
        .unwrap_or(false);
    let name = if is_xinput(state) {
        "XInput Controller"
    } else if is_switch_pro(state) {
        "Switch Pro Controller"
    } else if is_sony(state) {
        input_engine::profile::device_label(connected_kind(state))
    } else if connected_v1_model(state).is_some() {
        connected_model_label(state)
    } else {
        "Vader 4 Pro"
    };
    let battery = state
        .live_state
        .as_ref()
        .and_then(|l| l.battery)
        .map(|b| {
            if is_switch_pro(state) {
                if b == 6 {
                    "зарядка".to_string()
                } else {
                    format!("уровень {b}/5")
                }
            } else {
                format!("{b}%")
            }
        })
        .unwrap_or_else(|| "—".to_string());
    format!(
        "{name} · {} · {battery}",
        if connected {
            i18n::t(lang, "device_connected")
        } else {
            i18n::t(lang, "device_disconnected")
        }
    )
}

/// Input tester (redesign): all buttons with raw highlighting, axes/triggers/
/// gyro as numbers (mono), polling Hz and latency from DaemonStatus, recording
/// 10 s → CSV. Sticking/drift is highlighted with a warning.
pub(crate) fn tester_view(state: &FlyStation) -> Element<'_, Message> {
    let lang = state.app_settings.lang;
    let live = state.live_state.as_ref();
    let pressed: Vec<String> = live.map(|l| l.buttons.clone()).unwrap_or_default();
    let mut grid = row![].spacing(6);
    for (name, _) in input_engine::engine::ALL_BUTTONS {
        let on = pressed.iter().any(|b| b == name);
        let btn = button(text(name.to_string()).size(12).font(theme::MONO))
            .style(if on {
                theme::primary_style
            } else {
                theme::secondary_style
            })
            .padding([6, 10]);
        grid = grid.push(btn);
    }
    let raw = match live {
        Some(l) => format!(
            "LX {:>6}  LY {:>6}   RX {:>6}  RY {:>6}\nLT {:>3}  RT {:>3}   hat {}\ngyro {:.2} {:.2} {:.2} °/s\naccel {:.2} {:.2} {:.2}\nбатарея {} · слой {}",
            l.lx,
            l.ly,
            l.rx,
            l.ry,
            l.lt,
            l.rt,
            l.hat,
            l.gyro[0],
            l.gyro[1],
            l.gyro[2],
            l.accel[0],
            l.accel[1],
            l.accel[2],
            l.battery.map(|b| format!("{b}%")).unwrap_or_else(|| "—".into()),
            l.active_layer
        ),
        None => "нет живого состояния — включён ли живой монитор и подключён ли геймпад?"
            .to_string(),
    };
    // Stick drift at rest: nonzero deflection while the sticks are released.
    let drift = live.filter(|l| {
        (l.lx.abs() > 1000 || l.ly.abs() > 1000 || l.rx.abs() > 1000 || l.ry.abs() > 1000)
            && l.buttons.is_empty()
    });
    let status = state.status.as_ref();
    let hz = status.map(|s| s.frames_hz).unwrap_or(0);
    let lat = status
        .map(|s| format!("p50 {} мс", s.latency_p50_us / 1000))
        .unwrap_or_else(|| "—".into());
    let mut col = column![
        text(i18n::t(lang, "nav_tester")).size(theme::T_TITLE),
        text(format!("Опрос: {hz} Hz · latency {lat}"))
            .size(12)
            .font(theme::MONO)
            .style(theme::muted_style),
        grid.wrap(),
        text(raw).size(12).font(theme::MONO),
    ]
    .spacing(10);
    if let Some(l) = drift {
        col = col.push(
            text(format!(
                "Стик дрейфует в покое (LX {} LY {} RX {} RY {}) — запустите калибровку: проверьте мёртвую зону в «Стиках»",
                l.lx, l.ly, l.rx, l.ry
            ))
            .size(12)
            .style(theme::warning_style),
        );
    }
    let mut rec = button(text(if state.tester_recording {
        format!("Остановить запись… ({})", state.tester_samples.len())
    } else {
        "Запись 10 с → экспорт CSV".to_string()
    }))
    .style(theme::primary_style)
    .padding([6, 14]);
    rec = rec.on_press(Message::TesterToggleRecord);
    col = col.push(rec);
    col.push(
        text(
            "CSV пишется в файл из поля экспорта профилей (или flystation-tester.csv в рабочей папке). \
             Во время записи навигация геймпадом по UI отключена.",
        )
        .size(12)
        .style(theme::muted_style),
    )
    .into()
}

/// Mapping: pad card with profile and layer on the left, contextual
/// inspector on the right; the section switcher is in the window header.
pub(crate) fn mapping_view(state: &FlyStation) -> Element<'_, Message> {
    let Some(draft) = &state.draft else {
        return column![
            text(
                state
                    .draft_error
                    .clone()
                    .unwrap_or_else(|| "профиль загружается…".to_string())
            )
            .size(14),
            button(text("Обновить").size(13))
                .style(theme::secondary_style)
                .padding([5, 12])
                .on_press(Message::Refresh),
        ]
        .spacing(8)
        .into();
    };
    let profile = draft.current();
    let layer_name = layout_layer_name(state);
    let layer = profile
        .layers
        .iter()
        .find(|l| l.name == layer_name)
        .or(profile.layers.first());
    let pressed: Vec<String> = state
        .live_state
        .as_ref()
        .map(|s| s.buttons.clone())
        .unwrap_or_default();
    let mapped: Vec<(String, String)> = layer
        .map(|l| {
            l.map
                .iter()
                .map(|(name, action)| (name.clone(), layout::action_badge(action)))
                .collect()
        })
        .unwrap_or_default();
    let xinput = is_xinput(state);
    let switch_pro = is_switch_pro(state);
    // Button targets (button:/chord/zones/radial) are filtered by the profile's
    // output standard, not by the connected input: an XInput pad can
    // emit CAPTURE of a virtual Switch Pro, while M1–M4/C/Z do not exist on
    // Switch Pro output. Sources (the pad layout) are still filtered
    // by input via xinput/switch_pro above.
    let kind = profile.output_device.as_str();
    let sony = is_sony(state);
    let sony_edge = is_sony_edge(state);
    let pad_view = if xinput || switch_pro || (sony && !sony_edge) {
        PadView::Top
    } else {
        state.layout_view
    };
    let has_cz = connected_v1_model(state)
        .map(|m| m.has_cz())
        .unwrap_or(true);
    // A selected source absent on the input device
    // (M1–M4/C/Z on XInput/DS4, C/Z on Apex 4, etc.) is reset.
    let caps = capabilities(state);
    let selected = match state.layout_selected.as_deref() {
        Some(name) if caps.hidden_buttons.contains(&name) => None,
        _ => state.layout_selected.clone(),
    };
    let diagram = PadDiagram {
        pressed,
        selected: selected.clone(),
        view: pad_view,
        mapped,
        live: state.live_state.as_ref().map(PadLive::from_live),
        xinput,
        switch_pro,
        sony,
        sony_edge,
        has_cz,
        badge_color: theme::layer_color(
            profile
                .layers
                .iter()
                .position(|l| l.name == layer_name)
                .unwrap_or(0),
        ),
        interactive: true,
    };
    // The pad takes all available card space and scales
    // to fit it (scale-to-fit in PadDiagram), without spilling under the inspector.
    let pad_canvas: Element<'_, String> = canvas::Canvas::new(diagram)
        .width(Length::Fill)
        .height(Length::Fill)
        .into();
    let pad_canvas = pad_canvas.map(|name| Message::Layout(LayoutMessage::SelectButton(name)));

    let mut view_row = row![app_chip(
        "Сверху".to_string(),
        pad_view == PadView::Top,
        Message::Layout(LayoutMessage::SetView(PadView::Top)),
    )]
    .spacing(6)
    .align_y(Alignment::Center);
    if !xinput && !switch_pro && !(sony && !sony_edge) {
        view_row = view_row.push(app_chip(
            "Сзади (M1–M4)".to_string(),
            pad_view == PadView::Back,
            Message::Layout(LayoutMessage::SetView(PadView::Back)),
        ));
    }
    let view_row = view_row
        .push(
            text("Нажмите кнопку на геймпаде — она подсветится")
                .size(12)
                .style(theme::muted_style),
        )
        .wrap();

    let panel = match state.mapping_panel {
        MappingPanel::Gyro if xinput => MappingPanel::Button,
        MappingPanel::Button => MappingPanel::Button,
        MappingPanel::Analog => MappingPanel::Analog,
        MappingPanel::Gyro => MappingPanel::Gyro,
        MappingPanel::Combos => MappingPanel::Combos,
        MappingPanel::Radial => MappingPanel::Radial,
        MappingPanel::Rumble => MappingPanel::Rumble,
        MappingPanel::RumblePatterns => MappingPanel::RumblePatterns,
        MappingPanel::Bindings => MappingPanel::Bindings,
        MappingPanel::Tester => MappingPanel::Tester,
    };
    let left = column![container(
        column![
            // Native (прямой) output semantics (user request 2026-12-20):
            // the physical pad reaches games unmodified, so pad→pad
            // mappings and stick processing cannot take effect — only
            // keyboard/mouse side effects do. Say it at the mapping page
            // instead of leaving it to TROUBLESHOOTING.md.
            if profile.output_device == "native" {
                text("Прямой вывод: физический пад идёт в игру напрямую. Назначения на кнопки геймпада и обработка стиков не работают — работают клавиши, мышь и макросы из клавиш/мыши.")
                    .size(12)
                    .style(|_| iced::widget::text::Style {
                        color: Some(theme::WARNING),
                    })
            } else {
                text("")
            },
            view_row,
            pad_canvas
        ]
            .spacing(10)
            .height(Length::Fill),
    )
    .style(theme::card_style)
    .padding(14)
    .width(Length::Fill)
    .height(Length::Fill),]
    .spacing(12)
    .width(Length::FillPortion(9))
    .height(Length::Fill);

    let recording_view = state
        .macro_recording
        .as_ref()
        .map(|rec| combos::RecordingView {
            finishing: rec.finishing,
            elapsed_ms: rec.elapsed_ms,
            event_count: rec.events.len(),
            recent: macro_recorder::recent_lines(&rec.events, rec.start_wall_ms, 8),
        });
    let inspector_body: Element<'_, Message> = match panel {
        MappingPanel::Button => {
            let button_selected = if (xinput || switch_pro)
                && matches!(
                    state.layout_selected.as_deref(),
                    Some("M1" | "M2" | "M3" | "M4" | "C" | "Z")
                ) {
                None
            } else {
                state.layout_selected.as_deref()
            };
            // Rumble is available on all connected devices/modes.
            let has_rumble = state
                .status
                .as_ref()
                .map(|s| s.device_connected)
                .unwrap_or(false);
            column![
                layout::button_inspector(
                    profile,
                    button_selected,
                    &layer_name,
                    state.layout_key_capture,
                    state.advanced_open,
                    state.number_edit.as_ref(),
                    kind,
                )
                .map(Message::Layout),
                layout::rumble_overlay(
                    profile,
                    button_selected,
                    &layer_name,
                    &state.rumble_lib,
                    has_rumble,
                )
                .map(Message::Layout),
            ]
            .spacing(12)
            .into()
        }
        MappingPanel::Analog => analog::control_editor(
            profile,
            state.analog_control,
            state.live_state.as_ref(),
            state.zones_open,
            state.number_edit.as_ref(),
            kind,
            &state.rumble_lib,
        )
        .map(Message::Analog),
        MappingPanel::Gyro => {
            let mut col = column![].spacing(10);
            match &state.motion {
                Some(m) => {
                    col = col.push(
                        motion::view(
                            m,
                            &state.mouse_sensitivity_text,
                            &state.decay_text,
                            state.number_edit.as_ref(),
                        )
                        .map(Message::Motion),
                    );
                }
                None => {
                    col = col.push(
                        text(state.motion_error.clone().unwrap_or_else(|| {
                            "настройки движения недоступны — примените профиль".to_string()
                        }))
                        .size(13)
                        .style(theme::muted_style),
                    );
                }
            }
            col = col.push(disclosure_chip(
                "Дополнительно: цель, flick, virtual gyro",
                state.gyro_advanced_open,
                Message::ToggleGyroAdvanced,
            ));
            if state.gyro_advanced_open {
                col = col.push(
                    analog::gyro_advanced(profile, state.number_edit.as_ref()).map(Message::Analog),
                );
            }
            col.into()
        }
        MappingPanel::Combos => combos::view(
            profile,
            state.combo_selected,
            recording_view.as_ref(),
            state.combo_key_capture,
            state.combo_button_capture,
            state.number_edit.as_ref(),
            kind,
        )
        .map(Message::Combos),
        MappingPanel::Radial => {
            radial::view(profile, state.radial_selected, kind).map(Message::Radial)
        }
        MappingPanel::Rumble => rumble::view(rumble::RumbleViewState {
            left: state.rumble_left,
            right: state.rumble_right,
            left_trigger: state.rumble_left_trigger,
            right_trigger: state.rumble_right_trigger,
            duration_ms: state.rumble_duration_ms,
            level: profile.rumble_level as f32,
            xinput,
            switch_pro,
            has_trigger_rumble: capabilities(state).has_trigger_rumble,
            number_edit: state.number_edit.as_ref(),
        })
        .map(Message::Rumble),
        MappingPanel::RumblePatterns => {
            rumble_patterns::view(rumble_patterns::RumblePatternsViewState {
                library: &state.rumble_lib,
                selected: state.rumble_sel,
                edit: state.rumble_edit.as_ref(),
                advanced: state.rumble_advanced,
                error: state.rumble_lib_error.as_deref(),
                has_trigger_rumble: capabilities(state).has_trigger_rumble,
                number_edit: state.number_edit.as_ref(),
            })
            .map(Message::RumblePatterns)
        }
        MappingPanel::Bindings => {
            let caps = capabilities(state);
            layout::bindings_list(
                profile,
                &layer_name,
                &state.layout_search,
                caps.hidden_buttons,
            )
            .map(Message::Layout)
        }
        MappingPanel::Tester => tester_view(state),
    };
    let right = container(theme::thin_scrollable(inspector_body).height(Length::Fill))
        .style(theme::card_style)
        .padding(14)
        .width(Length::FillPortion(10))
        .height(Length::Fill);

    // Layout responsiveness: <1200px the inspector moves below the render.
    if state.window_width < 1200.0 {
        column![
            left.height(Length::FillPortion(5)),
            right.height(Length::FillPortion(5))
        ]
        .spacing(12)
        .height(Length::Fill)
        .into()
    } else {
        row![left, right].spacing(12).height(Length::Fill).into()
    }
}
