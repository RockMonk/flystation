//! FlyStation UI на iced.
//!
//! Elm-архитектура (Model–Message–Update–View). Точка входа только
//! собирает приложение; состояние, страницы и IPC живут в модулях
//! app, pages и ipc_client. Демон — единственный владелец устройства
//! и профилей, UI — тонкий IPC-клиент.

mod adapter;
mod app;
#[cfg(unix)]
mod daemon_launch;
#[cfg(not(unix))]
mod daemon_launch {
    //! Заглушка не-unix (аудит 2026-12-10, этап 6): detached-запуск демона
    //! через process-group/exec-bit — unix-примитивы; автономно на Windows
    //! FlyStation пока не поддерживается (Фаза 9).
    pub async fn ensure_daemon() -> Result<bool, String> {
        Err(
            "автономно на Windows не поддерживается: демон запускается только на Linux (Фаза 9)"
                .into(),
        )
    }
}
mod draft;
mod i18n;
mod ipc_client;
mod keymap;
mod macro_recorder;
mod number_edit;
mod pages;
#[cfg(target_os = "linux")]
mod service;
#[cfg(not(target_os = "linux"))]
mod service {
    //! Заглушка не-Linux (аудит 2026-12-10, этап 6): управление сервисом —
    //! systemd user unit, на Windows его нет (Фаза 9: Windows service/Run key).
    const MSG: &str = "управление сервисом доступно только на Linux (systemd); на Windows — Фаза 9";

    pub fn is_installed() -> bool {
        false
    }

    pub async fn install() -> Result<String, String> {
        Err(MSG.into())
    }

    pub async fn remove() -> Result<String, String> {
        Err(MSG.into())
    }

    pub async fn start() -> Result<String, String> {
        Err(MSG.into())
    }

    pub async fn stop() -> Result<String, String> {
        Err(MSG.into())
    }
}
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
    // Окно по макету редизайна: старт 1440×900, минимум 1024×720.
    // Шрифты Inter/JetBrains Mono встроены в бинарь (assets/fonts, OFL).
    iced::application("FlyStation", app::update, app::view)
        .subscription(app::subscription)
        .theme(app::theme)
        .default_font(theme::UI_FONT)
        .font(include_bytes!("../assets/fonts/Inter.ttf").as_slice())
        .font(include_bytes!("../assets/fonts/JetBrainsMono.ttf").as_slice())
        .window(iced::window::Settings {
            size: iced::Size::new(1440.0, 900.0),
            min_size: Some(iced::Size::new(1024.0, 720.0)),
            ..iced::window::Settings::default()
        })
        .run()
}
