use super::*;
use std::sync::atomic::{AtomicU32, Ordering};

/// Emit `WindowResized` only when the width crosses a responsive
/// breakpoint (1200 / 900) or moves by a 64px step. A bare per-pixel
/// event would run update/view on every compositor configure during an
/// edge drag, on top of the redraw iced already performs for the resize —
/// doubling the work and making the window lag behind the cursor.
fn resize_event(
    event: iced::Event,
    _status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    let iced::Event::Window(iced::window::Event::Resized(size)) = event else {
        return None;
    };
    static LAST_BUCKET: AtomicU32 = AtomicU32::new(u32::MAX);
    let class = if size.width < 900.0 {
        0
    } else if size.width < 1200.0 {
        1
    } else {
        2
    };
    let step = (size.width / 64.0).round() as u32;
    let bucket = class * 1_000_000 + step;
    if LAST_BUCKET.swap(bucket, Ordering::Relaxed) == bucket {
        None
    } else {
        Some(Message::WindowResized(size.width))
    }
}

pub fn subscription(state: &FlyStation) -> Subscription<Message> {
    let mut timers = vec![iced::time::every(Duration::from_secs(1)).map(|_| Message::Tick)];
    if state.app_settings.live_monitor {
        timers.push(iced::time::every(Duration::from_millis(33)).map(|_| Message::LiveTick));
    }
    // Macro recording: poll the event buffer at 10 Hz regardless of monitor
    // settings; live pad highlighting during recording is also forced.
    if state.macro_recording.is_some() {
        timers
            .push(iced::time::every(Duration::from_millis(100)).map(|_| Message::MacroRecordTick));
        if !state.app_settings.live_monitor {
            timers.push(iced::time::every(Duration::from_millis(33)).map(|_| Message::LiveTick));
        }
    }
    // Capturing a gamepad button into a step: poll the event buffer at 10 Hz.
    if state.combo_button_capture.is_some() {
        timers
            .push(iced::time::every(Duration::from_millis(100)).map(|_| Message::ComboButtonTick));
    }
    // Tester recording: live polling is needed regardless of the monitor.
    if state.tester_recording && !state.app_settings.live_monitor {
        timers.push(iced::time::every(Duration::from_millis(33)).map(|_| Message::LiveTick));
    }
    let timers = Subscription::batch(timers);
    // Window resize — responsive breakpoints (<1200 / <900), throttled to
    // 64px steps so dragging the window edge does not rebuild the UI on
    // every compositor configure event.
    let resize = iced::event::listen_with(resize_event);
    // In key recording mode we listen only for it: otherwise Ctrl+S/Ctrl+Z
    // would fire as hotkeys instead of recording the physical key.
    let keys = if state.layout_key_capture {
        iced::event::listen_with(layout_key_event)
    } else if state.combo_key_capture.is_some() {
        iced::event::listen_with(combo_key_event)
    } else if state.palette_open {
        iced::event::listen_with(palette_key_event)
    } else if hotkeys_suppressed(state) {
        // Gamepad button capture or macro recording: UI hotkeys
        // (Ctrl+S/Ctrl+Z/...) must not fire in the middle of a capture.
        iced::event::listen_with(no_keys_event)
    } else {
        iced::event::listen_with(hotkey_event)
    };
    // Window close requests (exit_on_close_request = false): the app decides
    // — hide to the tray when it is active, exit otherwise.
    let close = iced::window::close_requests().map(Message::WindowCloseRequested);
    // System tray commands (menu «Показать»/«Выход», left click → show).
    let tray = if state.tray_active {
        crate::tray::subscription().map(|cmd| match cmd {
            crate::tray::TrayCommand::Show => Message::TrayShow,
            crate::tray::TrayCommand::Exit => Message::TrayExit,
        })
    } else {
        Subscription::none()
    };
    // Second launch from the application menu: show/restore the existing window.
    let single_instance = crate::single_instance::subscription().map(|()| Message::TrayShow);
    // Status-bar notification: animate at ~60 fps while sliding, otherwise
    // wake up only 10 times a second for the auto-dismiss deadline.
    let toast_tick = (!state.toasts.is_empty()).then(|| {
        let period = if toast_is_animating(state) {
            Duration::from_millis(16)
        } else {
            Duration::from_millis(100)
        };
        iced::time::every(period).map(|_| Message::ToastTick)
    });
    Subscription::batch(
        [timers, keys, resize, close, tray, single_instance]
            .into_iter()
            .chain(toast_tick),
    )
}

