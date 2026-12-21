//! System tray message handling (owner request 2026-12-21): close-to-tray,
//! show/restore, and «Выход» — a graceful daemon stop (the Settings "stop"
//! path) followed by the UI exit.

use super::*;

pub(crate) fn update_tray(state: &mut FlyStation, msg: Message) -> Task<Message> {
    match msg {
        Message::WindowCloseRequested(id) => {
            if state.tray_active {
                // Close-to-tray: hide the window, the app keeps running.
                iced::window::change_mode(id, iced::window::Mode::Hidden)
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
        Message::TrayShowReady(None) => Task::none(),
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
