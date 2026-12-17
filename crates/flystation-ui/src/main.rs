//! FlyStation UI built on iced.
//!
//! Elm architecture (Model–Message–Update–View). The entry point only
//! assembles the application; state, pages and IPC live in the
//! app, pages and ipc_client modules. The daemon is the sole owner of the device
//! and profiles, the UI is a thin IPC client.

// Windows: GUI subsystem — no console window when launched from Explorer,
// the Start menu or the installer autostart. The daemon is already spawned
// with CREATE_NO_WINDOW (daemon_launch.rs); the CLI stays a console app.
// Regression guard: packaging/windows/smoke-test.ps1 checks the PE subsystem.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod adapter;
mod app;
#[cfg(any(unix, windows))]
mod daemon_launch;
#[cfg(not(any(unix, windows)))]
mod daemon_launch {
    //! Stub for unported OSes (audit 2026-12-10, stage 6): Linux and Windows
    //! have real detached daemon launch; other OSes are not ported yet.
    pub async fn ensure_daemon() -> Result<bool, String> {
        Err("автономно на этой ОС не поддерживается: демон портирован на Linux и Windows".into())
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
    //! Non-Linux stub (audit 2026-12-10, stage 6): service management is a
    //! systemd user unit, which does not exist on Windows (Phase 9: Windows service/Run key).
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
    // W0 smoke test (Windows port): construct the app state and render one
    // view frame without a window/GPU context. Verifies the UI wiring on a
    // new OS headlessly (CI); run with FLYSTATION_UI_MOCK=1 for the mock backend.
    if std::env::args().nth(1).as_deref() == Some("--smoke") {
        let state = app::FlyStation::default();
        let _ = app::view(&state);
        let _ = app::theme(&state);
        println!("flystation-ui smoke OK (state + view constructed)");
        return Ok(());
    }
    // Render on the same GPU as the compositor. iced_wgpu without antialiasing
    // requests LowPower: on dual-GPU (RX 6800 + integrated 610M, monitor
    // on the discrete card) this picks the integrated GPU — every frame is copied between
    // GPUs, and window resize on Wayland becomes sluggish. The env is read
    // by wgpu/iced_wgpu when the compositor is created; we do not overwrite
    // user-provided values. Set before starting the runtime (threads are not
    // created yet).
    if std::env::var_os("WGPU_POWER_PREF").is_none() {
        std::env::set_var("WGPU_POWER_PREF", "high");
    }
    if std::env::var_os("ICED_PRESENT_MODE").is_none() {
        std::env::set_var("ICED_PRESENT_MODE", default_present_mode());
    }
    // Window per the redesign mockup: starts at 1440×900, minimum 1024×720.
    // Inter/JetBrains Mono fonts are embedded in the binary (assets/fonts, OFL).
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

/// Default iced present mode. `vsync` maps to wgpu AutoVsync, which picks a
/// supported vsync mode (Mailbox where available, Fifo otherwise). A hard
/// `mailbox` panics on GPUs/drivers that don't support it (e.g. some Windows
/// setups expose only Immediate/Fifo/FifoRelaxed) — regression from live W3.
fn default_present_mode() -> &'static str {
    "vsync"
}

#[cfg(test)]
mod tests {
    use super::default_present_mode;

    #[test]
    fn default_present_mode_is_not_hard_mailbox() {
        // Mailbox is unsupported on some Windows GPUs and panics in
        // Surface::configure; AutoVsync ("vsync") falls back to Fifo.
        assert_eq!(default_present_mode(), "vsync");
        assert_ne!(default_present_mode(), "mailbox");
    }
}
