//! Страница «Обзор»: статус демона и устройства, информация об
//! устройстве и последнее живое состояние пада. Только чтение.

use crate::app::Message;
use flystation_ipc::{DaemonStatus, DeviceInfo, LiveState};
use iced::widget::{button, column, text};
use iced::Element;

pub fn view<'a>(
    status: Option<&'a DaemonStatus>,
    error: Option<&'a str>,
    profile_name: Option<&'a str>,
    device_info: Option<&'a DeviceInfo>,
    live_state: Option<&'a LiveState>,
    live_error: Option<&'a str>,
) -> Element<'a, Message> {
    let mut col = column![text("Обзор").size(20)].spacing(8);
    match status {
        Some(s) => {
            col = col
                .push(text(format!(
                    "демон pid={} uptime={} мс",
                    s.pid, s.uptime_ms
                )))
                .push(text(format!(
                    "устройство: {} [{}]",
                    if s.device_connected {
                        "подключено"
                    } else {
                        "нет"
                    },
                    s.device_path.as_deref().unwrap_or("-")
                )))
                .push(text(format!(
                    "кадры={} Гц  p50={} мкс  p95={} мкс  max={} мкс",
                    s.frames_hz, s.latency_p50_us, s.latency_p95_us, s.latency_max_us
                )));
        }
        None => {
            col = col.push(text(
                error.unwrap_or("демон недоступен — запустите flystationd"),
            ));
        }
    }
    col = col.push(text(format!(
        "активный профиль: {}",
        profile_name.unwrap_or("не применён (passthrough)")
    )));
    if let Some(info) = device_info {
        col = col.push(text(format!(
            "устройство: тип={} прошивка={} код батареи={} подключение={}",
            info.device_type, info.firmware, info.battery, info.connection
        )));
    }
    col = col.push(text("Живой ввод").size(16));
    match live_state {
        Some(live) => {
            let buttons = if live.buttons.is_empty() {
                "—".to_string()
            } else {
                live.buttons.join(", ")
            };
            col = col
                .push(text(format!("кнопки: {buttons}  hat: {}", live.hat)))
                .push(text(format!(
                    "левый стик: ({}, {})  правый стик: ({}, {})",
                    live.lx, live.ly, live.rx, live.ry
                )))
                .push(text(format!("триггеры: LT={} RT={}", live.lt, live.rt)))
                .push(text(format!(
                    "gyro: [{:.1}, {:.1}, {:.1}] °/с  активный слой: {}",
                    live.gyro[0], live.gyro[1], live.gyro[2], live.active_layer
                )));
        }
        None => {
            col = col.push(text(
                live_error.unwrap_or("живое состояние недоступно — устройство не подключено"),
            ));
        }
    }
    col.push(button("Обновить").on_press(Message::Refresh))
        .into()
}
