//! Раздел «Обзор» (UI 2.0): дашборд — состояние демона и
//! устройства, активный профиль, живой ввод. Только чтение.

use crate::app::Message;
use crate::theme;
use flystation_ipc::{DaemonStatus, DeviceInfo, LiveState};
use iced::widget::{button, column, container, row, text};
use iced::{Element, Length};

fn card<'a>(title: &'static str, body: Vec<Element<'a, Message>>) -> Element<'a, Message> {
    let mut col = column![text(title).size(15)].spacing(6);
    for el in body {
        col = col.push(el);
    }
    container(col)
        .style(theme::card_style)
        .padding(16)
        .width(Length::Fill)
        .into()
}

fn line<'a>(s: String) -> Element<'a, Message> {
    text(s).size(13).into()
}

fn muted<'a>(s: String) -> Element<'a, Message> {
    text(s).size(13).style(theme::muted_style).into()
}

pub fn view<'a>(
    status: Option<&'a DaemonStatus>,
    error: Option<&'a str>,
    profile_name: Option<&'a str>,
    device_info: Option<&'a DeviceInfo>,
    live_state: Option<&'a LiveState>,
    live_error: Option<&'a str>,
) -> Element<'a, Message> {
    let mut daemon_body: Vec<Element<'a, Message>> = Vec::new();
    match status {
        Some(s) => {
            daemon_body.push(line(format!(
                "демон работает · pid {} · uptime {} с",
                s.pid,
                s.uptime_ms / 1000
            )));
            daemon_body.push(line(format!(
                "устройство: {} · {}",
                if s.device_connected {
                    "подключено"
                } else {
                    "нет"
                },
                s.device_path.as_deref().unwrap_or("-")
            )));
            daemon_body.push(muted(format!(
                "{} Гц · латентность p50 {} мкс · p95 {} мкс · max {} мкс",
                s.frames_hz, s.latency_p50_us, s.latency_p95_us, s.latency_max_us
            )));
        }
        None => {
            daemon_body.push(
                text(error.unwrap_or("демон недоступен — запустите flystationd"))
                    .size(13)
                    .style(theme::danger_style)
                    .into(),
            );
        }
    }
    daemon_body.push(line(format!(
        "активный профиль: {}",
        profile_name.unwrap_or("не применён (passthrough)")
    )));

    let mut device_body: Vec<Element<'a, Message>> = Vec::new();
    match device_info {
        Some(info) => {
            device_body.push(line("Vader 4 Pro".to_string()));
            device_body.push(muted(format!(
                "тип {} · прошивка 0x{:04X} · батарея {} · подключение {}",
                info.device_type, info.firmware, info.battery, info.connection
            )));
        }
        None => device_body.push(muted("информация об устройстве недоступна".to_string())),
    }

    let mut live_body: Vec<Element<'a, Message>> = Vec::new();
    match live_state {
        Some(live) => {
            let buttons = if live.buttons.is_empty() {
                "—".to_string()
            } else {
                live.buttons.join(", ")
            };
            live_body.push(line(format!("кнопки: {buttons} · hat: {}", live.hat)));
            live_body.push(line(format!(
                "стики: ({}, {}) · ({}, {}) · триггеры: LT {} · RT {}",
                live.lx, live.ly, live.rx, live.ry, live.lt, live.rt
            )));
            live_body.push(muted(format!(
                "gyro: [{:.1}, {:.1}, {:.1}] °/с · активный слой: {}",
                live.gyro[0], live.gyro[1], live.gyro[2], live.active_layer
            )));
        }
        None => live_body.push(muted(
            live_error
                .unwrap_or("живое состояние недоступно — устройство не подключено")
                .to_string(),
        )),
    }

    column![
        row![
            card("Демон и профиль", daemon_body),
            card("Устройство", device_body),
        ]
        .spacing(12),
        card("Живой ввод", live_body),
        row![button(text("Обновить").size(13))
            .style(theme::secondary_style)
            .padding([5, 12])
            .on_press(Message::Refresh)]
        .spacing(8),
    ]
    .spacing(12)
    .into()
}