/// Hotkeys are disabled during gamepad button capture and macro recording.
pub(crate) fn hotkeys_suppressed(state: &FlyStation) -> bool {
    state.combo_button_capture.is_some() || state.macro_recording.is_some()
}

/// While the command palette is open: Esc and Ctrl+K close it,
/// other keys go to the palette's search field.
pub(crate) fn palette_key_event(
    event: iced::Event,
    _status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    use iced::keyboard::key::{Code, Physical};
    let iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
        physical_key,
        modifiers,
        ..
    }) = event
    else {
        return None;
    };
    if physical_key == Physical::Code(Code::Escape) {
        return Some(Message::TogglePalette);
    }
    if physical_key == Physical::Code(Code::KeyK) && modifiers.control() {
        return Some(Message::TogglePalette);
    }
    None
}

pub(crate) fn no_keys_event(
    _event: iced::Event,
    _status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    None
}

/// Recording a key into a macro step: the first pressed key becomes
/// the step's code, Esc cancels the recording.
pub(crate) fn combo_key_event(
    event: iced::Event,
    _status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    use iced::keyboard::key::{Code, Physical};
    let iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { physical_key, .. }) = event
    else {
        return None;
    };
    if physical_key == Physical::Code(Code::Escape) {
        return Some(Message::Combos(CombosMessage::CancelKeyCapture));
    }
    let code = keymap::key_code(physical_key)?;
    Some(Message::Combos(CombosMessage::KeyCaptured(
        code.to_string(),
    )))
}

/// The next pressed key is recorded into the "Key" action.
/// Esc cancels the recording without changing the action.
pub(crate) fn layout_key_event(
    event: iced::Event,
    _status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    use iced::keyboard::key::{Code, Physical};
    let iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { physical_key, .. }) = event
    else {
        return None;
    };
    if physical_key == Physical::Code(Code::Escape) {
        return Some(Message::Layout(LayoutMessage::CancelKeyCapture));
    }
    let code = keymap::key_code(physical_key)?;
    Some(Message::Layout(LayoutMessage::KeyCaptured(
        code.to_string(),
    )))
}

/// Ctrl+K — command palette, Ctrl+F — binding list search,
/// Ctrl+S — save the profile to a file,
/// Ctrl+Z / Ctrl+Shift+Z — undo / redo a draft step.
/// Via `listen_with`: `on_key_press` only fires for events
/// with Ignored status, so focus in an input field suppressed the hotkeys.
/// Physical keys (Code::KeyK/KeyF/KeyS/KeyZ) are layout-independent.
pub(crate) fn hotkey_event(
    event: iced::Event,
    _status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    use iced::keyboard::key::{Code, Physical};
    let iced::Event::Keyboard(iced::keyboard::Event::KeyPressed {
        physical_key,
        modifiers,
        ..
    }) = event
    else {
        return None;
    };
    if !modifiers.control() || modifiers.alt() || modifiers.logo() {
        return None;
    }
    match physical_key {
        // Ctrl+K — command palette; Ctrl+F opens the binding list search.
        Physical::Code(Code::KeyK) => Some(Message::TogglePalette),
        Physical::Code(Code::KeyF) => Some(Message::FocusLayoutSearch),
        Physical::Code(Code::KeyS) => Some(Message::DraftSave),
        Physical::Code(Code::KeyZ) if modifiers.shift() => Some(Message::DraftRedo),
        Physical::Code(Code::KeyZ) => Some(Message::DraftUndo),
        _ => None,
    }
}
