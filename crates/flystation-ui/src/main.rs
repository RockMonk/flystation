//! FlyStation UI на iced.
//!
//! Elm-архитектура (Model–Message–Update–View). Точка входа только
//! собирает приложение; состояние, страницы и IPC живут в модулях
//! app, pages и ipc_client. Демон — единственный владелец устройства
//! и профилей, UI — тонкий IPC-клиент.

mod app;
mod daemon_launch;
mod draft;
mod ipc_client;
mod keymap;
mod macro_recorder;
mod pages;
mod service;
mod theme;
mod widgets;

fn main() -> iced::Result {
    iced::application("FlyStation", app::update, app::view)
        .subscription(app::subscription)
        .theme(app::theme)
        .window_size(iced::Size::new(1280.0, 820.0))
        .run()
}
