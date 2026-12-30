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
use std::sync::Mutex;
use std::time::Duration;

use crate::i18n::Lang;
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

/// Language updates for the tray thread, which owns the menu.
static LANGUAGE_TX: Mutex<Option<mpsc::Sender<Lang>>> = Mutex::new(None);

fn menu_labels(lang: Lang) -> (&'static str, &'static str) {
    match lang {
        Lang::Ru => ("Показать FlyStation", "Выход"),
        Lang::En => ("Show FlyStation", "Exit"),
    }
}

fn build_menu(lang: Lang) -> Result<Menu, String> {
    let (show_label, exit_label) = menu_labels(lang);
    let menu = Menu::new();
    let show = MenuItem::with_id("show", show_label, true, None);
    let exit = MenuItem::with_id("exit", exit_label, true, None);
    menu.append_items(&[&show, &PredefinedMenuItem::separator(), &exit])
        .map_err(|e| crate::tr_format!("меню трея: {e}", "tray menu: {e}"))?;
    Ok(menu)
}

/// Switch the tray menu language. The tray thread rebuilds the menu, so
/// the change also reaches the ksni snapshot used on Linux.
pub fn set_language(lang: Lang) {
    if let Ok(slot) = LANGUAGE_TX.lock() {
        if let Some(tx) = slot.as_ref() {
            let _ = tx.send(lang);
        }
    }
}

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
        .map_err(|e| crate::tr_format!("разбор иконки трея: {e}", "tray icon parsing: {e}"))?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    tray_icon::Icon::from_rgba(rgba.into_raw(), w, h)
        .map_err(|e| crate::tr_format!("иконка трея: {e}", "tray icon: {e}"))
}

/// Create the tray on a dedicated thread; true when the icon is live.
/// Blocks up to 3 s for the creation result (tray creation is normally
/// instantaneous). Skipped in mock mode (headless dev/tests).
pub fn init(lang: Lang) -> bool {
    init_gated(std::env::var_os("FLYSTATION_UI_MOCK").is_some(), lang)
}

fn init_gated(mock: bool, lang: Lang) -> bool {
    if mock {
        return false;
    }
    let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
    let (language_tx, language_rx) = mpsc::channel::<Lang>();
    if let Ok(mut slot) = LANGUAGE_TX.lock() {
        *slot = Some(language_tx);
    }
    let spawned = std::thread::Builder::new()
        .name("flystation-tray".into())
        .spawn(move || tray_thread(ready_tx, lang, language_rx));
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

fn tray_thread(
    ready: mpsc::Sender<Result<(), String>>,
    lang: Lang,
    language_rx: mpsc::Receiver<Lang>,
) {
    let built = (|| -> Result<TrayIcon, String> {
        let icon = load_icon()?;
        let menu = build_menu(lang)?;
        TrayIconBuilder::new()
            .with_icon(icon)
            .with_tooltip("FlyStation")
            .with_menu(Box::new(menu))
            // Left click restores the window (a Click event), the menu is
            // right-click only — the owner's requested interaction.
            .with_menu_on_left_click(false)
            .build()
            .map_err(|e| crate::tr_format!("трей недоступен: {e}", "tray unavailable: {e}"))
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
    run_loop(&tray, &language_rx);
    drop(tray);
}

fn apply_language(tray: &TrayIcon, lang: Lang) {
    if let Ok(menu) = build_menu(lang) {
        tray.set_menu(Some(Box::new(menu)));
    }
}

/// Windows: the tray window needs a message pump on its creating thread.
#[cfg(windows)]
fn run_loop(tray: &TrayIcon, language_rx: &mpsc::Receiver<Lang>) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE,
    };
    // SAFETY: `MSG` is plain-old-data; zeroed is the documented
    // initial state before `PeekMessageW` fills it.
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    while !STOP.load(Ordering::Relaxed) {
        // SAFETY: `msg` is a valid, writable `MSG`; null window/filter
        // means all messages for this thread.
        while unsafe { PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) } != 0 {
            // SAFETY: `msg` was just filled by `PeekMessageW`.
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        while let Ok(lang) = language_rx.try_recv() {
            apply_language(tray, lang);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Linux/other: ksni runs its own D-Bus service thread; this loop only
/// keeps the icon alive until the app asks to stop.
#[cfg(not(windows))]
fn run_loop(tray: &TrayIcon, language_rx: &mpsc::Receiver<Lang>) {
    while !STOP.load(Ordering::Relaxed) {
        match language_rx.recv_timeout(Duration::from_millis(100)) {
            Ok(lang) => apply_language(tray, lang),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                std::thread::sleep(Duration::from_millis(100));
            }
        }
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
        assert!(!init_gated(true, Lang::Ru));
    }

    #[test]
    fn menu_labels_follow_language() {
        assert_eq!(menu_labels(Lang::Ru), ("Показать FlyStation", "Выход"));
        assert_eq!(menu_labels(Lang::En), ("Show FlyStation", "Exit"));
    }
}
