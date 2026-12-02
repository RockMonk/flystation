//! FlyStation UI на iced.
//!
//! Elm-архитектура (Model–Message–Update–View). Статус демона берётся
//! через IPC (flystation-ipc) раз в секунду и по кнопке «Обновить».

use flystation_ipc::{DaemonStatus, Request};
use iced::widget::{button, column, text};
use iced::{Element, Subscription, Task};
use std::time::Duration;

fn main() -> iced::Result {
    iced::application("FlyStation", update, view)
        .subscription(subscription)
        .run()
}

#[derive(Default)]
struct FlyStation {
    status: Option<DaemonStatus>,
    error: Option<String>,
}

#[derive(Debug, Clone)]
enum Message {
    Tick,
    Refresh,
}

fn subscription(_state: &FlyStation) -> Subscription<Message> {
    iced::time::every(Duration::from_secs(1)).map(|_| Message::Tick)
}

fn update(state: &mut FlyStation, message: Message) -> Task<Message> {
    match message {
        Message::Tick | Message::Refresh => {
            match flystation_ipc::request(&Request::Status, Duration::from_millis(500)) {
                Ok(resp) if resp.ok => {
                    state.status = resp.status;
                    state.error = None;
                }
                Ok(resp) => {
                    state.status = None;
                    state.error = resp
                        .error
                        .or_else(|| Some("демон ответил ошибкой".to_string()));
                }
                Err(e) => {
                    state.status = None;
                    state.error = Some(format!("демон недоступен: {e}"));
                }
            }
            Task::none()
        }
    }
}

fn view(state: &FlyStation) -> Element<'_, Message> {
    let mut col = column![text("FlyStation").size(24)];
    match &state.status {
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
            col = col.push(text(state.error.clone().unwrap_or_else(|| {
                "демон недоступен — запустите flystationd".to_string()
            })));
        }
    }
    col.push(button("Обновить").on_press(Message::Refresh))
        .into()
}
