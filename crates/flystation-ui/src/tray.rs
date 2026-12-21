//! System tray icon (owner request 2026-12-21): right-click menu
//! «Показать FlyStation» / «Выход»; the window close button closes the window
//! while the tray stays alive (exit only via the menu). The app runs as an
//! iced daemon so it survives zero windows; Show recreates the window
//! (hiding is impossible on Wayland — winit's set_visible is a no-op there).
//!
//! Backend: `tray-icon` with the **ksni** feature on Linux — a pure-Rust
//! StatusNotifierItem over D-Bus (no GTK/libappindicator host libraries;
//! works on KDE Plasma, waybar and other SNI shells; GNOME needs the
//! AppIndicator extension). Windows uses the native Shell_NotifyIcon.
//! The icon lives on a dedicated thread: Windows requires a Win32 message
//! loop on the creating thread; on Linux ksni runs its own D-Bus service
//! thread and we only keep the icon alive. Menu/click events go through
//! the global `muda`/`tray-icon` receivers, polled by an iced subscription.
//!
//! Graceful fallback: if the tray cannot be created (no SNI shell, missing
//! D-Bus, headless), `init` returns false and the app behaves exactly as
//! before (the close button exits). Mock/smoke mode never creates a tray.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use iced::futures::SinkExt;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

/// A command from the tray to the application.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    /// Show/restore the main window.
    Show,
    /// Exit: graceful daemon stop, then UI exit.
    Exit,
}

static STOP: AtomicBool = AtomicBool::new(false);

/// Menu id → command (pure, unit-tested).
pub fn command_for_menu_id(id: &str) -> Option<TrayCommand> {
    match id {
        "show" => Some(TrayCommand::Show),
        "exit" => Some(TrayCommand::Exit),
        _ => None,
    }
}

/// The embedded application icon decoded to RGBA (pure decode, testable
/// headlessly). Same artwork as the AppImage/desktop entry.
fn load_icon() -> Result<tray_icon::Icon, String> {
    let img = image::load_from_memory(include_bytes!("../../../packaging/flystation-128.png"))
        .map_err(|e| format!("разбор иконки трея: {e}"))?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    tray_icon::Icon::from_rgba(rgba.into_raw(), w, h).map_err(|e| format!("иконка трея: {e}"))
}

/// Create the tray on a dedicated thread; true when the icon is live.
/// Blocks up to 3 s for the creation result (tray creation is normally
/// instantaneous). Skipped in mock mode (headless dev/tests).
pub fn init() -> bool {
    init_gated(std::env::var_os("FLYSTATION_UI_MOCK").is_some())
}

fn init_gated(mock: bool) -> bool {
    if mock {
        return false;
    }
    let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
    let spawned = std::thread::Builder::new()
        .name("flystation-tray".into())
        .spawn(move || tray_thread(ready_tx));
    match spawned {
        Ok(_) => matches!(ready_rx.recv_timeout(Duration::from_secs(3)), Ok(Ok(()))),
        Err(_) => false,
    }
}

/// Ask the tray thread to stop (called on app exit). The icon is dropped
/// on its own thread — a Windows requirement.
pub fn request_stop() {
    STOP.store(true, Ordering::Relaxed);
}

fn tray_thread(ready: mpsc::Sender<Result<(), String>>) {
    let built = (|| -> Result<TrayIcon, String> {
        let icon = load_icon()?;
        let menu = Menu::new();
        let show = MenuItem::with_id("show", "Показать FlyStation", true, None);
        let exit = MenuItem::with_id("exit", "Выход", true, None);
        menu.append_items(&[&show, &PredefinedMenuItem::separator(), &exit])
            .map_err(|e| format!("меню трея: {e}"))?;
        TrayIconBuilder::new()
            .with_icon(icon)
            .with_tooltip("FlyStation")
            .with_menu(Box::new(menu))
            // Left click restores the window (a Click event), the menu is
            // right-click only — the owner's requested interaction.
            .with_menu_on_left_click(false)
            .build()
            .map_err(|e| format!("трей недоступен: {e}"))
    })();
    let tray = match built {
        Ok(tray) => {
            let _ = ready.send(Ok(()));
            tray
        }
        Err(e) => {
            // Graceful fallback: no tray, the app works as before.
            let _ = ready.send(Err(e));
            return;
        }
    };
    run_loop();
    drop(tray);
}

/// Windows: the tray window needs a message pump on its creating thread.
#[cfg(windows)]
fn run_loop() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE,
    };
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    while !STOP.load(Ordering::Relaxed) {
        while unsafe { PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) } != 0 {
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Linux/other: ksni runs its own D-Bus service thread; this loop only
/// keeps the icon alive until the app asks to stop.
#[cfg(not(windows))]
fn run_loop() {
    while !STOP.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Poll the global menu/tray event receivers (10 Hz — menu responsiveness
/// is fine at 100 ms) and forward commands to the iced application.
pub fn subscription() -> iced::Subscription<TrayCommand> {
    iced::Subscription::run(tray_stream)
}

fn tray_stream() -> impl iced::futures::Stream<Item = TrayCommand> {
    iced::stream::channel(16, |mut sender| async move {
        loop {
            while let Ok(ev) = MenuEvent::receiver().try_recv() {
                if let Some(cmd) = command_for_menu_id(ev.id().0.as_str()) {
                    if sender.send(cmd).await.is_err() {
                        return; // application gone
                    }
                }
            }
            while let Ok(ev) = TrayIconEvent::receiver().try_recv() {
                if matches!(
                    ev,
                    TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    }
                ) && sender.send(TrayCommand::Show).await.is_err()
                {
                    return;
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_ids_map_to_commands() {
        assert_eq!(command_for_menu_id("show"), Some(TrayCommand::Show));
        assert_eq!(command_for_menu_id("exit"), Some(TrayCommand::Exit));
        assert_eq!(command_for_menu_id("other"), None);
        assert_eq!(command_for_menu_id(""), None);
    }

    #[test]
    fn embedded_icon_decodes_to_rgba() {
        let icon = load_icon().expect("иконка должна декодироваться");
        // tray-icon does not expose dimensions; a successful build from the
        // 128×128 PNG is the contract (non-empty RGBA buffer).
        let _ = icon;
        let img = image::load_from_memory(include_bytes!("../../../packaging/flystation-128.png"))
            .unwrap();
        assert_eq!((img.width(), img.height()), (128, 128));
    }

    #[test]
    fn mock_mode_never_creates_a_tray() {
        // The smoke/dev mock must stay headless: the gate short-circuits
        // before any thread/native call (no env mutation — adapter tests
        // read the same variable in parallel).
        assert!(!init_gated(true));
    }
}
