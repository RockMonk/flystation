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
mod number_edit;
mod pages;
mod service;
mod theme;
mod widgets;

fn main() -> iced::Result {
    // Рендер на той же GPU, что и композитор. iced_wgpu без antialiasing
    // запрашивает LowPower: на dual-GPU (RX 6800 + встройка 610M, монитор
    // на дискретной) это выбирает встройку — каждый кадр копируется между
    // GPU, ресайз окна на Wayland тормозит. Mailbox вместо Fifo: кадры не
    // блокируются на vblank при синхронном Wayland-ресайзе. Env читается
    // wgpu/iced_wgpu при создании композитора; пользовательские значения
    // не перезаписываем. Выставлять до запуска рантайма (потоки ещё не
    // созданы).
    if std::env::var_os("WGPU_POWER_PREF").is_none() {
        std::env::set_var("WGPU_POWER_PREF", "high");
    }
    if std::env::var_os("ICED_PRESENT_MODE").is_none() {
        std::env::set_var("ICED_PRESENT_MODE", "mailbox");
    }
    // Минимальный размер окна: сайдбар 212 + отступы/зазоры ~130 +
    // паддинг карточек 56 + пад ≥280 + инспектор ≥250 ≈ 930 по ширине;
    // шапка + статус + слои + чипы + пад ≥180 ≈ 520 по высоте. Берём
    // 980×560 — окно нельзя сжать в полоску, где ничего не видно.
    iced::application("FlyStation", app::update, app::view)
        .subscription(app::subscription)
        .theme(app::theme)
        .window(iced::window::Settings {
            size: iced::Size::new(1280.0, 820.0),
            min_size: Some(iced::Size::new(980.0, 560.0)),
            ..iced::window::Settings::default()
        })
        .run()
}
