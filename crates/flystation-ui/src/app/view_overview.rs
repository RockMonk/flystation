use super::*;
use crate::widgets::help_tip::help_tip;
use iced::widget::column;

/// Device hero cards (redesign, "Device" screen):
/// battery, connection, firmware, measured polling, latency.
/// The "Calibration"/"Tester" buttons lead to real sections; there is no firmware
/// update or polling setter in the daemon IPC — an honest caption.
pub(crate) fn hero_card(
    title: &'static str,
    value: String,
    sub: String,
) -> Element<'static, Message> {
    container(
        column![
            row![
                text(title).size(theme::T_SMALL).style(theme::muted_style),
                icon::dot(theme::ACCENT2, 6.0),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
            text(value).size(theme::T_HEADING).font(theme::MONO),
            text(sub).size(theme::T_HINT).style(theme::faint_style),
        ]
        .spacing(4),
    )
    .style(theme::card_style)
    .padding(12)
    .width(Length::Fixed(196.0))
    .into()
}

pub(crate) fn hero_cards(state: &FlyStation) -> Element<'_, Message> {
    let card = hero_card;
    let battery_value = state
        .live_state
        .as_ref()
        .and_then(|l| l.battery)
        .map(|b| {
            if is_switch_pro(state) && b == 6 {
                crate::i18n::tr("зарядка", "charging").to_string()
            } else if is_switch_pro(state) {
                format!("{b}/5")
            } else {
                format!("{b}%")
            }
        })
        .unwrap_or_else(|| "—".into());
    let battery_sub = if is_xinput(state) {
        crate::i18n::tr(
            "в XInput-режиме не сообщается",
            "not reported in XInput mode",
        )
        .to_string()
    } else {
        state
            .device_info
            .as_ref()
            .map(|i| crate::tr_format!("код сенсора {}", "sensor code {}", i.battery))
            .unwrap_or_else(|| {
                crate::i18n::tr("процент из живого состояния", "percentage from live state").into()
            })
    };
    let connected = state
        .status
        .as_ref()
        .map(|s| s.device_connected)
        .unwrap_or(false);
    let fw_value = state
        .device_info
        .as_ref()
        .map(|i| format!("0x{:04X}", i.firmware))
        .unwrap_or_else(|| "—".into());
    let hz = state.status.as_ref().map(|s| s.frames_hz).unwrap_or(0);
    let lat_value = state
        .status
        .as_ref()
        .map(|s| crate::tr_format!("{} мс", "{} ms", s.latency_p50_us / 1000))
        .unwrap_or_else(|| "—".into());
    let lat_sub = state
        .status
        .as_ref()
        .map(|s| crate::tr_format!("p95 {} мс", "p95 {} ms", s.latency_p95_us / 1000))
        .unwrap_or_else(|| crate::i18n::tr("нет данных демона", "no daemon data").into());
    let kind_label = if is_xinput(state) {
        "XInput Controller"
    } else if is_switch_pro(state) {
        "Switch Pro Controller"
    } else if connected {
        connected_model_label(state)
    } else {
        "Vader 4 Pro"
    };
    if state.status.is_none() {
        // Onboarding: daemon unavailable / gamepad not connected.
        return container(
            column![
                text(crate::i18n::tr("Подключите геймпад", "Connect a gamepad")).size(theme::T_HERO),
                text(
                    crate::i18n::tr("USB-кабель, Bluetooth или 2.4G-донгл: после подключения устройство \
                     появится здесь, а демон подхватит его автоматически. \
                     Пока устройства нет — онбординг, правки профиля сохраняются локально.", "USB cable, Bluetooth, or a 2.4G dongle: once connected, the device will appear here and the daemon will pick it up automatically. Until then, this is onboarding and profile edits are saved locally.")
                )
                .size(13)
                .style(theme::muted_style),
                button(text(crate::i18n::tr("Обновить", "Refresh")).size(13))
                    .style(theme::primary_style)
                    .padding([6, 14])
                    .on_press(Message::Refresh),
            ]
            .spacing(8),
        )
        .style(theme::overlay_style)
        .padding(20)
        .width(Length::Fill)
        .into();
    }
    column![
        row![
            card(
                crate::i18n::tr("Батарея", "Battery"),
                battery_value,
                battery_sub
            ),
            card(
                crate::i18n::tr("Подключение", "Connection"),
                kind_label.to_string(),
                if connected {
                    crate::i18n::tr("подключено", "connected").to_string()
                } else {
                    crate::i18n::tr("не подключено", "not connected").into()
                },
            ),
            card(
                crate::i18n::tr("Прошивка", "Firmware"),
                fw_value,
                crate::i18n::tr(
                    "обновление — отдельной командой, IPC нет",
                    "updates use a separate command; no IPC"
                )
                .into()
            ),
            card(
                "Polling",
                format!("{hz} Hz"),
                if let Some(target) = state
                    .status
                    .as_ref()
                    .map(|s| s.polling_rate_hz)
                    .filter(|v| *v > 0)
                {
                    crate::tr_format!(
                        "цель {target} Гц (хост-опрос)",
                        "target {target} Hz (host polling)"
                    )
                } else {
                    crate::i18n::tr("авто · измерено демоном", "auto · measured by the daemon")
                        .into()
                },
            ),
            card("Latency", lat_value, lat_sub),
        ]
        .spacing(10)
        .wrap(),
        row![
            button(text(crate::i18n::tr("Калибровка", "Calibration")).size(theme::T_MEDIUM))
                .style(theme::secondary_style)
                .padding([7, 14])
                .on_press(Message::ActivateSection(NavSection::Sticks)),
            button(text(crate::i18n::tr("Тестер ввода", "Input tester")).size(theme::T_MEDIUM))
                .style(theme::secondary_style)
                .padding([7, 14])
                .on_press(Message::ActivateSection(NavSection::Tester)),
            button(text(crate::i18n::tr("Переподключить", "Reconnect")).size(theme::T_MEDIUM))
                .style(theme::ghost_style)
                .padding([7, 14])
                .on_press(Message::Refresh),
        ]
        .spacing(8),
    ]
    .spacing(10)
    .into()
}

