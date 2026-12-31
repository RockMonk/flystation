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
        Err(crate::i18n::tr("автономно на этой ОС не поддерживается: демон портирован на Linux и Windows", "standalone mode is not supported on this OS: the daemon is ported to Linux and Windows").into())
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
mod single_instance;
#[cfg(not(target_os = "linux"))]
mod service {
    //! Non-Linux daemon control (audit 2026-12-18, P2-7): there is no
    //! systemd unit here — the daemon is a detached process launched by
    //! the UI (daemon_launch). Stop sends Request::Shutdown over IPC: a
    //! graceful exit that restores HidHide visibility and releases the
    //! virtual pads/motors (a Task Manager kill would leave leftovers).
    //! Install/remove stay Linux-only; Windows autostart is the installer
    //! Run key.

    fn install_msg() -> String {
        crate::i18n::tr("установка сервиса доступна только на Linux (systemd); на Windows автозапуск задаёт инсталлятор", "service installation is available only on Linux (systemd); on Windows, autostart is set by the installer").into()
    }

    pub fn is_installed() -> bool {
        false
    }

    pub async fn install() -> Result<String, String> {
        Err(install_msg())
    }

    pub async fn remove() -> Result<String, String> {
        Err(install_msg())
    }

    pub async fn start() -> Result<String, String> {
        crate::daemon_launch::ensure_daemon().await?;
        Ok(crate::i18n::tr("демон запущен", "daemon started").into())
    }

    pub async fn stop() -> Result<String, String> {
        use std::time::Duration;
        // Graceful shutdown over IPC, then wait for the daemon to exit.
        let resp = tokio::task::spawn_blocking(|| {
            flystation_ipc::request(&flystation_ipc::Request::Shutdown, Duration::from_secs(2))
        })
        .await
        .map_err(|e| crate::tr_format!("задача прервана: {e}", "task interrupted: {e}"))?
        .map_err(|e| {
            crate::tr_format!(
                "не удалось отправить Shutdown: {e}",
                "could not send Shutdown: {e}"
            )
        })?;
        if !resp.ok {
            return Err(resp.error.unwrap_or_else(|| {
                crate::i18n::tr("демон отклонил Shutdown", "the daemon rejected Shutdown").into()
            }));
        }
        for _ in 0..25 {
            let alive = tokio::task::spawn_blocking(flystation_ipc::daemon_available)
                .await
                .unwrap_or(false);
            if !alive {
                return Ok(crate::i18n::tr("демон остановлен", "daemon stopped").into());
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        Err(crate::i18n::tr(
            "демон подтвердил Shutdown, но не остановился за 5 с",
            "the daemon confirmed Shutdown but did not stop within 5 s",
        )
        .into())
    }
}
mod theme;
mod tray;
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
    // Single instance: a second launch from the application menu signals the
    // running window to show/focus and exits immediately. Mock mode stays
    // independent for headless dev runs.
    let _single_instance = if std::env::var_os("FLYSTATION_UI_MOCK").is_some() {
        None
    } else {
        match single_instance::claim() {
            Ok(single_instance::Claim::Primary(primary)) => Some(primary),
            Ok(single_instance::Claim::Secondary) => return Ok(()),
            Err(e) => {
                // Graceful fallback: an unexpected lock/socket failure must
                // not make the application impossible to start.
                eprintln!("flystation-ui: single-instance guard disabled: {e}");
                None
            }
        }
    };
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
    // System tray (owner request 2026-12-21): created before the window so
    // the boot state knows whether close-to-tray is active. Mock/smoke stays
    // headless (init is gated inside). Failure = graceful fallback: the app
    // works exactly as before, the close button exits.
    // Settings load before the tray and window: the saved language applies
    // to the tray menu and the very first frame.
    let app_settings = app::load_app_settings();
    i18n::set_current(app_settings.lang);
    let tray_active = tray::init(app_settings.lang);
    // Daemon mode (owner fix 2026-12-22): the app must survive closing the
    // last window — close-to-tray really closes the window and «Показать
    // FlyStation» opens a fresh one. Mode::Hidden is not an option: winit's
    // set_visible is a no-op on Wayland, so the close button did nothing.
    // iced::daemon keeps running with zero windows; the main window is opened
    // by the boot task with the shared settings (app::main_window_settings).
    // Inter/JetBrains Mono fonts are embedded in the binary (assets/fonts, OFL).
    iced::daemon("FlyStation", app::update, daemon_view)
        .subscription(app::subscription)
        .theme(|state, _window| app::theme(state))
        .default_font(theme::UI_FONT)
        .font(include_bytes!("../assets/fonts/Inter.ttf").as_slice())
        .font(include_bytes!("../assets/fonts/JetBrainsMono.ttf").as_slice())
        .run_with(move || {
            let mut state = app::with_loaded_app_settings(app::FlyStation::default(), app_settings);
            state.tray_active = tray_active;
            let (_id, open) = iced::window::open(app::main_window_settings());
            (state, open.discard())
        })
}

/// Daemon view adapter: `iced::daemon` passes the window Id; FlyStation
/// renders the same UI in any window. A named fn (not a closure) so the
/// view lifetime generalizes over `for<'a>` as the daemon View trait needs.
fn daemon_view(
    state: &app::FlyStation,
    _window: iced::window::Id,
) -> iced::Element<'_, app::Message> {
    app::view(state)
}

/// Default iced present mode.
///
/// On Linux (Wayland/X11) use `mailbox`: with `vsync` (Fifo) frames queue up
/// while the window is being resized by dragging its edge, so the window
/// visibly lags behind the cursor. Mailbox drops stale frames and always
/// presents the newest one, so the window tracks the cursor. Mailbox is
/// supported by RADV/NVIDIA on Linux; a hard `mailbox` panics on GPUs/
/// drivers that don't support it (e.g. some Windows setups expose only
/// Immediate/Fifo/FifoRelaxed) — regression from live W3 — so non-Linux
/// keeps `vsync` (wgpu AutoVsync, which picks a supported mode).
fn default_present_mode() -> &'static str {
    if cfg!(target_os = "linux") {
        "mailbox"
    } else {
        "vsync"
    }
}

#[cfg(test)]
mod tests {
    use super::default_present_mode;

    #[test]
    fn default_present_mode_is_not_hard_mailbox_off_linux() {
        // Mailbox is unsupported on some Windows GPUs and panics in
        // Surface::configure; AutoVsync ("vsync") falls back to Fifo.
        // Linux (Wayland/X11) uses mailbox so resize drags track the
        // cursor instead of queueing frames behind vsync.
        if cfg!(target_os = "linux") {
            assert_eq!(default_present_mode(), "mailbox");
        } else {
            assert_eq!(default_present_mode(), "vsync");
            assert_ne!(default_present_mode(), "mailbox");
        }
    }
}
