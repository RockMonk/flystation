//! System tray message handling (owner request 2026-12-21, fix 2026-12-22):
//! close-to-tray, show/restore, and «Выход» — a graceful daemon stop (the
//! Settings "stop" path) followed by the UI exit.
//!
//! Close-to-tray really CLOSES the window and Show opens a fresh one: the app
//! runs as an iced daemon, which survives zero windows. Hiding via
//! `Mode::Hidden` is impossible on Wayland (winit's `set_visible` is a no-op
//! there — the close button silently did nothing, owner report 2026-12-22).

use super::*;

pub(crate) fn update_tray(state: &mut FlyStation, msg: Message) -> Task<Message> {
    match msg {
        Message::WindowCloseRequested(id) => {
            if state.tray_active {
                // Close-to-tray: close the window; the daemon-mode app keeps
                // running (tray subscription, timers, IPC polling intact).
                iced::window::close(id)
            } else {
                // No tray (unsupported shell / creation failed): the close
                // button exits exactly as before the feature existed.
                iced::exit()
            }
        }
        Message::TrayShow => iced::window::get_latest().map(Message::TrayShowReady),
        Message::TrayShowReady(Some(id)) => Task::batch([
            iced::window::change_mode(id, iced::window::Mode::Windowed),
            iced::window::gain_focus(id),
        ]),
        // No window open (closed to tray): recreate it with the boot settings.
        Message::TrayShowReady(None) => {
            let (_id, open) = iced::window::open(main_window_settings());
            open.discard()
        }
        Message::TrayExit => {
            crate::tray::request_stop();
            // Graceful daemon stop, then exit even if the daemon is absent
            // or fails to stop — the UI must not hang on the way out.
            Task::perform(
                async {
                    let _ = crate::service::stop().await;
                },
                |_| Message::TrayExitReady,
            )
        }
        Message::TrayExitReady => iced::exit(),
        _ => Task::none(),
    }
}