/// "Device" screen: hero cards + live gamepad render.
/// Profile and layer information is intentionally absent here —
/// it lives on the "Profiles" screen and in the mapping editor.
pub(crate) fn overview_view(state: &FlyStation) -> Element<'_, Message> {
    let pressed = state
        .live_state
        .as_ref()
        .map(|s| s.buttons.clone())
        .unwrap_or_default();
    let xinput = is_xinput(state);
    let switch_pro = is_switch_pro(state);
    let sony = is_sony(state);
    let sony_edge = is_sony_edge(state);
    let pad_view = if xinput || switch_pro || (sony && !sony_edge) {
        PadView::Top
    } else {
        state.layout_view
    };
    let diagram = PadDiagram {
        pressed,
        selected: None,
        view: pad_view,
        mapped: Vec::new(),
        live: state.live_state.as_ref().map(PadLive::from_live),
        xinput,
        switch_pro,
        sony,
        sony_edge,
        has_cz: connected_v1_model(state)
            .map(|m| m.has_cz())
            .unwrap_or(true),
        badge_color: theme::ACCENT,
        interactive: false,
    };
    let pad_canvas: Element<'_, String> = canvas::Canvas::new(diagram)
        .width(Length::Fill)
        .height(Length::Fill)
        .into();
    let pad_canvas = pad_canvas.map(|name| Message::Layout(LayoutMessage::SelectButton(name)));
    let mut view_row = row![app_chip(
        crate::i18n::tr("Сверху", "Top").to_string(),
        pad_view == PadView::Top,
        Message::Layout(LayoutMessage::SetView(PadView::Top)),
    )]
    .spacing(6)
    .align_y(Alignment::Center);
    if !xinput && !switch_pro && !(sony && !sony_edge) {
        view_row = view_row.push(app_chip(
            crate::i18n::tr("Сзади (M1–M4)", "Back (M1–M4)").to_string(),
            pad_view == PadView::Back,
            Message::Layout(LayoutMessage::SetView(PadView::Back)),
        ));
    }
    view_row = view_row.push(help_tip(crate::i18n::tr("Нажатия и отклонение стиков — в реальном времени. Назначения кнопок — в разделе «Кнопки», профили и слои — в разделе «Профили».", "Button presses and stick deflection are live. Button assignments are in “Buttons”; profiles and layers are in “Profiles”.")));
    let pad_card = container(
        column![view_row.wrap(), pad_canvas,]
            .spacing(10)
            .align_x(Alignment::Center)
            .height(Length::Fill),
    )
    .style(theme::card_style)
    .padding(14)
    .width(Length::Fill)
    .height(Length::Fill);
    column![hero_cards(state), pad_card]
        .spacing(10)
        .height(Length::Fill)
        .into()
}
