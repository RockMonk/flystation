//! FlyStation UI на iced (каркас).
//!
//! Elm-архитектура (Model–Message–Update–View). IPC-клиент к демону — Фаза 6.

use iced::widget::text;
use iced::{Element, Task};

fn main() -> iced::Result {
    iced::application("FlyStation", update, view).run()
}

#[derive(Default)]
struct FlyStation;

#[derive(Debug, Clone)]
enum Message {}

fn update(_state: &mut FlyStation, _message: Message) -> Task<Message> {
    Task::none()
}

fn view(_state: &FlyStation) -> Element<'_, Message> {
    text("FlyStation — каркас UI (iced)").size(24).into()
}
