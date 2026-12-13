use super::*;

pub fn subscription(state: &FlyStation) -> Subscription<Message> {
    let mut timers = vec![iced::time::every(Duration::from_secs(1)).map(|_| Message::Tick)];
    if state.app_settings.live_monitor {
        timers.push(iced::time::every(Duration::from_millis(33)).map(|_| Message::LiveTick));
    }
    // Запись макроса: опрос буфера событий 10 Гц независимо от настроек
    // монитора; живая подсветка пада на время записи тоже принудительно.
    if state.macro_recording.is_some() {
        timers
            .push(iced::time::every(Duration::from_millis(100)).map(|_| Message::MacroRecordTick));
        if !state.app_settings.live_monitor {
            timers.push(iced::time::every(Duration::from_millis(33)).map(|_| Message::LiveTick));
        }
    }
    // Захват кнопки геймпада в шаг: опрос буфера событий 10 Гц.
    if state.combo_button_capture.is_some() {
        timers
            .push(iced::time::every(Duration::from_millis(100)).map(|_| Message::ComboButtonTick));
    }
    // Запись тестера: живой опрос нужен независимо от монитора.
    if state.tester_recording && !state.app_settings.live_monitor {
        timers.push(iced::time::every(Duration::from_millis(33)).map(|_| Message::LiveTick));
    }
    let timers = Subscription::batch(timers);
    // Ресайз окна — адаптивные брейкпоинты (<1200 / <900).
    let resize = iced::event::listen_with(
        |event: iced::Event, _status: iced::event::Status, _window: iced::window::Id| {
            if let iced::Event::Window(iced::window::Event::Resized(size)) = event {
                Some(Message::WindowResized(size.width))
            } else {
                None
            }
        },
    );
    // В режиме записи клавиши слушаем только её: иначе Ctrl+S/Ctrl+Z
    // срабатывали бы как хоткеи вместо записи физической клавиши.
    let keys = if state.layout_key_capture {
        iced::event::listen_with(layout_key_event)
    } else if state.combo_key_capture.is_some() {
        iced::event::listen_with(combo_key_event)
    } else if state.palette_open {
        iced::event::listen_with(palette_key_event)
    } else if hotkeys_suppressed(state) {
        // Захват кнопки геймпада или запись макроса: хоткеи UI
        // (Ctrl+S/Ctrl+Z/...) не должны срабатывать посреди захвата.
        iced::event::listen_with(no_keys_event)
    } else {
        iced::event::listen_with(hotkey_event)
    };
    Subscription::batch([timers, keys, resize])
}

/// Хоткеи отключены на время захвата кнопки геймпада и записи макроса.
pub(crate) fn hotkeys_suppressed(state: &FlyStation) -> bool {
    state.combo_button_capture.is_some() || state.macro_recording.is_some()
}

/// Пока открыта командная палитра: Esc и Ctrl+K закрывают её,
/// остальные клавиши уходят в поле поиска палитры.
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

/// Запись клавиши в шаг макроса: первая нажатая клавиша становится
/// кодом шага, Esc отменяет запись.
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

/// Следующая нажатая клавиша записывается в действие «Клавиша».
/// Esc отменяет запись, не меняя действие.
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

/// Ctrl+K — поиск по раскладке, Ctrl+S — сохранить профиль в файл,
/// Ctrl+Z / Ctrl+Shift+Z — отмена / возврат шага черновика.
/// Через `listen_with`: `on_key_press` срабатывает только для событий
/// со статусом Ignored, поэтому фокус в поле ввода глушил хоткеи.
/// Физические клавиши (Code::KeyK/KeyS/KeyZ) не зависят от раскладки.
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
        // Ctrl+K — командная палитра (редизайн); поиск по раскладке
        // остался полем в инспекторе кнопок.
        Physical::Code(Code::KeyK) => Some(Message::TogglePalette),
        Physical::Code(Code::KeyS) => Some(Message::DraftSave),
        Physical::Code(Code::KeyZ) if modifiers.shift() => Some(Message::DraftRedo),
        Physical::Code(Code::KeyZ) => Some(Message::DraftUndo),
        _ => None,
    }
}
