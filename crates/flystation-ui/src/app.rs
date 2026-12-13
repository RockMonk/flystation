//! Каркас приложения FlyStation (UI 2.0, этапы 6c.2–6c.3):
//! сайдбар с 4 разделами (Профили / Маппинг / Подсветка / Настройки),
//! шапка с профилем и явным «Применить», статус-строка.
//! Landing — Маппинг: векторный пад + контекстный инспектор.
//! Все IPC-вызовы — через Task, update/view не выполняют
//! блокирующего I/O.
//!
//! Черновик профиля (`ProfileDraft`) — единственный источник правок:
//! «Применить» шлёт ApplyProfile в демон, «Сохранить» пишет TOML
//! без применения, Revert/Undo/Redo управляют черновиком. Тосты —
//! неблокирующие уведомления о результате: крестик справа и
//! автопропадание через 10 секунд.

use crate::adapter::{self, DeviceBackend};
use crate::daemon_launch;
use crate::draft::ProfileDraft;
use crate::i18n::{self, Lang};
use crate::ipc_client::DaemonSnapshot;
use crate::keymap;
use crate::macro_recorder::{self, MacroRecording};
use crate::number_edit::{self, NumberEdit, NumberTarget};
use crate::pages::analog::{self, AnalogControl, AnalogMessage};
use crate::pages::combos::{self, CombosMessage};
use crate::pages::device::{self, DeviceMessage};
use crate::pages::layout::{self, ActionKindChoice, LayoutMessage};
use crate::pages::motion::{self, MotionMessage};
use crate::pages::overview;
use crate::pages::profiles::{self, ProfilesMessage};
use crate::pages::radial::{self, RadialMessage};
use crate::pages::rumble::{self, RumbleMessage};
use crate::pages::settings::{self as settings_page, AppSettings, SettingsMessage};
use crate::service;
use crate::theme;
use crate::widgets::icon::{self, Icon, Tone};
use crate::widgets::pad_diagram::{PadDiagram, PadLive, PadView};
use flystation_ipc::{DaemonStatus, DeviceInfo, InputEvent, LiveState, MotionSettings};
use iced::widget::{
    button, canvas, column, container, pick_list, row, scrollable, text, text_input, vertical_space,
};
use iced::{Alignment, Element, Length, Subscription, Task};
use input_engine::activators::{ActivatorConfig, ActivatorKind};
use input_engine::analog::Curve;
use input_engine::profile::{Action, Profile};
use std::time::Duration;

/// Вид тоста (цветная точка + акцентная граница слева).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Warning,
    Error,
}

/// Действие тоста (кнопка «Отменить»/«Повторить»): восстановление
/// удалённого профиля из сохранённого TOML или снятие mute.
#[derive(Debug, Clone)]
pub enum ToastAction {
    RestoreProfile(String),
    UnmuteOutput,
}

/// Тост-уведомление: текст + момент появления для автопропадания.
#[derive(Debug, Clone)]
pub struct Toast {
    pub text: String,
    pub born_ms: u64,
    pub kind: ToastKind,
    pub ttl_ms: u64,
    pub action: Option<ToastAction>,
}

/// TTL тоста с действием «Отменить» (удаление профиля): 10 с,
/// чтобы успеть отменить. Обычные тосты живут 5 с (макет: 4–6 с).
const TOAST_TTL_MS: u64 = 10_000;
const TOAST_TTL_DEFAULT_MS: u64 = 5_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    /// Экран «Устройство»: hero + живой рендер геймпада (без профиля/слоёв).
    Overview,
    #[default]
    Mapping,
    Device,
    Settings,
    /// Экран «Профили»: библиотека + предпросмотр профиля со слоями.
    Profiles,
}

/// Панель настроек в маппинге: что показано в нижней панели.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MappingPanel {
    #[default]
    Button,
    Analog,
    Gyro,
    Combos,
    Radial,
    Rumble,
    Bindings,
    /// Тестер ввода: raw-значения из LiveState + запись CSV.
    Tester,
}

pub struct FlyStation {
    page: Page,
    status: Option<DaemonStatus>,
    error: Option<String>,
    profile_name: Option<String>,
    device_info: Option<DeviceInfo>,
    live_state: Option<LiveState>,
    live_error: Option<String>,
    motion: Option<MotionSettings>,
    motion_error: Option<String>,
    mouse_sensitivity_text: String,
    decay_text: String,
    draft: Option<ProfileDraft>,
    draft_error: Option<String>,
    toasts: Vec<Toast>,
    profiles: Vec<flystation_ipc::ProfileSummary>,
    profiles_error: Option<String>,
    /// Просмотр чужого профиля в «Профилях»: профиль и stem файла.
    /// Черновик и применённый профиль при этом не меняются.
    preview_profile: Option<Profile>,
    preview_stem: Option<String>,
    new_profile_name: String,
    confirm_delete: Option<String>,
    export_path: String,
    import_path: String,
    layout_selected: Option<String>,
    layout_layer: Option<String>,
    layout_search: String,
    layout_new_layer: String,
    layout_view: PadView,
    layout_key_capture: bool,
    mapping_panel: MappingPanel,
    advanced_open: bool,
    zones_open: bool,
    gyro_advanced_open: bool,
    analog_control: AnalogControl,
    led_summary: Option<String>,
    led_error: Option<String>,
    device_summary: Option<String>,
    device_error: Option<String>,
    led_color_text: String,
    led_rgb: [u8; 3],
    led_brightness: f32,
    led_speed: f32,
    device_busy: bool,
    combo_selected: Option<usize>,
    radial_selected: Option<usize>,
    app_settings: AppSettings,
    app_settings_loaded: bool,
    app_log: Option<String>,
    app_log_error: Option<String>,
    daemon_starting: bool,
    daemon_autostart_done: bool,
    macro_recording: Option<MacroRecording>,
    combo_key_capture: Option<(usize, usize)>,
    /// Захват кнопки геймпада в шаг макроса: (комбо, шаг), последний
    /// seq буфера событий и признак «пропустили старые события».
    combo_button_capture: Option<(usize, usize)>,
    combo_button_seq: u64,
    combo_button_armed: bool,
    /// Панель «Виброотклик»: сила моторов 0..=255 и длительность теста.
    rumble_left: f32,
    rumble_right: f32,
    rumble_left_trigger: f32,
    rumble_right_trigger: f32,
    rumble_duration_ms: f32,
    number_edit: Option<NumberEdit>,
    service_installed: bool,
    service_busy: bool,
    app_log_open: bool,
    // --- Поллинг (аудит этап 4): in-flight guard + seq ответов ---
    // Tick/LiveTick больше не плодят параллельных задач одного типа:
    // пока запрос в полёте, новые не стартуют; ответ со старым seq
    // (устаревший после force-перезапуска) игнорируется целиком.
    snapshot_seq: u64,
    snapshot_in_flight: bool,
    live_seq: u64,
    live_in_flight: bool,
    motion_seq: u64,
    motion_in_flight: bool,
    profile_seq: u64,
    profile_in_flight: bool,
    profiles_seq: u64,
    profiles_in_flight: bool,
    led_seq: u64,
    led_in_flight: bool,
    device_seq: u64,
    device_in_flight: bool,
    macro_poll_seq: u64,
    macro_poll_in_flight: bool,
    button_poll_seq: u64,
    button_poll_in_flight: bool,
    /// Подтверждённое демоном состояние mute вывода (индикатор).
    output_muted: bool,
    /// Ошибки частей снапшота при живом демоне (различимые состояния).
    snapshot_profile_error: Option<String>,
    snapshot_device_info_error: Option<String>,
    // --- Редизайн 2026-12-11: адаптер, адаптивность, палитра, тестер ---
    /// Единый доступ к бэкенду (DaemonBackend или MockBackend).
    backend: std::sync::Arc<dyn DeviceBackend>,
    /// Ширина окна (responsive: <1200 инспектор вниз, <900 rail 64px).
    window_width: f32,
    /// Фокус навигации с геймпада: индекс в списке секций сайдбара.
    nav_focus: usize,
    /// Кнопки прошлого LiveState-кадра (детект фронтов D-pad/A/B).
    prev_nav_buttons: Vec<String>,
    /// Открыта ли командная палитра (Ctrl+K).
    palette_open: bool,
    palette_query: String,
    /// Запись тестера в CSV (LiveState-строки).
    tester_recording: bool,
    tester_samples: Vec<String>,
    tester_started_wall_ms: u64,
}

impl Default for FlyStation {
    fn default() -> Self {
        Self {
            page: Page::default(),
            status: None,
            error: None,
            profile_name: None,
            device_info: None,
            live_state: None,
            live_error: None,
            motion: None,
            motion_error: None,
            mouse_sensitivity_text: String::new(),
            decay_text: String::new(),
            draft: None,
            draft_error: None,
            toasts: Vec::new(),
            profiles: Vec::new(),
            profiles_error: None,
            preview_profile: None,
            preview_stem: None,
            new_profile_name: String::new(),
            confirm_delete: None,
            export_path: String::new(),
            import_path: String::new(),
            layout_selected: None,
            layout_layer: None,
            layout_search: String::new(),
            layout_new_layer: String::new(),
            layout_view: PadView::default(),
            layout_key_capture: false,
            mapping_panel: MappingPanel::default(),
            advanced_open: false,
            zones_open: false,
            gyro_advanced_open: false,
            analog_control: AnalogControl::default(),
            led_summary: None,
            led_error: None,
            device_summary: None,
            device_error: None,
            led_color_text: "FF0000".to_string(),
            led_rgb: [255, 0, 0],
            led_brightness: 100.0,
            led_speed: 0.0,
            device_busy: false,
            combo_selected: None,
            radial_selected: None,
            app_settings: AppSettings::default(),
            app_settings_loaded: false,
            app_log: None,
            app_log_error: None,
            daemon_starting: false,
            daemon_autostart_done: false,
            macro_recording: None,
            combo_key_capture: None,
            combo_button_capture: None,
            combo_button_seq: 0,
            combo_button_armed: false,
            rumble_left: 200.0,
            rumble_right: 120.0,
            rumble_left_trigger: 0.0,
            rumble_right_trigger: 0.0,
            rumble_duration_ms: 500.0,
            number_edit: None,
            service_installed: false,
            service_busy: false,
            app_log_open: false,
            snapshot_seq: 0,
            snapshot_in_flight: false,
            live_seq: 0,
            live_in_flight: false,
            motion_seq: 0,
            motion_in_flight: false,
            profile_seq: 0,
            profile_in_flight: false,
            profiles_seq: 0,
            profiles_in_flight: false,
            led_seq: 0,
            led_in_flight: false,
            device_seq: 0,
            device_in_flight: false,
            macro_poll_seq: 0,
            macro_poll_in_flight: false,
            button_poll_seq: 0,
            button_poll_in_flight: false,
            output_muted: false,
            snapshot_profile_error: None,
            snapshot_device_info_error: None,
            backend: adapter::default_backend(),
            window_width: 1440.0,
            nav_focus: 0,
            prev_nav_buttons: Vec::new(),
            palette_open: false,
            palette_query: String::new(),
            tester_recording: false,
            tester_samples: Vec::new(),
            tester_started_wall_ms: 0,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    Tick,
    Refresh,
    Navigate(Page),
    SetPanel(MappingPanel),
    ToggleGyroAdvanced,
    SnapshotLoaded(u64, Box<DaemonSnapshot>),
    MotionLoaded(u64, Result<MotionSettings, String>),
    ProfileLoaded(u64, Result<(String, String), String>),
    Motion(MotionMessage),
    MotionSaved {
        result: Result<MotionSettings, String>,
        notice: String,
    },
    DraftApply,
    DraftSave,
    DraftRevert,
    DraftUndo,
    DraftRedo,
    SetOutputDevice(String),
    FocusLayoutSearch,
    ProfileApplied(Result<String, String>),
    ProfileSaved(Result<String, String>),
    DismissToast(usize),
    LiveTick,
    LiveStateLoaded(u64, Result<LiveState, String>),
    ProfilesLoaded(u64, Result<Vec<flystation_ipc::ProfileSummary>, String>),
    Profiles(ProfilesMessage),
    NamedProfileForApply(Result<(String, String), String>),
    NamedProfileForPreview {
        source_stem: String,
        result: Result<(String, String), String>,
    },
    NamedProfileForDuplicate {
        source_stem: String,
        result: Result<(String, String), String>,
    },
    ProfileDeleted {
        stem: String,
        /// TOML перед удалением (для undo-тоста); None — не удалось прочитать.
        toml: Option<String>,
        result: Result<(), String>,
    },
    /// Профиль прочитан перед удалением: дальше — само удаление с TOML.
    ProfileForDelete {
        stem: String,
        result: Result<(String, String), String>,
    },
    ProfileExported(Result<String, String>),
    ProfileImported(Result<(String, String), String>),
    Layout(LayoutMessage),
    Analog(AnalogMessage),
    Device(DeviceMessage),
    Combos(CombosMessage),
    Radial(RadialMessage),
    Rumble(RumbleMessage),
    Settings(SettingsMessage),
    AppSettingsLoaded(AppSettings),
    AppSettingsSaved(Result<(), String>),
    LogLoaded(Result<String, String>),
    LedLoaded(u64, Result<String, String>),
    DeviceConfigLoaded(u64, Result<String, String>),
    LedWriteDone(Result<(), String>),
    RumbleTestDone(Result<(), String>),
    DaemonStarted(Result<bool, String>),
    MacroRecordTick,
    MacroEventsLoaded(u64, Result<Vec<InputEvent>, String>),
    MacroMuteSet {
        muted: bool,
        result: Result<(), String>,
    },
    ComboButtonTick,
    ComboButtonEventsLoaded(u64, Result<Vec<InputEvent>, String>),
    ServiceOpDone(Result<String, String>),
    // --- Редизайн 2026-12-11 ---
    /// Ресайз окна (адаптивные брейкпоинты 1200/900).
    WindowResized(f32),
    /// Ctrl+K: открыть/закрыть командную палитру.
    TogglePalette,
    PaletteQuery(String),
    PaletteRun(PaletteAction),
    /// Кнопка действия тоста («Отменить»/«Повторить» по индексу).
    ToastActionPressed(usize),
    /// Глобальная пауза вывода (mute демона; защитное снятие за 10 с).
    ToggleOutputPause,
    /// Тестер: старт/стоп записи CSV и результат экспорта.
    TesterToggleRecord,
    TesterExportDone(Result<String, String>),
    /// Активация секции сайдбара (мышь или геймпад-навигация).
    ActivateSection(NavSection),
    /// Результат установки частоты хост-опроса.
    PollingRateDone(Result<(), String>),
}

/// Действие командной палитры (Ctrl+K): поиск по действиям оболочки.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteAction {
    GoDevice,
    GoButtons,
    GoSticks,
    GoTriggers,
    GoGyro,
    GoMacros,
    GoRumble,
    GoLight,
    GoProfiles,
    GoSettings,
    GoTester,
    Apply,
    SaveProfile,
    Discard,
    Undo,
    Redo,
    TogglePause,
    Refresh,
}

pub fn theme(state: &FlyStation) -> iced::Theme {
    theme::app_theme(state.app_settings.dark_theme)
}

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
fn hotkeys_suppressed(state: &FlyStation) -> bool {
    state.combo_button_capture.is_some() || state.macro_recording.is_some()
}

/// Пока открыта командная палитра: Esc и Ctrl+K закрывают её,
/// остальные клавиши уходят в поле поиска палитры.
fn palette_key_event(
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

fn no_keys_event(
    _event: iced::Event,
    _status: iced::event::Status,
    _window: iced::window::Id,
) -> Option<Message> {
    None
}

/// Запись клавиши в шаг макроса: первая нажатая клавиша становится
/// кодом шага, Esc отменяет запись.
fn combo_key_event(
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
fn layout_key_event(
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
fn hotkey_event(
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

fn snapshot_task(state: &mut FlyStation, force: bool) -> Task<Message> {
    if state.snapshot_in_flight && !force {
        return Task::none();
    }
    state.snapshot_in_flight = true;
    state.snapshot_seq = state.snapshot_seq.wrapping_add(1);
    let seq = state.snapshot_seq;
    Task::perform(state.backend.load_snapshot(), move |snap| {
        Message::SnapshotLoaded(seq, Box::new(snap))
    })
}

/// Перезагрузка после сервисной операции: профиль в черновик не
/// перезагружаем, пока он dirty (аудит этап 4) — правки пользователя
/// молча не теряются.
fn reload_after_service_task(state: &mut FlyStation) -> Task<Message> {
    let dirty = state.draft.as_ref().map(|d| d.is_dirty()).unwrap_or(false);
    let mut tasks = vec![
        snapshot_task(state, true),
        motion_task(state, true),
        profiles_task(state, true),
    ];
    if dirty {
        push_toast(
            state,
            "сервис перезапущен, но профиль не перезагружен: в черновике несохранённые правки"
                .into(),
        );
    } else {
        tasks.push(profile_task(state, true));
    }
    Task::batch(tasks)
}

fn daemon_task() -> Task<Message> {
    Task::perform(daemon_launch::ensure_daemon(), Message::DaemonStarted)
}

fn macro_events_task(state: &mut FlyStation, since_seq: u64, force: bool) -> Task<Message> {
    if state.macro_poll_in_flight && !force {
        return Task::none();
    }
    state.macro_poll_in_flight = true;
    state.macro_poll_seq = state.macro_poll_seq.wrapping_add(1);
    let seq = state.macro_poll_seq;
    Task::perform(state.backend.load_input_events(since_seq), move |result| {
        Message::MacroEventsLoaded(seq, result)
    })
}

fn button_events_task(state: &mut FlyStation, since_seq: u64, force: bool) -> Task<Message> {
    if state.button_poll_in_flight && !force {
        return Task::none();
    }
    state.button_poll_in_flight = true;
    state.button_poll_seq = state.button_poll_seq.wrapping_add(1);
    let seq = state.button_poll_seq;
    Task::perform(state.backend.load_input_events(since_seq), move |result| {
        Message::ComboButtonEventsLoaded(seq, result)
    })
}

/// Отмена захвата кнопки геймпада со снятием mute (раньше очистка
/// захвата навигацией оставляла вывод заглушённым до авто-истечения).
fn cancel_button_capture(state: &mut FlyStation) -> Task<Message> {
    state.combo_button_armed = false;
    if state.combo_button_capture.take().is_none() {
        return Task::none();
    }
    macro_mute_task(&state.backend, false)
}

/// Завершение захвата кнопки геймпада: код пишется в шаг, mute снимается.
fn finish_button_capture(state: &mut FlyStation, code: String) -> Task<Message> {
    use input_engine::combos::ComboStep;
    let Some((idx, j)) = state.combo_button_capture.take() else {
        return macro_mute_task(&state.backend, false);
    };
    state.combo_button_armed = false;
    if let Some(draft) = &mut state.draft {
        draft.edit(|p| {
            if let Some(ComboStep::PressButton { code: c } | ComboStep::ReleaseButton { code: c }) =
                p.combos.get_mut(idx).and_then(|c| c.steps.get_mut(j))
            {
                *c = code.clone();
            }
        });
    }
    push_toast(state, format!("кнопка записана: {code}"));
    macro_mute_task(&state.backend, false)
}

fn macro_mute_task(backend: &std::sync::Arc<dyn DeviceBackend>, muted: bool) -> Task<Message> {
    Task::perform(backend.set_output_mute(muted), move |result| {
        Message::MacroMuteSet { muted, result }
    })
}

/// Старт записи макроса: нужен демон с подключённым устройством и
/// загруженный черновик. Mute глушит вывод движка, первый запрос
/// событий (since_seq=0) заодно продвигает last_seq за историю буфера.
fn start_macro_recording(state: &mut FlyStation) -> Task<Message> {
    if state.macro_recording.is_some() {
        return Task::none();
    }
    let connected = state
        .status
        .as_ref()
        .map(|s| s.device_connected)
        .unwrap_or(false);
    if !connected {
        push_toast(
            state,
            "запись недоступна: сервис не запущен или геймпад не подключён".into(),
        );
        return Task::none();
    }
    if state.draft.is_none() {
        push_toast(state, "профиль не загружен — запись недоступна".into());
        return Task::none();
    }
    state.macro_recording = Some(MacroRecording::new(macro_recorder::now_wall_ms()));
    state.page = Page::Mapping;
    state.mapping_panel = MappingPanel::Combos;
    let events = macro_events_task(state, 0, true);
    Task::batch([macro_mute_task(&state.backend, true), events])
}

/// Остановка: финальный запрос событий, конвертация — в MacroEventsLoaded.
fn stop_macro_recording(state: &mut FlyStation) -> Task<Message> {
    let Some(rec) = &mut state.macro_recording else {
        return Task::none();
    };
    if rec.finishing {
        return Task::none();
    }
    rec.finishing = true;
    let seq = rec.last_seq;
    macro_events_task(state, seq, true)
}

fn cancel_macro_recording(state: &mut FlyStation) -> Task<Message> {
    if state.macro_recording.take().is_none() {
        return Task::none();
    }
    push_toast(state, "запись макроса отменена".into());
    macro_mute_task(&state.backend, false)
}

/// Конвертация событий в комбо черновика, выбор нового макроса, unmute.
fn finalize_macro_recording(state: &mut FlyStation, truncated: bool) -> Task<Message> {
    use input_engine::combos::Combo;
    let Some(rec) = state.macro_recording.take() else {
        return Task::none();
    };
    let steps = macro_recorder::events_to_steps(&rec.events);
    let unmute = macro_mute_task(&state.backend, false);
    if steps.is_empty() {
        push_toast(
            state,
            "запись пуста: нажатий кнопок геймпада не было".into(),
        );
        return unmute;
    }
    let Some(draft) = &mut state.draft else {
        push_toast(state, "профиль не загружен — макрос не сохранён".into());
        return unmute;
    };
    let mut new_idx = 0usize;
    let mut step_count = 0usize;
    draft.edit(|p| {
        let mut n = p.combos.len() + 1;
        let mut name = format!("макрос{n}");
        while p.combos.iter().any(|c| c.name == name) {
            n += 1;
            name = format!("макрос{n}");
        }
        new_idx = p.combos.len();
        step_count = steps.len();
        p.combos.push(Combo {
            name,
            steps,
            repeat: 1,
        });
    });
    state.combo_selected = Some(new_idx);
    let mut notice = format!(
        "макрос записан: {step_count} шагов — отредактируйте и назначьте на кнопку действием «Макрос (комбо)»"
    );
    if truncated {
        notice.push_str(" (достигнут лимит событий записи)");
    }
    push_toast(state, notice);
    unmute
}

fn motion_task(state: &mut FlyStation, force: bool) -> Task<Message> {
    if state.motion_in_flight && !force {
        return Task::none();
    }
    state.motion_in_flight = true;
    state.motion_seq = state.motion_seq.wrapping_add(1);
    let seq = state.motion_seq;
    Task::perform(state.backend.load_motion(), move |result| {
        Message::MotionLoaded(seq, result)
    })
}

fn profile_task(state: &mut FlyStation, force: bool) -> Task<Message> {
    if state.profile_in_flight && !force {
        return Task::none();
    }
    state.profile_in_flight = true;
    state.profile_seq = state.profile_seq.wrapping_add(1);
    let seq = state.profile_seq;
    Task::perform(state.backend.load_profile(), move |result| {
        Message::ProfileLoaded(seq, result)
    })
}

fn profiles_task(state: &mut FlyStation, force: bool) -> Task<Message> {
    if state.profiles_in_flight && !force {
        return Task::none();
    }
    state.profiles_in_flight = true;
    state.profiles_seq = state.profiles_seq.wrapping_add(1);
    let seq = state.profiles_seq;
    Task::perform(state.backend.list_profiles(), move |result| {
        Message::ProfilesLoaded(seq, result)
    })
}

fn named_for_apply_task(
    backend: &std::sync::Arc<dyn DeviceBackend>,
    stem: String,
) -> Task<Message> {
    Task::perform(
        backend.load_named_profile(stem),
        Message::NamedProfileForApply,
    )
}

fn named_for_preview_task(
    backend: &std::sync::Arc<dyn DeviceBackend>,
    stem: String,
) -> Task<Message> {
    Task::perform(backend.load_named_profile(stem.clone()), move |result| {
        Message::NamedProfileForPreview {
            source_stem: stem.clone(),
            result,
        }
    })
}

fn named_for_duplicate_task(
    backend: &std::sync::Arc<dyn DeviceBackend>,
    stem: String,
) -> Task<Message> {
    Task::perform(backend.load_named_profile(stem.clone()), move |result| {
        Message::NamedProfileForDuplicate {
            source_stem: stem.clone(),
            result,
        }
    })
}

fn delete_profile_task(
    backend: &std::sync::Arc<dyn DeviceBackend>,
    stem: String,
    toml: Option<String>,
) -> Task<Message> {
    Task::perform(backend.delete_profile(stem.clone()), move |result| {
        Message::ProfileDeleted {
            stem: stem.clone(),
            toml: toml.clone(),
            result,
        }
    })
}

fn live_state_task(state: &mut FlyStation) -> Task<Message> {
    if state.live_in_flight {
        return Task::none();
    }
    state.live_in_flight = true;
    state.live_seq = state.live_seq.wrapping_add(1);
    let seq = state.live_seq;
    Task::perform(state.backend.load_live_state(), move |result| {
        Message::LiveStateLoaded(seq, result)
    })
}

fn led_task(state: &mut FlyStation, force_request: bool, force_poll: bool) -> Task<Message> {
    if state.led_in_flight && !force_poll {
        return Task::none();
    }
    state.led_in_flight = true;
    state.led_seq = state.led_seq.wrapping_add(1);
    let seq = state.led_seq;
    Task::perform(
        state.backend.load_led_config(force_request),
        move |result| Message::LedLoaded(seq, result),
    )
}

fn device_config_task(
    state: &mut FlyStation,
    force_request: bool,
    force_poll: bool,
) -> Task<Message> {
    if state.device_in_flight && !force_poll {
        return Task::none();
    }
    state.device_in_flight = true;
    state.device_seq = state.device_seq.wrapping_add(1);
    let seq = state.device_seq;
    Task::perform(
        state.backend.load_device_config(force_request),
        move |result| Message::DeviceConfigLoaded(seq, result),
    )
}

fn save_task(
    backend: &std::sync::Arc<dyn DeviceBackend>,
    settings: MotionSettings,
    notice: String,
) -> Task<Message> {
    Task::perform(backend.save_motion(settings), move |result| {
        Message::MotionSaved {
            result,
            notice: notice.clone(),
        }
    })
}

fn apply_profile_task(backend: &std::sync::Arc<dyn DeviceBackend>, toml: String) -> Task<Message> {
    Task::perform(backend.apply_profile(toml), Message::ProfileApplied)
}

fn save_profile_task(backend: &std::sync::Arc<dyn DeviceBackend>, toml: String) -> Task<Message> {
    Task::perform(backend.save_profile_file(toml), Message::ProfileSaved)
}

/// Домашний каталог по-осному (аудит 2026-12-10, этап 6): HOME на unix,
/// USERPROFILE на Windows; нет ничего — `.` (прежнее поведение).
fn home_dir() -> std::path::PathBuf {
    #[cfg(windows)]
    if let Some(profile) = std::env::var_os("USERPROFILE").filter(|v| !v.is_empty()) {
        return std::path::PathBuf::from(profile);
    }
    std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("."))
}

fn app_settings_path() -> std::path::PathBuf {
    home_dir()
        .join(".config")
        .join("flystation")
        .join("ui-settings.toml")
}

fn load_app_settings_task() -> Task<Message> {
    Task::perform(
        async move {
            match std::fs::read_to_string(app_settings_path()) {
                Ok(s) => AppSettings::from_toml(&s),
                Err(_) => AppSettings::default(),
            }
        },
        Message::AppSettingsLoaded,
    )
}

fn save_app_settings_task(settings: AppSettings) -> Task<Message> {
    Task::perform(
        async move {
            let path = app_settings_path();
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            std::fs::write(&path, settings.to_toml()).map_err(|e| e.to_string())
        },
        Message::AppSettingsSaved,
    )
}

/// Каталог логов демона: XDG_STATE_HOME/flystation/logs или
/// ~/.local/state/flystation/logs (как dirs::state_dir в демоне).
fn daemon_log_dir() -> std::path::PathBuf {
    if let Some(state) = std::env::var_os("XDG_STATE_HOME") {
        return std::path::PathBuf::from(state)
            .join("flystation")
            .join("logs");
    }
    home_dir()
        .join(".local")
        .join("state")
        .join("flystation")
        .join("logs")
}

/// Последние 40 строк самого свежего файла лога демона. Чтение файла —
/// в spawn_blocking внутри Task, не в update/view и не в потоке рантайма.
fn load_log_task() -> Task<Message> {
    Task::perform(
        async move {
            tokio::task::spawn_blocking(|| {
                let dir = daemon_log_dir();
                let mut newest: Option<(std::time::SystemTime, std::path::PathBuf)> = None;
                let entries = std::fs::read_dir(&dir)
                    .map_err(|e| format!("не удалось открыть {}: {e}", dir.display()))?;
                for entry in entries.flatten() {
                    let path = entry.path();
                    let is_log = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map(|n| n.starts_with("flystation.log"))
                        .unwrap_or(false);
                    if !is_log {
                        continue;
                    }
                    let Ok(meta) = entry.metadata() else { continue };
                    let Ok(modified) = meta.modified() else {
                        continue;
                    };
                    if newest.as_ref().map(|(t, _)| modified > *t).unwrap_or(true) {
                        newest = Some((modified, path));
                    }
                }
                let Some((_, path)) = newest else {
                    return Err(format!("в {} нет файлов flystation.log*", dir.display()));
                };
                let text = std::fs::read_to_string(&path)
                    .map_err(|e| format!("не удалось прочитать {}: {e}", path.display()))?;
                let lines: Vec<&str> = text.lines().collect();
                let start = lines.len().saturating_sub(40);
                Ok(format!(
                    "{} (последние {} строк)\n{}",
                    path.display(),
                    lines.len() - start,
                    lines[start..].join("\n")
                ))
            })
            .await
            .map_err(|e| format!("задача чтения лога прервана: {e}"))?
        },
        Message::LogLoaded,
    )
}

fn apply_motion(state: &mut FlyStation, settings: MotionSettings) {
    state.mouse_sensitivity_text = format!("{}", settings.mouse_to_stick.sensitivity);
    state.decay_text = format!("{}", settings.mouse_to_stick.decay_ms);
    state.motion = Some(settings);
    state.motion_error = None;
}

/// Синхронизировать отображаемые motion-настройки с черновиком.
fn sync_motion_from_draft(state: &mut FlyStation) {
    if let Some(draft) = &state.draft {
        let settings = MotionSettings::from(draft.current());
        apply_motion(state, settings);
    }
}

fn push_toast(state: &mut FlyStation, toast: String) {
    push_toast_kind(state, ToastKind::Info, toast, TOAST_TTL_DEFAULT_MS, None);
}

fn push_toast_kind(
    state: &mut FlyStation,
    kind: ToastKind,
    toast: String,
    ttl_ms: u64,
    action: Option<ToastAction>,
) {
    state.toasts.push(Toast {
        text: toast,
        born_ms: macro_recorder::now_wall_ms(),
        kind,
        ttl_ms,
        action,
    });
    if state.toasts.len() > 5 {
        state.toasts.remove(0);
    }
}

/// Секция сайдбара (редизайн): порядок совпадает с макетом;
/// недоступные устройству секции отсутствуют (capability-driven).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavSection {
    Device,
    Buttons,
    Sticks,
    Triggers,
    Gyro,
    Macros,
    Rumble,
    Light,
    Profiles,
    Tester,
    Settings,
}

pub fn nav_sections(state: &FlyStation) -> Vec<NavSection> {
    let caps = capabilities(state);
    let mut v = vec![NavSection::Device, NavSection::Buttons];
    v.push(NavSection::Sticks);
    v.push(NavSection::Triggers);
    if caps.has_gyro {
        v.push(NavSection::Gyro);
    }
    v.extend([
        NavSection::Macros,
        NavSection::Rumble,
        NavSection::Light,
        NavSection::Profiles,
        NavSection::Tester,
        NavSection::Settings,
    ]);
    v
}

/// Активна ли секция сейчас (подсветка сайдбара).
pub fn section_is_active(state: &FlyStation, section: NavSection) -> bool {
    match section {
        NavSection::Device => state.page == Page::Overview,
        NavSection::Profiles => state.page == Page::Profiles,
        NavSection::Buttons => {
            state.page == Page::Mapping && state.mapping_panel == MappingPanel::Button
        }
        NavSection::Sticks => {
            state.page == Page::Mapping
                && state.mapping_panel == MappingPanel::Analog
                && state.analog_control.is_stick()
        }
        NavSection::Triggers => {
            state.page == Page::Mapping
                && state.mapping_panel == MappingPanel::Analog
                && !state.analog_control.is_stick()
        }
        NavSection::Gyro => {
            state.page == Page::Mapping && state.mapping_panel == MappingPanel::Gyro
        }
        NavSection::Macros => {
            state.page == Page::Mapping && state.mapping_panel == MappingPanel::Combos
        }
        NavSection::Rumble => {
            state.page == Page::Mapping && state.mapping_panel == MappingPanel::Rumble
        }
        NavSection::Tester => {
            state.page == Page::Mapping && state.mapping_panel == MappingPanel::Tester
        }
        NavSection::Light => state.page == Page::Device,
        NavSection::Settings => state.page == Page::Settings,
    }
}

/// Переход в секцию: страница + панель маппинга одним пакетом задач.
pub fn activate_nav_section(state: &mut FlyStation, section: NavSection) -> Task<Message> {
    // Фокус-кольцо следует за выбранной секцией и при клике мышью:
    // иначе подсвеченная вкладка отстаёт от фактической страницы.
    if let Some(pos) = nav_sections(state).iter().position(|s| *s == section) {
        state.nav_focus = pos;
    }
    fn go_panel(state: &mut FlyStation, panel: MappingPanel) -> Task<Message> {
        Task::batch([
            update(state, Message::Navigate(Page::Mapping)),
            update(state, Message::SetPanel(panel)),
        ])
    }
    match section {
        NavSection::Device => update(state, Message::Navigate(Page::Overview)),
        NavSection::Profiles => update(state, Message::Navigate(Page::Profiles)),
        NavSection::Buttons => go_panel(state, MappingPanel::Button),
        NavSection::Sticks => {
            state.analog_control = AnalogControl::LeftStick;
            go_panel(state, MappingPanel::Analog)
        }
        NavSection::Triggers => {
            state.analog_control = AnalogControl::LeftTrigger;
            go_panel(state, MappingPanel::Analog)
        }
        NavSection::Gyro => go_panel(state, MappingPanel::Gyro),
        NavSection::Macros => go_panel(state, MappingPanel::Combos),
        NavSection::Rumble => go_panel(state, MappingPanel::Rumble),
        NavSection::Light => update(state, Message::Navigate(Page::Device)),
        NavSection::Tester => go_panel(state, MappingPanel::Tester),
        NavSection::Settings => update(state, Message::Navigate(Page::Settings)),
    }
}

/// Действие командной палитры → существующие сообщения update.
fn run_palette_action(state: &mut FlyStation, action: PaletteAction) -> Task<Message> {
    match action {
        PaletteAction::GoDevice => activate_nav_section(state, NavSection::Device),
        PaletteAction::GoButtons => activate_nav_section(state, NavSection::Buttons),
        PaletteAction::GoSticks => activate_nav_section(state, NavSection::Sticks),
        PaletteAction::GoTriggers => activate_nav_section(state, NavSection::Triggers),
        PaletteAction::GoGyro => activate_nav_section(state, NavSection::Gyro),
        PaletteAction::GoMacros => activate_nav_section(state, NavSection::Macros),
        PaletteAction::GoRumble => activate_nav_section(state, NavSection::Rumble),
        PaletteAction::GoLight => activate_nav_section(state, NavSection::Light),
        PaletteAction::GoProfiles => activate_nav_section(state, NavSection::Profiles),
        PaletteAction::GoSettings => activate_nav_section(state, NavSection::Settings),
        PaletteAction::GoTester => activate_nav_section(state, NavSection::Tester),
        PaletteAction::Apply => update(state, Message::DraftApply),
        PaletteAction::SaveProfile => update(state, Message::DraftSave),
        PaletteAction::Discard => update(state, Message::DraftRevert),
        PaletteAction::Undo => update(state, Message::DraftUndo),
        PaletteAction::Redo => update(state, Message::DraftRedo),
        PaletteAction::TogglePause => update(state, Message::ToggleOutputPause),
        PaletteAction::Refresh => update(state, Message::Refresh),
    }
}

/// Навигация геймпадом по UI (редизайн): фронты DPAD_UP/DOWN двигают
/// фокус-кольцо по секциям, A — выбрать, B — назад (в «Кнопки»).
/// Отключено во время записи макроса/тестера/захвата и при открытом
/// radial-меню: там кнопки принадлежат пользовательскому вводу.
fn gamepad_nav_edges(state: &mut FlyStation, live: &LiveState) -> Task<Message> {
    let capturing = state.layout_key_capture
        || state.combo_key_capture.is_some()
        || state.combo_button_capture.is_some()
        || state.macro_recording.is_some()
        || state.tester_recording
        || live.radial_menu.is_some()
        || state.palette_open;
    if capturing {
        return Task::none();
    }
    let was = |name: &str| state.prev_nav_buttons.iter().any(|b| b == name);
    let edge = |name: &str| live.buttons.iter().any(|b| b == name) && !was(name);
    let sections = nav_sections(state);
    if sections.is_empty() {
        return Task::none();
    }
    let count = sections.len();
    if edge("DPAD_UP") {
        state.nav_focus = (state.nav_focus + count - 1) % count;
    }
    if edge("DPAD_DOWN") {
        state.nav_focus = (state.nav_focus + 1) % count;
    }
    if edge("A") {
        let section = sections[state.nav_focus % count];
        return activate_nav_section(state, section);
    }
    if edge("B") {
        if state.page != Page::Mapping {
            return update(state, Message::Navigate(Page::Mapping));
        }
        if state.mapping_panel != MappingPanel::Button {
            return update(state, Message::SetPanel(MappingPanel::Button));
        }
    }
    Task::none()
}

/// Строка CSV тестера из кадра LiveState (кнопки — через «;»).
fn tester_sample_row(live: &LiveState) -> String {
    format!(
        "{},{},{},{},{},{},{},{},{},{:.3},{:.3},{:.3},{},{}",
        live.timestamp_ms,
        live.buttons.join(";"),
        live.hat,
        live.lx,
        live.ly,
        live.rx,
        live.ry,
        live.lt,
        live.rt,
        live.gyro[0],
        live.gyro[1],
        live.gyro[2],
        live.battery.map(|b| b.to_string()).unwrap_or_default(),
        live.active_layer
    )
}

/// Открыть ручной ввод числа и сфокусировать поле.
fn start_number_edit(state: &mut FlyStation, target: NumberTarget) -> Task<Message> {
    state.number_edit = Some(NumberEdit {
        target: target.clone(),
        text: String::new(),
    });
    iced::widget::text_input::focus(number_edit::input_id(&target))
}

fn change_number_text(state: &mut FlyStation, text: String) {
    if let Some(edit) = &mut state.number_edit {
        edit.text = text;
    }
}

/// Правка координаты стика в шаге макроса (x или y).
fn edit_combo_stick(state: &mut FlyStation, idx: usize, j: usize, val: i16, is_x: bool) {
    use input_engine::combos::ComboStep;
    if let Some(draft) = &mut state.draft {
        draft.edit(|p| {
            if let Some(ComboStep::Stick { x, y, .. }) =
                p.combos.get_mut(idx).and_then(|c| c.steps.get_mut(j))
            {
                if is_x {
                    *x = val;
                } else {
                    *y = val;
                }
            }
        });
    }
}

/// Enter в поле числа: разбор (запятая тоже допускается), кламп по
/// лимитам движка и маршрутизация в обработчик своей страницы.
fn submit_number_edit(state: &mut FlyStation) -> Task<Message> {
    let Some(edit) = state.number_edit.take() else {
        return Task::none();
    };
    let normalized = edit.text.trim().replace(',', ".");
    let Ok(value) = normalized.parse::<f64>() else {
        push_toast(state, "введите число".into());
        return Task::none();
    };
    if !value.is_finite() {
        push_toast(state, "введите число".into());
        return Task::none();
    }
    match edit.target {
        NumberTarget::ComboRepeat(idx) => {
            if let Some(draft) = &mut state.draft {
                draft.edit(|p| {
                    if let Some(c) = p.combos.get_mut(idx) {
                        c.repeat =
                            value.clamp(0.0, input_engine::combos::MAX_COMBO_REPEAT as f64) as u32;
                    }
                });
            }
        }
        NumberTarget::ComboStep(idx, j) => {
            use input_engine::combos::ComboStep;
            if let Some(draft) = &mut state.draft {
                draft.edit(|p| {
                    if let Some(step) = p.combos.get_mut(idx).and_then(|c| c.steps.get_mut(j)) {
                        match step {
                            ComboStep::Pause { ms } => {
                                *ms = value
                                    .clamp(0.0, input_engine::combos::MAX_COMBO_PAUSE_MS as f64)
                                    as u64
                            }
                            ComboStep::Rumble { duration_ms, .. } => {
                                *duration_ms = value.clamp(0.0, 10_000.0) as u64
                            }
                            _ => {}
                        }
                    }
                });
            }
        }
        NumberTarget::ComboStickX(idx, j) => {
            edit_combo_stick(state, idx, j, value.clamp(-32768.0, 32767.0) as i16, true);
        }
        NumberTarget::ComboStickY(idx, j) => {
            edit_combo_stick(state, idx, j, value.clamp(-32768.0, 32767.0) as i16, false);
        }
        NumberTarget::ComboTriggerValue(idx, j) => {
            use input_engine::combos::ComboStep;
            if let Some(draft) = &mut state.draft {
                draft.edit(|p| {
                    if let Some(ComboStep::Trigger { value: v, .. }) =
                        p.combos.get_mut(idx).and_then(|c| c.steps.get_mut(j))
                    {
                        *v = value.clamp(0.0, 255.0) as u8;
                    }
                });
            }
        }
        NumberTarget::TurboRate => {
            return update_layout(
                state,
                LayoutMessage::TurboRateChanged(value.clamp(1.0, 50.0) as f32),
            );
        }
        NumberTarget::BindingTurboRate(bi) => {
            return update_layout(
                state,
                LayoutMessage::BindingTurboRateChanged(bi, value.clamp(1.0, 50.0) as f32),
            );
        }
        NumberTarget::BindingWindow(bi) => {
            return update_layout(
                state,
                LayoutMessage::BindingWindow(bi, value.clamp(1.0, 5000.0) as f32),
            );
        }
        NumberTarget::BindingLong(bi) => {
            return update_layout(
                state,
                LayoutMessage::BindingLong(bi, value.clamp(1.0, 10000.0) as f32),
            );
        }
        NumberTarget::ActivatorWindow => {
            return update_layout(
                state,
                LayoutMessage::ActivatorWindow(value.clamp(1.0, 5000.0) as f32),
            );
        }
        NumberTarget::ActivatorLong => {
            return update_layout(
                state,
                LayoutMessage::ActivatorLong(value.clamp(1.0, 10000.0) as f32),
            );
        }
        NumberTarget::Deadzone(c) => {
            state.analog_control = c;
            return update_analog(
                state,
                AnalogMessage::DeadzoneChanged(value.clamp(0.0, 0.9) as f32),
            );
        }
        NumberTarget::Exponent(c) => {
            state.analog_control = c;
            return update_analog(
                state,
                AnalogMessage::ExponentChanged(value.clamp(0.1, 5.0) as f32),
            );
        }
        NumberTarget::ZoneMin(c, idx) => {
            state.analog_control = c;
            return update_analog(
                state,
                AnalogMessage::ZoneMinChanged(idx, value.clamp(0.0, 0.99) as f32),
            );
        }
        NumberTarget::ZoneMax(c, idx) => {
            state.analog_control = c;
            return update_analog(
                state,
                AnalogMessage::ZoneMaxChanged(idx, value.clamp(0.01, 1.0) as f32),
            );
        }
        NumberTarget::ZoneTurboRate(c, idx, mi) => {
            state.analog_control = c;
            return update_analog(
                state,
                AnalogMessage::ZoneTurboRateChanged(idx, mi, value.clamp(1.0, 50.0) as f32),
            );
        }
        NumberTarget::GyroFullScale => {
            return update_analog(
                state,
                AnalogMessage::GyroFullScaleChanged(value.clamp(10.0, 5000.0) as f32),
            );
        }
        NumberTarget::FlickThreshold => {
            return update_analog(
                state,
                AnalogMessage::FlickThresholdChanged(value.clamp(10.0, 5000.0) as f32),
            );
        }
        NumberTarget::FlickDuration => {
            return update_analog(
                state,
                AnalogMessage::FlickDurationChanged(value.clamp(0.0, 5000.0) as f32),
            );
        }
        NumberTarget::FlickCooldown => {
            return update_analog(
                state,
                AnalogMessage::FlickCooldownChanged(value.clamp(0.0, 10000.0) as f32),
            );
        }
        NumberTarget::FlickMagnitude => {
            return update_analog(
                state,
                AnalogMessage::FlickMagnitudeChanged(value.clamp(0.0, 1.0) as f32),
            );
        }
        NumberTarget::VirtualScale => {
            return update_analog(
                state,
                AnalogMessage::VirtualScaleChanged(value.clamp(1.0, 5000.0) as f32),
            );
        }
        NumberTarget::GyroSensX => {
            return update_motion(
                state,
                MotionMessage::GyroSensitivityX(value.clamp(0.0, 100.0) as f32),
            );
        }
        NumberTarget::GyroSensY => {
            return update_motion(
                state,
                MotionMessage::GyroSensitivityY(value.clamp(0.0, 100.0) as f32),
            );
        }
        NumberTarget::GyroDeadzone => {
            return update_motion(
                state,
                MotionMessage::GyroDeadzone(value.clamp(0.0, 200.0) as f32),
            );
        }
        NumberTarget::GyroSmoothing => {
            return update_motion(
                state,
                MotionMessage::GyroSmoothing(value.clamp(0.0, 0.95) as f32),
            );
        }
        NumberTarget::StickMouseSensX(c) => {
            state.analog_control = c;
            return update_analog(
                state,
                AnalogMessage::StickMouseSensitivityX(value.clamp(0.0, 10000.0) as f32),
            );
        }
        NumberTarget::StickMouseSensY(c) => {
            state.analog_control = c;
            return update_analog(
                state,
                AnalogMessage::StickMouseSensitivityY(value.clamp(0.0, 10000.0) as f32),
            );
        }
        NumberTarget::StickMouseDeadzone(c) => {
            state.analog_control = c;
            return update_analog(
                state,
                AnalogMessage::StickMouseDeadzone(value.clamp(0.0, 0.9) as f32),
            );
        }
        NumberTarget::RumbleLeft => {
            return update_rumble(
                state,
                RumbleMessage::LeftChanged(value.clamp(0.0, 255.0) as f32),
            );
        }
        NumberTarget::RumbleRight => {
            return update_rumble(
                state,
                RumbleMessage::RightChanged(value.clamp(0.0, 255.0) as f32),
            );
        }
        NumberTarget::RumbleLeftTrigger => {
            return update_rumble(
                state,
                RumbleMessage::LeftTriggerChanged(value.clamp(0.0, 255.0) as f32),
            );
        }
        NumberTarget::RumbleRightTrigger => {
            return update_rumble(
                state,
                RumbleMessage::RightTriggerChanged(value.clamp(0.0, 255.0) as f32),
            );
        }
        NumberTarget::RumbleDuration => {
            return update_rumble(
                state,
                RumbleMessage::DurationChanged(value.clamp(100.0, 5000.0) as f32),
            );
        }
        NumberTarget::RumbleLevel => {
            return update_rumble(
                state,
                RumbleMessage::LevelChanged(value.clamp(0.0, 100.0) as f32),
            );
        }
        NumberTarget::LedBrightness => {
            return update_device(
                state,
                DeviceMessage::BrightnessChanged(value.clamp(0.0, 100.0) as f32),
            );
        }
        NumberTarget::LedSpeed => {
            return update_device(
                state,
                DeviceMessage::SpeedChanged(value.clamp(0.0, 100.0) as f32),
            );
        }
        NumberTarget::LedR => {
            return update_device(
                state,
                DeviceMessage::RgbChanged(0, value.clamp(0.0, 255.0) as f32),
            );
        }
        NumberTarget::LedG => {
            return update_device(
                state,
                DeviceMessage::RgbChanged(1, value.clamp(0.0, 255.0) as f32),
            );
        }
        NumberTarget::LedB => {
            return update_device(
                state,
                DeviceMessage::RgbChanged(2, value.clamp(0.0, 255.0) as f32),
            );
        }
    }
    Task::none()
}

pub fn update(state: &mut FlyStation, message: Message) -> Task<Message> {
    match message {
        Message::Tick => {
            // Тосты живут 10 секунд и пропадают сами (крестик — раньше).
            let now = macro_recorder::now_wall_ms();
            state
                .toasts
                .retain(|t| now.saturating_sub(t.born_ms) < t.ttl_ms);
            let mut tasks = vec![snapshot_task(state, false)];
            if state.motion.is_none() && state.motion_error.is_none() {
                tasks.push(motion_task(state, false));
            }
            if state.draft.is_none() && state.draft_error.is_none() {
                tasks.push(profile_task(state, false));
            }
            if state.profiles.is_empty() && state.profiles_error.is_none() {
                tasks.push(profiles_task(state, false));
            }
            if !state.app_settings_loaded {
                tasks.push(load_app_settings_task());
            }
            state.service_installed = service::is_installed();
            // Первый запуск приложения: если сервис не отвечает —
            // поднимаем его сами (один раз за сессию UI). ensure_daemon
            // сам проверяет IPC, поэтому гонка с первым snapshot безопасна.
            if state.status.is_none()
                && !state.daemon_autostart_done
                && !state.daemon_starting
                && !state.service_busy
            {
                state.daemon_autostart_done = true;
                state.daemon_starting = true;
                if state.service_installed {
                    tasks.push(Task::perform(service::start(), Message::ServiceOpDone));
                } else {
                    tasks.push(daemon_task());
                }
            }
            let caps = capabilities(state);
            if state.page == Page::Device && !state.device_busy && caps.device_kind == "flydigi-v1"
            {
                // Ошибка предыдущего чтения — стопор автоповтора: без
                // этого tick бесконечно перезапускал падающие чтения
                // (LED-блоб на V2 не отвечает в принципе).
                if caps.has_led_config
                    && connected_device_type(state).is_some()
                    && state.led_summary.is_none()
                    && state.led_error.is_none()
                {
                    tasks.push(led_task(state, false, false));
                }
                if state.device_summary.is_none() && state.device_error.is_none() {
                    tasks.push(device_config_task(state, false, false));
                }
            }
            Task::batch(tasks)
        }
        Message::Refresh => {
            state.draft_error = None;
            state.profiles_error = None;
            Task::batch([
                snapshot_task(state, true),
                motion_task(state, true),
                profile_task(state, true),
                profiles_task(state, true),
            ])
        }
        Message::Navigate(page) => {
            state.layout_key_capture = false;
            state.combo_key_capture = None;
            state.number_edit = None;
            // Навигация отменяет запись макроса и захват кнопки (аудит
            // этап 4): mute снимается явно, а не ждёт подразумеваемого
            // авто-истечения в демоне.
            let mut tasks = vec![cancel_button_capture(state)];
            if state.macro_recording.is_some() {
                tasks.push(cancel_macro_recording(state));
            }
            state.page = page;
            match page {
                Page::Mapping => {
                    if state.draft.is_none() && state.draft_error.is_none() {
                        tasks.push(profile_task(state, false));
                    }
                    if state.motion.is_none() && state.motion_error.is_none() && !is_xinput(state) {
                        tasks.push(motion_task(state, false));
                    }
                }
                Page::Device => {
                    let caps = capabilities(state);
                    if caps.device_kind == "flydigi-v1" {
                        if caps.has_led_config && state.led_error.is_none() {
                            tasks.push(led_task(state, false, false));
                        }
                        if state.device_error.is_none() {
                            tasks.push(device_config_task(state, false, false));
                        }
                    }
                }
                Page::Settings => {
                    state.service_installed = service::is_installed();
                    if !state.app_settings_loaded {
                        tasks.push(load_app_settings_task());
                    }
                }
                Page::Profiles => {
                    state.profiles_error = None;
                    tasks.push(profiles_task(state, false));
                }
                Page::Overview => {}
            }
            Task::batch(tasks)
        }
        Message::SetPanel(panel) => {
            state.mapping_panel = if panel == MappingPanel::Gyro && is_xinput(state) {
                MappingPanel::Button
            } else {
                panel
            };
            state.layout_key_capture = false;
            state.combo_key_capture = None;
            state.number_edit = None;
            let mut tasks = vec![cancel_button_capture(state)];
            if panel != MappingPanel::Combos && state.macro_recording.is_some() {
                tasks.push(cancel_macro_recording(state));
            }
            if panel == MappingPanel::Gyro && state.motion.is_none() && !is_xinput(state) {
                state.motion_error = None;
                tasks.push(motion_task(state, false));
            }
            Task::batch(tasks)
        }
        Message::ToggleGyroAdvanced => {
            state.gyro_advanced_open = !state.gyro_advanced_open;
            Task::none()
        }
        Message::LiveTick => {
            if matches!(state.page, Page::Overview | Page::Mapping | Page::Profiles) {
                live_state_task(state)
            } else {
                Task::none()
            }
        }
        Message::LiveStateLoaded(seq, result) => {
            if seq != state.live_seq {
                return Task::none();
            }
            state.live_in_flight = false;
            match result {
                Ok(live) => {
                    // Тестер: пишем строку на каждый кадр записи.
                    if state.tester_recording {
                        state.tester_samples.push(tester_sample_row(&live));
                    }
                    // Навигация геймпадом по UI: фронты D-pad/A/B
                    // (LiveState.buttons — имена ALL_BUTTONS).
                    let task = gamepad_nav_edges(state, &live);
                    state.prev_nav_buttons = live.buttons.clone();
                    state.live_state = Some(live);
                    state.live_error = None;
                    // Авто-стоп записи тестера через 10 с с экспортом.
                    if state.tester_recording
                        && macro_recorder::now_wall_ms()
                            .saturating_sub(state.tester_started_wall_ms)
                            >= 10_000
                    {
                        return update(state, Message::TesterToggleRecord);
                    }
                    return task;
                }
                Err(e) => {
                    state.live_state = None;
                    state.live_error = Some(e);
                }
            }
            Task::none()
        }
        Message::SnapshotLoaded(seq, snap) => {
            if seq != state.snapshot_seq {
                return Task::none();
            }
            state.snapshot_in_flight = false;
            let snap = *snap;
            state.status = snap.status;
            state.error = snap.error;
            state.profile_name = snap.profile_name;
            state.snapshot_profile_error = snap.profile_error;
            state.device_info = snap.device_info;
            state.snapshot_device_info_error = snap.device_info_error;
            // Свежий live от LiveTick не затираем пустотой снапшота
            // (аудит этап 4: SnapshotLoaded раньше мигал live в None).
            if snap.live_state.is_some() {
                state.live_state = snap.live_state;
                state.live_error = snap.live_error;
            } else if state.live_state.is_none() {
                state.live_error = snap.live_error;
            }
            Task::none()
        }
        Message::ServiceOpDone(result) => {
            state.service_busy = false;
            state.daemon_starting = false;
            state.service_installed = service::is_installed();
            match result {
                Ok(notice) => {
                    push_toast(state, notice);
                    state.draft_error = None;
                    state.profiles_error = None;
                    state.motion_error = None;
                    reload_after_service_task(state)
                }
                Err(e) => {
                    push_toast(state, format!("ошибка операции с сервисом: {e}"));
                    snapshot_task(state, false)
                }
            }
        }
        Message::DaemonStarted(result) => {
            state.daemon_starting = false;
            match result {
                Ok(spawned) => {
                    if spawned {
                        push_toast(state, "сервис запущен".into());
                    }
                    state.draft_error = None;
                    state.profiles_error = None;
                    state.motion_error = None;
                    reload_after_service_task(state)
                }
                Err(e) => {
                    push_toast(state, format!("не удалось запустить сервис: {e}"));
                    snapshot_task(state, false)
                }
            }
        }
        Message::ActivateSection(section) => activate_nav_section(state, section),
        Message::PollingRateDone(result) => match result {
            Ok(()) => {
                push_toast_kind(
                    state,
                    ToastKind::Success,
                    "Частота опроса геймпада обновлена".to_string(),
                    TOAST_TTL_DEFAULT_MS,
                    None,
                );
                snapshot_task(state, true)
            }
            Err(e) => {
                push_toast_kind(
                    state,
                    ToastKind::Error,
                    format!("Частота опроса не изменилась: {e}"),
                    TOAST_TTL_DEFAULT_MS,
                    None,
                );
                Task::none()
            }
        },
        Message::WindowResized(width) => {
            state.window_width = width;
            Task::none()
        }
        Message::TogglePalette => {
            state.palette_open = !state.palette_open;
            if !state.palette_open {
                state.palette_query.clear();
            }
            Task::none()
        }
        Message::PaletteQuery(query) => {
            state.palette_query = query;
            Task::none()
        }
        Message::PaletteRun(action) => {
            state.palette_open = false;
            state.palette_query.clear();
            run_palette_action(state, action)
        }
        Message::ToastActionPressed(idx) => {
            let Some(toast) = state.toasts.get(idx).cloned() else {
                return Task::none();
            };
            state.toasts.remove(idx);
            match toast.action {
                Some(ToastAction::RestoreProfile(toml)) => {
                    Task::perform(state.backend.save_profile_file(toml), Message::ProfileSaved)
                }
                Some(ToastAction::UnmuteOutput) => macro_mute_task(&state.backend, false),
                None => Task::none(),
            }
        }
        Message::ToggleOutputPause => {
            let target = !state.output_muted;
            if target {
                push_toast_kind(
                    state,
                    ToastKind::Warning,
                    "Пауза вывода включена: демон защитно снимет её через 10 с".to_string(),
                    TOAST_TTL_DEFAULT_MS,
                    Some(ToastAction::UnmuteOutput),
                );
            }
            Task::perform(state.backend.set_output_mute(target), move |result| {
                Message::MacroMuteSet {
                    muted: target,
                    result,
                }
            })
        }
        Message::TesterToggleRecord => {
            if state.tester_recording {
                state.tester_recording = false;
                let mut csv = String::from(
                    "timestamp_ms,buttons,hat,lx,ly,rx,ry,lt,rt,gyro_x,gyro_y,gyro_z,battery,layer\n",
                );
                for row in state.tester_samples.drain(..) {
                    csv.push_str(&row);
                    csv.push('\n');
                }
                let path = if state.export_path.trim().is_empty() {
                    "flystation-tester.csv".to_string()
                } else {
                    format!("{}.csv", state.export_path.trim())
                };
                Task::perform(
                    state.backend.export_profile_file(path, csv),
                    Message::TesterExportDone,
                )
            } else {
                state.tester_recording = true;
                state.tester_samples.clear();
                state.tester_started_wall_ms = macro_recorder::now_wall_ms();
                push_toast_kind(
                    state,
                    ToastKind::Info,
                    "Запись тестера: 10 с живого ввода, затем экспорт CSV".to_string(),
                    TOAST_TTL_DEFAULT_MS,
                    None,
                );
                Task::none()
            }
        }
        Message::TesterExportDone(result) => {
            match result {
                Ok(path) => push_toast_kind(
                    state,
                    ToastKind::Success,
                    format!("Тестер: CSV записан в {path}"),
                    TOAST_TTL_DEFAULT_MS,
                    None,
                ),
                Err(e) => push_toast_kind(
                    state,
                    ToastKind::Error,
                    format!("Тестер: экспорт CSV не удался: {e}"),
                    TOAST_TTL_DEFAULT_MS,
                    None,
                ),
            }
            Task::none()
        }
        Message::MacroRecordTick => {
            let (expired, finishing, seq, ticks) = match &mut state.macro_recording {
                Some(rec) => {
                    rec.ticks += 1;
                    rec.elapsed_ms =
                        macro_recorder::now_wall_ms().saturating_sub(rec.start_wall_ms);
                    (rec.is_expired(), rec.finishing, rec.last_seq, rec.ticks)
                }
                None => return Task::none(),
            };
            // Кап длительности (аудит этап 4): запись завершается как
            // усечённая, mute не продлевается бессрочно.
            if expired && !finishing {
                if let Some(rec) = &mut state.macro_recording {
                    rec.finishing = true;
                }
                push_toast(
                    state,
                    "запись остановлена по лимиту длительности (2 минуты)".into(),
                );
                return macro_events_task(state, seq, true);
            }
            let mut tasks = vec![macro_events_task(state, seq, false)];
            // Продление mute каждые 2 с (демон снимает сам через 10 с).
            if ticks % 20 == 0 && !finishing {
                tasks.push(macro_mute_task(&state.backend, true));
            }
            Task::batch(tasks)
        }
        Message::MacroEventsLoaded(seq, result) => {
            if seq != state.macro_poll_seq {
                return Task::none();
            }
            state.macro_poll_in_flight = false;
            if state.macro_recording.is_none() {
                return Task::none();
            }
            match result {
                Ok(events) => {
                    let mut done = None;
                    if let Some(rec) = state.macro_recording.as_mut() {
                        rec.extend(events);
                        if rec.finishing || rec.is_full() {
                            done = Some(rec.is_full());
                        }
                    }
                    match done {
                        Some(truncated) => finalize_macro_recording(state, truncated),
                        None => Task::none(),
                    }
                }
                Err(e) => {
                    state.macro_recording = None;
                    push_toast(state, format!("запись прервана: {e}"));
                    macro_mute_task(&state.backend, false)
                }
            }
        }
        Message::MacroMuteSet { muted, result } => {
            match result {
                Ok(()) => state.output_muted = muted,
                Err(e) => push_toast(state, format!("mute вывода: {e}")),
            }
            Task::none()
        }
        Message::ComboButtonTick => {
            if state.combo_button_capture.is_none() {
                return Task::none();
            }
            button_events_task(state, state.combo_button_seq, false)
        }
        Message::ComboButtonEventsLoaded(seq, result) => {
            if seq != state.button_poll_seq {
                return Task::none();
            }
            state.button_poll_in_flight = false;
            if state.combo_button_capture.is_none() {
                return Task::none();
            }
            match result {
                Ok(events) => {
                    let max_seq = events.iter().map(|e| e.seq).max();
                    if !state.combo_button_armed {
                        // Первый запрос: пропускаем историю буфера, ждём новых.
                        if let Some(seq) = max_seq {
                            state.combo_button_seq = seq;
                        }
                        state.combo_button_armed = true;
                        return Task::none();
                    }
                    if let Some(ev) = events.iter().find(|e| e.pressed) {
                        let code = ev.button.clone();
                        if let Some(seq) = max_seq {
                            state.combo_button_seq = seq;
                        }
                        return finish_button_capture(state, code);
                    }
                    if let Some(seq) = max_seq {
                        state.combo_button_seq = seq;
                    }
                    Task::none()
                }
                Err(e) => {
                    state.combo_button_capture = None;
                    state.combo_button_armed = false;
                    push_toast(state, format!("запись кнопки прервана: {e}"));
                    macro_mute_task(&state.backend, false)
                }
            }
        }
        Message::MotionLoaded(seq, result) => {
            if seq != state.motion_seq {
                return Task::none();
            }
            state.motion_in_flight = false;
            match result {
                Ok(settings) => apply_motion(state, settings),
                Err(e) => state.motion_error = Some(e),
            }
            Task::none()
        }
        Message::ProfileLoaded(seq, result) => {
            if seq != state.profile_seq {
                return Task::none();
            }
            state.profile_in_flight = false;
            match result {
                Ok((name, toml)) => match Profile::from_toml(&toml) {
                    Ok(profile) => {
                        // Dirty-черновик не затираем перезагрузкой (аудит
                        // этап 4): имя профиля обновляем, правки и undo
                        // остаются у пользователя; сброс — кнопкой
                        // «Сбросить» или после сохранения/применения.
                        if state.draft.as_ref().map(|d| d.is_dirty()).unwrap_or(false) {
                            state.profile_name = Some(name);
                            push_toast(
                                state,
                                "профиль сервиса не перезагружен в черновик: несохранённые правки сохранены".into(),
                            );
                            return Task::none();
                        }
                        match &mut state.draft {
                            Some(draft) => draft.reset_to(profile),
                            None => state.draft = Some(ProfileDraft::new(profile)),
                        }
                        state.draft_error = None;
                        state.profile_name = Some(name);
                        sync_motion_from_draft(state);
                    }
                    Err(e) => {
                        state.draft_error = Some(format!("активный профиль не парсится: {e}"));
                    }
                },
                Err(e) => state.draft_error = Some(e),
            }
            Task::none()
        }
        Message::MotionSaved { result, notice } => {
            match result {
                Ok(settings) => {
                    apply_motion(state, settings);
                    push_toast(state, notice);
                    return profile_task(state, true);
                }
                Err(e) => {
                    state.motion_error = Some(e.clone());
                    push_toast(state, format!("ошибка сохранения: {e}"));
                }
            }
            Task::none()
        }
        Message::Motion(msg) => update_motion(state, msg),
        Message::DraftApply => {
            let Some(draft) = &state.draft else {
                push_toast(state, "нет загруженного профиля для применения".into());
                return Task::none();
            };
            let kind = connected_kind(state);
            if !input_engine::profile::profile_matches_connected(&draft.current().device, kind) {
                push_toast(
                    state,
                    format!(
                        "профиль '{}' создан для {} и не подходит для подключённого геймпада",
                        draft.current().name,
                        input_engine::profile::device_label(&draft.current().device)
                    ),
                );
                return Task::none();
            }
            match draft.current().to_toml() {
                Ok(toml) => apply_profile_task(&state.backend, toml),
                Err(e) => {
                    push_toast(state, format!("не удалось сериализовать профиль: {e}"));
                    Task::none()
                }
            }
        }
        Message::DraftSave => {
            let Some(draft) = &state.draft else {
                push_toast(state, "нет загруженного профиля для сохранения".into());
                return Task::none();
            };
            match draft.current().to_toml() {
                Ok(toml) => save_profile_task(&state.backend, toml),
                Err(e) => {
                    push_toast(state, format!("не удалось сериализовать профиль: {e}"));
                    Task::none()
                }
            }
        }
        Message::DraftRevert => {
            if let Some(draft) = &mut state.draft {
                draft.revert();
            }
            sync_motion_from_draft(state);
            push_toast(
                state,
                "изменения отменены, возвращён сохранённый профиль".into(),
            );
            Task::none()
        }
        Message::DraftUndo => {
            if let Some(draft) = &mut state.draft {
                if draft.undo() {
                    sync_motion_from_draft(state);
                }
            }
            Task::none()
        }
        Message::DraftRedo => {
            if let Some(draft) = &mut state.draft {
                if draft.redo() {
                    sync_motion_from_draft(state);
                }
            }
            Task::none()
        }
        Message::SetOutputDevice(output) => {
            if let Some(draft) = &mut state.draft {
                draft.edit(|profile| {
                    profile.output_device = output;
                });
            }
            Task::none()
        }
        Message::FocusLayoutSearch => {
            state.page = Page::Mapping;
            state.mapping_panel = MappingPanel::Bindings;
            let focus =
                iced::widget::text_input::focus(iced::widget::text_input::Id::new("layout-search"));
            if state.draft.is_none() && state.draft_error.is_none() {
                return Task::batch([profile_task(state, false), focus]);
            }
            focus
        }
        Message::ProfileApplied(result) => {
            match result {
                Ok(name) => {
                    state.profile_name = Some(name.clone());
                    state.preview_profile = None;
                    state.preview_stem = None;
                    // Применённый черновик — новый baseline (аудит этап 4):
                    // «Сбросить» после Apply больше не откатывает к
                    // до-применённому состоянию при живом профиле в демоне.
                    if let Some(draft) = &mut state.draft {
                        draft.mark_saved();
                    }
                    sync_motion_from_draft(state);
                    push_toast(state, format!("профиль применён: {name}"));
                    // Родной режим на Vader (DInput): демон вернёт
                    // игровой интерфейс системе автоматически, но уже
                    // запущенная игра устройство не перечитает.
                    let native_v1 = state
                        .draft
                        .as_ref()
                        .map(|d| d.current().output_device == "native")
                        .unwrap_or(false)
                        && !is_xinput(state)
                        && !is_switch_pro(state)
                        && !is_sony(state);
                    if native_v1 {
                        push_toast(state, "родной режим: игровой интерфейс возвращён системе; если игра уже запущена, перезапустите её; если игра не видит геймпад — проверьте environment.d (SDL ignore)".into());
                    }
                }
                Err(e) => push_toast(state, format!("сервис отклонил профиль: {e}")),
            }
            Task::none()
        }
        Message::ProfileSaved(result) => {
            match result {
                Ok(name) => {
                    if let Some(draft) = &mut state.draft {
                        draft.mark_saved();
                    }
                    push_toast(state, format!("профиль сохранён в файл: {name}"));
                    // Новый/дублированный/импортированный профиль сразу
                    // появляется в списке — без «Обновить список».
                    return profiles_task(state, true);
                }
                Err(e) => {
                    push_toast(state, format!("не удалось сохранить профиль: {e}"));
                }
            }
            Task::none()
        }
        Message::ProfilesLoaded(seq, result) => {
            if seq != state.profiles_seq {
                return Task::none();
            }
            state.profiles_in_flight = false;
            match result {
                Ok(names) => {
                    state.profiles = names;
                    state.profiles_error = None;
                }
                Err(e) => state.profiles_error = Some(e),
            }
            Task::none()
        }
        Message::Profiles(msg) => update_profiles(state, msg),
        Message::Layout(msg) => update_layout(state, msg),
        Message::Analog(msg) => update_analog(state, msg),
        Message::Device(msg) => update_device(state, msg),
        Message::Combos(msg) => update_combos(state, msg),
        Message::Radial(msg) => update_radial(state, msg),
        Message::Rumble(msg) => update_rumble(state, msg),
        Message::Settings(msg) => update_settings(state, msg),
        Message::AppSettingsLoaded(settings) => {
            state.app_settings = settings;
            state.app_settings_loaded = true;
            Task::none()
        }
        Message::AppSettingsSaved(result) => {
            match result {
                Ok(()) => push_toast(state, "настройки приложения сохранены".into()),
                Err(e) => push_toast(state, format!("не удалось сохранить настройки: {e}")),
            }
            Task::none()
        }
        Message::LogLoaded(result) => {
            match result {
                Ok(log) => {
                    state.app_log = Some(log);
                    state.app_log_error = None;
                }
                Err(e) => state.app_log_error = Some(e),
            }
            Task::none()
        }
        Message::LedLoaded(seq, result) => {
            if seq != state.led_seq {
                return Task::none();
            }
            state.led_in_flight = false;
            match result {
                Ok(summary) => {
                    state.led_summary = Some(summary);
                    state.led_error = None;
                }
                Err(e) => state.led_error = Some(e),
            }
            Task::none()
        }
        Message::DeviceConfigLoaded(seq, result) => {
            if seq != state.device_seq {
                return Task::none();
            }
            state.device_in_flight = false;
            match result {
                Ok(summary) => {
                    state.device_summary = Some(summary);
                    state.device_error = None;
                }
                Err(e) => state.device_error = Some(e),
            }
            Task::none()
        }
        Message::LedWriteDone(result) => {
            state.device_busy = false;
            match result {
                Ok(()) => {
                    push_toast(
                        state,
                        "LED записан: бэкап, запись и read-back выполнены сервисом".into(),
                    );
                    state.led_summary = None;
                    state.led_error = None;
                    // V1-модели (V2/V2P): LED-блоба нет, освежаем карточку
                    // основного конфига, где подсветка и показана.
                    if capabilities(state).has_led_blob {
                        led_task(state, false, true)
                    } else {
                        device_config_task(state, false, true)
                    }
                }
                Err(e) => {
                    push_toast(state, format!("запись LED не удалась: {e}"));
                    Task::none()
                }
            }
        }
        Message::RumbleTestDone(result) => match result {
            Ok(()) => {
                push_toast(state, "вибрация отправлена на геймпад".into());
                Task::none()
            }
            Err(e) => {
                push_toast(state, format!("вибрация не удалась: {e}"));
                Task::none()
            }
        },
        Message::NamedProfileForApply(result) => match result {
            Ok((_name, toml)) => apply_profile_task(&state.backend, toml),
            Err(e) => {
                push_toast(state, format!("не удалось загрузить профиль: {e}"));
                Task::none()
            }
        },
        Message::NamedProfileForPreview {
            source_stem,
            result,
        } => match result {
            Ok((_name, toml)) => match Profile::from_toml(&toml) {
                Ok(profile) => {
                    state.preview_profile = Some(profile);
                    state.preview_stem = Some(source_stem);
                    Task::none()
                }
                Err(e) => {
                    push_toast(state, format!("профиль не парсится: {e}"));
                    Task::none()
                }
            },
            Err(e) => {
                push_toast(state, format!("не удалось загрузить профиль: {e}"));
                Task::none()
            }
        },
        Message::NamedProfileForDuplicate {
            source_stem,
            result,
        } => match result {
            Ok((_name, toml)) => match Profile::from_toml(&toml) {
                Ok(mut profile) => {
                    profile.name = format!("{}-copy", profile.name);
                    match profile.to_toml() {
                        Ok(new_toml) => Task::perform(
                            state.backend.save_profile_file(new_toml),
                            Message::ProfileSaved,
                        ),
                        Err(e) => {
                            push_toast(state, format!("не удалось сериализовать копию: {e}"));
                            Task::none()
                        }
                    }
                }
                Err(e) => {
                    push_toast(state, format!("профиль {source_stem} не парсится: {e}"));
                    Task::none()
                }
            },
            Err(e) => {
                push_toast(state, format!("не удалось загрузить профиль: {e}"));
                Task::none()
            }
        },
        Message::ProfileForDelete { stem, result } => {
            match result {
                Ok((_name, toml)) => delete_profile_task(&state.backend, stem, Some(toml)),
                Err(e) => {
                    push_toast_kind(
                    state,
                    ToastKind::Warning,
                    format!("профиль не прочитан перед удалением ({e}) — удаление без отмены доступно"),
                    TOAST_TTL_DEFAULT_MS,
                    None,
                );
                    delete_profile_task(&state.backend, stem, None)
                }
            }
        }
        Message::ProfileDeleted { stem, toml, result } => {
            state.confirm_delete = None;
            match result {
                Ok(()) => match toml {
                    Some(toml) => push_toast_kind(
                        state,
                        ToastKind::Success,
                        format!("профиль удалён: {stem}"),
                        TOAST_TTL_MS,
                        Some(ToastAction::RestoreProfile(toml)),
                    ),
                    None => push_toast(state, format!("профиль удалён: {stem}")),
                },
                Err(e) => push_toast_kind(
                    state,
                    ToastKind::Error,
                    format!("не удалось удалить профиль: {e}"),
                    TOAST_TTL_DEFAULT_MS,
                    None,
                ),
            }
            profiles_task(state, true)
        }
        Message::ProfileExported(result) => {
            match result {
                Ok(path) => push_toast(state, format!("профиль экспортирован: {path}")),
                Err(e) => push_toast(state, format!("экспорт не удался: {e}")),
            }
            Task::none()
        }
        Message::ProfileImported(result) => match result {
            Ok((_name, toml)) => {
                Task::perform(state.backend.save_profile_file(toml), Message::ProfileSaved)
            }
            Err(e) => {
                push_toast(state, format!("импорт не удался: {e}"));
                Task::none()
            }
        },
        Message::DismissToast(index) => {
            if index < state.toasts.len() {
                state.toasts.remove(index);
            }
            Task::none()
        }
    }
}

fn update_profiles(state: &mut FlyStation, msg: ProfilesMessage) -> Task<Message> {
    match msg {
        ProfilesMessage::Apply(stem) => {
            let kind = connected_kind(state);
            let mismatched = state
                .profiles
                .iter()
                .find(|s| s.stem == stem)
                .map(|s| !input_engine::profile::profile_matches_connected(&s.device, kind))
                .unwrap_or(false);
            if mismatched {
                if let Some(summary) = state.profiles.iter().find(|s| s.stem == stem) {
                    push_toast(
                        state,
                        format!(
                            "профиль '{}' создан для {} и не подходит для подключённого геймпада",
                            summary.name,
                            input_engine::profile::device_label(&summary.device)
                        ),
                    );
                }
                return Task::none();
            }
            named_for_apply_task(&state.backend, stem)
        }
        ProfilesMessage::View(stem) => named_for_preview_task(&state.backend, stem),
        ProfilesMessage::ClosePreview => {
            state.preview_profile = None;
            state.preview_stem = None;
            Task::none()
        }
        ProfilesMessage::Duplicate(stem) => named_for_duplicate_task(&state.backend, stem),
        ProfilesMessage::ConfirmDelete(stem) => {
            state.confirm_delete = Some(stem);
            Task::none()
        }
        ProfilesMessage::CancelDelete => {
            state.confirm_delete = None;
            Task::none()
        }
        ProfilesMessage::Delete(stem) => Task::perform(
            state.backend.load_named_profile(stem.clone()),
            move |result| Message::ProfileForDelete {
                stem: stem.clone(),
                result,
            },
        ),
        ProfilesMessage::NewNameChanged(s) => {
            state.new_profile_name = s;
            Task::none()
        }
        ProfilesMessage::CreateNew => {
            let name = state.new_profile_name.trim().to_string();
            if name.is_empty() {
                push_toast(state, "укажите имя нового профиля".into());
                return Task::none();
            }
            let mut profile = state
                .draft
                .as_ref()
                .map(|d| d.current().clone())
                .unwrap_or_default();
            profile.name = name;
            profile.device = match connected_v1_model(state) {
                Some(model) => input_engine::profile::device_for_v1_model(model).to_string(),
                None => {
                    input_engine::profile::default_device_for_connected_kind(connected_kind(state))
                        .to_string()
                }
            };
            let created = profile
                .validate()
                .map_err(|e| e.to_string())
                .and_then(|_| profile.to_toml().map_err(|e| e.to_string()));
            match created {
                Ok(toml) => {
                    state.new_profile_name.clear();
                    Task::perform(state.backend.save_profile_file(toml), Message::ProfileSaved)
                }
                Err(e) => {
                    push_toast(state, format!("не удалось создать профиль: {e}"));
                    Task::none()
                }
            }
        }
        ProfilesMessage::Export => {
            let path = state.export_path.trim().to_string();
            if path.is_empty() {
                push_toast(state, "укажите путь файла для экспорта".into());
                return Task::none();
            }
            let Some(draft) = &state.draft else {
                push_toast(state, "нет активного профиля для экспорта".into());
                return Task::none();
            };
            match draft.current().to_toml() {
                Ok(toml) => Task::perform(
                    state.backend.export_profile_file(path, toml),
                    Message::ProfileExported,
                ),
                Err(e) => {
                    push_toast(state, format!("не удалось сериализовать профиль: {e}"));
                    Task::none()
                }
            }
        }
        ProfilesMessage::ExportPathChanged(s) => {
            state.export_path = s;
            Task::none()
        }
        ProfilesMessage::ImportPathChanged(s) => {
            state.import_path = s;
            Task::none()
        }
        ProfilesMessage::Import => {
            let path = state.import_path.trim().to_string();
            if path.is_empty() {
                push_toast(state, "укажите путь файла для импорта".into());
                return Task::none();
            }
            Task::perform(
                state.backend.import_profile_file(path),
                Message::ProfileImported,
            )
        }
        ProfilesMessage::Refresh => profiles_task(state, true),
    }
}

fn layout_layer_name(state: &FlyStation) -> String {
    if let Some(name) = &state.layout_layer {
        let exists = state
            .draft
            .as_ref()
            .map(|d| d.current().layers.iter().any(|l| &l.name == name))
            .unwrap_or(true);
        if exists {
            return name.clone();
        }
    }
    state
        .draft
        .as_ref()
        .and_then(|d| d.current().layers.first().map(|l| l.name.clone()))
        .unwrap_or_else(|| "base".to_string())
}

fn update_layout(state: &mut FlyStation, msg: LayoutMessage) -> Task<Message> {
    match msg {
        LayoutMessage::SelectButton(name) => {
            state.layout_key_capture = false;
            state.layout_selected = Some(name);
            state.mapping_panel = MappingPanel::Button;
            Task::none()
        }
        LayoutMessage::ToggleAdvanced => {
            state.advanced_open = !state.advanced_open;
            Task::none()
        }
        LayoutMessage::SelectLayer(name) => {
            state.layout_key_capture = false;
            state.layout_layer = Some(name);
            Task::none()
        }
        LayoutMessage::SearchChanged(s) => {
            state.layout_search = s;
            Task::none()
        }
        LayoutMessage::SetView(view) => {
            state.layout_view = view;
            Task::none()
        }
        LayoutMessage::NewLayerNameChanged(s) => {
            state.layout_new_layer = s;
            Task::none()
        }
        LayoutMessage::SetActionKind(kind) => {
            state.layout_key_capture = false;
            let Some(selected) = state.layout_selected.clone() else {
                return Task::none();
            };
            let layer_name = layout_layer_name(state);
            if kind == ActionKindChoice::Combo
                && state
                    .draft
                    .as_ref()
                    .map(|d| d.current().combos.is_empty())
                    .unwrap_or(true)
            {
                push_toast(state, "в профиле нет комбо — сначала создайте комбо".into());
                return Task::none();
            }
            if kind == ActionKindChoice::Radial
                && state
                    .draft
                    .as_ref()
                    .map(|d| d.current().radial_menus.is_empty())
                    .unwrap_or(true)
            {
                push_toast(
                    state,
                    "в профиле нет radial-меню — сначала создайте radial-меню".into(),
                );
                return Task::none();
            }
            let shift_target = state
                .draft
                .as_ref()
                .and_then(|d| {
                    d.current()
                        .layers
                        .iter()
                        .find(|l| l.name != layer_name)
                        .map(|l| l.name.clone())
                })
                .unwrap_or_else(|| layer_name.clone());
            let combo_name = state
                .draft
                .as_ref()
                .and_then(|d| d.current().combos.first().map(|c| c.name.clone()));
            let radial_name = state
                .draft
                .as_ref()
                .and_then(|d| d.current().radial_menus.first().map(|m| m.name.clone()));
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) else {
                    return;
                };
                if kind == ActionKindChoice::None {
                    layer.map.remove(&selected);
                    layer.activators.remove(&selected);
                    return;
                }
                let existing = layer.map.get(&selected).cloned();
                let action = match kind {
                    ActionKindChoice::None => unreachable!(),
                    ActionKindChoice::Button => Action::Button {
                        code: match &existing {
                            Some(Action::Button { code }) => code.clone(),
                            _ => "A".to_string(),
                        },
                    },
                    ActionKindChoice::Key => Action::Key {
                        code: match &existing {
                            Some(Action::Key { code }) => code.clone(),
                            _ => "KEY_A".to_string(),
                        },
                    },
                    ActionKindChoice::MouseButton => Action::MouseButton {
                        button: match &existing {
                            Some(Action::MouseButton { button }) => button.clone(),
                            _ => "BTN_LEFT".to_string(),
                        },
                    },
                    ActionKindChoice::Turbo => Action::Turbo {
                        code: match &existing {
                            Some(Action::Turbo { code, .. }) | Some(Action::Button { code }) => {
                                code.clone()
                            }
                            _ => "A".to_string(),
                        },
                        rate_hz: match &existing {
                            Some(Action::Turbo { rate_hz, .. }) => *rate_hz,
                            _ => 10,
                        },
                    },
                    ActionKindChoice::Toggle => Action::Toggle {
                        code: match &existing {
                            Some(Action::Toggle { code }) => code.clone(),
                            _ => "A".to_string(),
                        },
                    },
                    ActionKindChoice::Shift => Action::Shift {
                        layer: shift_target.clone(),
                    },
                    ActionKindChoice::Combo => Action::Combo {
                        name: combo_name.clone().unwrap_or_default(),
                    },
                    ActionKindChoice::Chord => Action::Chord {
                        targets: match &existing {
                            Some(Action::Chord { targets }) => targets.clone(),
                            _ => vec!["key:KEY_LEFTCTRL".into(), "key:KEY_C".into()],
                        },
                    },
                    ActionKindChoice::Radial => Action::Radial {
                        menu: match &existing {
                            Some(Action::Radial { menu }) => menu.clone(),
                            _ => radial_name.clone().unwrap_or_default(),
                        },
                    },
                    ActionKindChoice::GyroToggle => Action::GyroToggle,
                    ActionKindChoice::GyroOn => Action::GyroOn,
                    ActionKindChoice::GyroOff => Action::GyroOff,
                };
                layer.map.insert(selected.clone(), action);
            });
            // «Клавиша» сразу включает запись: пользователь нажимает
            // физическую клавишу, а не вводит KEY_* вручную.
            if kind == ActionKindChoice::Key {
                state.layout_key_capture = true;
            }
            Task::none()
        }
        LayoutMessage::TargetChanged(target) => {
            let target = target.trim().to_string();
            if target.is_empty() {
                return Task::none();
            }
            let Some(selected) = state.layout_selected.clone() else {
                return Task::none();
            };
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) else {
                    return;
                };
                if let Some(action) = layer.map.get_mut(&selected) {
                    match action {
                        Action::Button { code }
                        | Action::Key { code }
                        | Action::Turbo { code, .. }
                        | Action::Toggle { code } => *code = target.clone(),
                        Action::MouseButton { button } => *button = target.clone(),
                        Action::Shift { layer } => *layer = target.clone(),
                        Action::Combo { name } => *name = target.clone(),
                        Action::Radial { menu } => *menu = target.clone(),
                        // Цели комбо правятся отдельными сообщениями,
                        // у gyro-действий цели нет.
                        Action::Chord { .. }
                        | Action::GyroToggle
                        | Action::GyroOn
                        | Action::GyroOff => {}
                    }
                }
            });
            Task::none()
        }
        LayoutMessage::StartKeyCapture => {
            state.layout_key_capture = true;
            Task::none()
        }
        LayoutMessage::CancelKeyCapture => {
            state.layout_key_capture = false;
            Task::none()
        }
        LayoutMessage::KeyCaptured(code) => {
            state.layout_key_capture = false;
            let Some(selected) = state.layout_selected.clone() else {
                return Task::none();
            };
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    layer.map.insert(selected, Action::Key { code });
                }
            });
            Task::none()
        }
        LayoutMessage::TurboRateChanged(rate) => {
            let rate_hz = (rate as u32).clamp(1, 50);
            let Some(selected) = state.layout_selected.clone() else {
                return Task::none();
            };
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|profile| {
                let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) else {
                    return;
                };
                if let Some(Action::Turbo { rate_hz: r, .. }) = layer.map.get_mut(&selected) {
                    *r = rate_hz;
                }
            });
            Task::none()
        }
        LayoutMessage::ActivatorKind(kind) => {
            let Some(selected) = state.layout_selected.clone() else {
                return Task::none();
            };
            let layer_name = layout_layer_name(state);
            let has_action = state
                .draft
                .as_ref()
                .and_then(|d| {
                    d.current()
                        .layers
                        .iter()
                        .find(|l| l.name == layer_name)
                        .map(|l| l.map.contains_key(&selected))
                })
                .unwrap_or(false);
            if !has_action {
                push_toast(state, "сначала задайте действие для кнопки".into());
                return Task::none();
            }
            if kind != ActivatorKind::Start
                && state
                    .draft
                    .as_ref()
                    .map(|d| {
                        d.current()
                            .layers
                            .iter()
                            .find(|l| l.name == layer_name)
                            .map(|l| {
                                l.activator_bindings
                                    .iter()
                                    .any(|b| b.button == selected && b.kind == kind)
                            })
                            .unwrap_or(false)
                    })
                    .unwrap_or(false)
            {
                push_toast(
                    state,
                    format!(
                        "активатор {} уже назначен дополнительным действием",
                        layout::activator_label(kind)
                    ),
                );
                return Task::none();
            }
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) else {
                    return;
                };
                if kind == ActivatorKind::Start {
                    layer.activators.remove(&selected);
                } else {
                    let cfg = layer.activators.get(&selected).copied().unwrap_or_default();
                    layer.activators.insert(
                        selected.clone(),
                        ActivatorConfig {
                            kind,
                            window_ms: cfg.window_ms,
                            long_ms: cfg.long_ms,
                        },
                    );
                }
            });
            Task::none()
        }
        LayoutMessage::ActivatorWindow(value) => {
            let window_ms = (value as u64).clamp(1, 5000);
            let Some(selected) = state.layout_selected.clone() else {
                return Task::none();
            };
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|profile| {
                let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) else {
                    return;
                };
                let cfg = layer.activators.get(&selected).copied().unwrap_or_default();
                layer
                    .activators
                    .insert(selected.clone(), ActivatorConfig { window_ms, ..cfg });
            });
            Task::none()
        }
        LayoutMessage::ActivatorLong(value) => {
            let long_ms = (value as u64).clamp(1, 10000);
            let Some(selected) = state.layout_selected.clone() else {
                return Task::none();
            };
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|profile| {
                let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) else {
                    return;
                };
                let cfg = layer.activators.get(&selected).copied().unwrap_or_default();
                layer
                    .activators
                    .insert(selected.clone(), ActivatorConfig { long_ms, ..cfg });
            });
            Task::none()
        }
        LayoutMessage::ClearActivator => {
            let Some(selected) = state.layout_selected.clone() else {
                return Task::none();
            };
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    layer.activators.remove(&selected);
                }
            });
            Task::none()
        }
        LayoutMessage::CreateLayer => {
            let name = state.layout_new_layer.trim().to_string();
            if name.is_empty() {
                push_toast(state, "укажите имя нового слоя".into());
                return Task::none();
            }
            if state
                .draft
                .as_ref()
                .map(|d| d.current().layers.iter().any(|l| l.name == name))
                .unwrap_or(false)
            {
                push_toast(state, format!("слой {name} уже существует"));
                return Task::none();
            }
            let source_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                if let Some(src) = profile
                    .layers
                    .iter()
                    .find(|l| l.name == source_name)
                    .cloned()
                {
                    let mut new_layer = src;
                    new_layer.name = name.clone();
                    profile.layers.push(new_layer);
                }
            });
            state.layout_layer = Some(name);
            state.layout_new_layer.clear();
            Task::none()
        }
        LayoutMessage::DeleteLayer => {
            let layer_name = layout_layer_name(state);
            let (len, is_first) = match state.draft.as_ref() {
                Some(d) => (
                    d.current().layers.len(),
                    d.current()
                        .layers
                        .first()
                        .map(|l| l.name == layer_name)
                        .unwrap_or(false),
                ),
                None => return Task::none(),
            };
            if len <= 1 || is_first {
                push_toast(state, "базовый слой удалить нельзя".into());
                return Task::none();
            }
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                profile.layers.retain(|l| l.name != layer_name);
            });
            state.layout_layer = None;
            Task::none()
        }
        LayoutMessage::ApplyPreset(preset_name) => {
            let Some(preset) = layout::preset_profile(&preset_name) else {
                push_toast(state, format!("пресет не найден: {preset_name}"));
                return Task::none();
            };
            let layer_name = layout_layer_name(state);
            let Some(preset_layer) = preset
                .layers
                .iter()
                .find(|l| l.name == layer_name)
                .or(preset.layers.first())
                .cloned()
            else {
                return Task::none();
            };
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    layer.map = preset_layer.map.clone();
                    layer.activators = preset_layer.activators.clone();
                }
            });
            push_toast(
                state,
                format!("пресет {preset_name} применён к слою {layer_name} (в черновике)"),
            );
            Task::none()
        }
        LayoutMessage::ClearBinding => {
            let Some(selected) = state.layout_selected.clone() else {
                return Task::none();
            };
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    layer.map.remove(&selected);
                    layer.activators.remove(&selected);
                }
            });
            Task::none()
        }
        LayoutMessage::NumberEditStarted(target) => start_number_edit(state, target),
        LayoutMessage::NumberTextChanged(text) => {
            change_number_text(state, text);
            Task::none()
        }
        LayoutMessage::SliderReleased => {
            // Отпускание слайдера: вся серия перетаскивания — один undo.
            if let Some(draft) = &mut state.draft {
                draft.commit_transient();
            }
            Task::none()
        }
        LayoutMessage::NumberSubmitted => {
            let task = submit_number_edit(state);
            if let Some(draft) = &mut state.draft {
                draft.commit_transient();
            }
            task
        }
        LayoutMessage::ChordTargetKindChanged(i, kind) => {
            let Some(selected) = state.layout_selected.clone() else {
                return Task::none();
            };
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    if let Some(Action::Chord { targets }) = layer.map.get_mut(&selected) {
                        if let Some(t) = targets.get_mut(i) {
                            let old = layout::ChordTargetKind::from_mapping(t);
                            let code = input_engine::profile::parse_target(t)
                                .map(|(_, c)| c.to_string())
                                .unwrap_or_default();
                            let new_code = if old == kind {
                                code
                            } else {
                                kind.default_code().to_string()
                            };
                            *t = format!("{}{new_code}", kind.prefix());
                        }
                    }
                }
            });
            Task::none()
        }
        LayoutMessage::ChordTargetChanged(i, code) => {
            let Some(selected) = state.layout_selected.clone() else {
                return Task::none();
            };
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    if let Some(Action::Chord { targets }) = layer.map.get_mut(&selected) {
                        if let Some(t) = targets.get_mut(i) {
                            let kind = layout::ChordTargetKind::from_mapping(t);
                            *t = format!("{}{code}", kind.prefix());
                        }
                    }
                }
            });
            Task::none()
        }
        LayoutMessage::AddChordTarget => {
            let Some(selected) = state.layout_selected.clone() else {
                return Task::none();
            };
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    if let Some(Action::Chord { targets }) = layer.map.get_mut(&selected) {
                        if targets.len() < input_engine::profile::MAX_CHORD_TARGETS {
                            targets.push("key:KEY_A".into());
                        }
                    }
                }
            });
            Task::none()
        }
        LayoutMessage::DeleteChordTarget(i) => {
            let Some(selected) = state.layout_selected.clone() else {
                return Task::none();
            };
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    if let Some(Action::Chord { targets }) = layer.map.get_mut(&selected) {
                        if i < targets.len() {
                            targets.remove(i);
                        }
                    }
                }
            });
            Task::none()
        }
        LayoutMessage::AddActivatorBinding => {
            let Some(selected) = state.layout_selected.clone() else {
                return Task::none();
            };
            let layer_name = layout_layer_name(state);
            // Основная привязка обязана существовать (маскирует кнопку
            // и задаёт действие по умолчанию); иначе активатор невалиден.
            let (has_action, used_kinds) = state
                .draft
                .as_ref()
                .map(|d| {
                    let layer = d.current().layers.iter().find(|l| l.name == layer_name);
                    match layer {
                        Some(l) => {
                            let mut used: Vec<ActivatorKind> = l
                                .activators
                                .get(&selected)
                                .filter(|c| c.kind != ActivatorKind::Start)
                                .map(|c| c.kind)
                                .into_iter()
                                .collect();
                            used.extend(
                                l.activator_bindings
                                    .iter()
                                    .filter(|b| b.button == selected)
                                    .map(|b| b.kind),
                            );
                            (l.map.contains_key(&selected), used)
                        }
                        None => (false, Vec::new()),
                    }
                })
                .unwrap_or((false, Vec::new()));
            if !has_action {
                push_toast(state, "сначала задайте основное действие кнопки".into());
                return Task::none();
            }
            let free_kind = [
                ActivatorKind::Single,
                ActivatorKind::Double,
                ActivatorKind::Triple,
                ActivatorKind::Long,
                ActivatorKind::Release,
            ]
            .iter()
            .find(|k| !used_kinds.contains(k))
            .copied();
            let Some(kind) = free_kind else {
                push_toast(state, "все активаторы этой кнопки уже назначены".into());
                return Task::none();
            };
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    layer
                        .activator_bindings
                        .push(input_engine::profile::ActivatorBinding {
                            button: selected.clone(),
                            kind,
                            window_ms: 300,
                            long_ms: 500,
                            action: Action::Key {
                                code: "KEY_A".into(),
                            },
                        });
                }
            });
            Task::none()
        }
        LayoutMessage::DeleteActivatorBinding(bi) => {
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    if bi < layer.activator_bindings.len() {
                        layer.activator_bindings.remove(bi);
                    }
                }
            });
            Task::none()
        }
        LayoutMessage::BindingActivatorKind(bi, kind) => {
            // Вид не должен повторять legacy-активатор или другую
            // привязку той же кнопки (валидация профиля отклонит дубль).
            let conflict = state
                .draft
                .as_ref()
                .and_then(|d| {
                    let layer_name = layout_layer_name(state);
                    let layer = d.current().layers.iter().find(|l| l.name == layer_name)?;
                    let binding = layer.activator_bindings.get(bi)?;
                    let button = &binding.button;
                    let legacy = layer
                        .activators
                        .get(button)
                        .filter(|c| c.kind != ActivatorKind::Start)
                        .map(|c| c.kind);
                    let dup = legacy == Some(kind)
                        || layer
                            .activator_bindings
                            .iter()
                            .enumerate()
                            .any(|(j, b)| j != bi && b.button == *button && b.kind == kind);
                    Some(dup)
                })
                .unwrap_or(false);
            if conflict {
                push_toast(
                    state,
                    format!(
                        "активатор {} уже назначен на эту кнопку",
                        layout::activator_label(kind)
                    ),
                );
                return Task::none();
            }
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    if let Some(b) = layer.activator_bindings.get_mut(bi) {
                        b.kind = kind;
                    }
                }
            });
            Task::none()
        }
        LayoutMessage::BindingWindow(bi, value) => {
            let window_ms = (value as u64).clamp(1, 5000);
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    if let Some(b) = layer.activator_bindings.get_mut(bi) {
                        b.window_ms = window_ms;
                    }
                }
            });
            Task::none()
        }
        LayoutMessage::BindingLong(bi, value) => {
            let long_ms = (value as u64).clamp(1, 10000);
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    if let Some(b) = layer.activator_bindings.get_mut(bi) {
                        b.long_ms = long_ms;
                    }
                }
            });
            Task::none()
        }
        LayoutMessage::BindingActionKind(bi, kind) => {
            if kind == ActionKindChoice::Shift {
                push_toast(
                    state,
                    "Shift в дополнительном активаторе не поддерживается".into(),
                );
                return Task::none();
            }
            if kind == ActionKindChoice::Combo
                && state
                    .draft
                    .as_ref()
                    .map(|d| d.current().combos.is_empty())
                    .unwrap_or(true)
            {
                push_toast(state, "в профиле нет комбо — сначала создайте комбо".into());
                return Task::none();
            }
            if kind == ActionKindChoice::Radial
                && state
                    .draft
                    .as_ref()
                    .map(|d| d.current().radial_menus.is_empty())
                    .unwrap_or(true)
            {
                push_toast(
                    state,
                    "в профиле нет radial-меню — сначала создайте radial-меню".into(),
                );
                return Task::none();
            }
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                let combo_name = profile
                    .combos
                    .first()
                    .map(|c| c.name.clone())
                    .unwrap_or_default();
                let radial_name = profile
                    .radial_menus
                    .first()
                    .map(|m| m.name.clone())
                    .unwrap_or_default();
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    if let Some(b) = layer.activator_bindings.get_mut(bi) {
                        let existing = b.action.clone();
                        b.action = match kind {
                            ActionKindChoice::None | ActionKindChoice::Shift => unreachable!(),
                            ActionKindChoice::Button => Action::Button {
                                code: match &existing {
                                    Action::Button { code } => code.clone(),
                                    _ => "A".to_string(),
                                },
                            },
                            ActionKindChoice::Key => Action::Key {
                                code: match &existing {
                                    Action::Key { code } => code.clone(),
                                    _ => "KEY_A".to_string(),
                                },
                            },
                            ActionKindChoice::MouseButton => Action::MouseButton {
                                button: match &existing {
                                    Action::MouseButton { button } => button.clone(),
                                    _ => "BTN_LEFT".to_string(),
                                },
                            },
                            ActionKindChoice::Turbo => Action::Turbo {
                                code: match &existing {
                                    Action::Turbo { code, .. } | Action::Button { code } => {
                                        code.clone()
                                    }
                                    _ => "A".to_string(),
                                },
                                rate_hz: match &existing {
                                    Action::Turbo { rate_hz, .. } => *rate_hz,
                                    _ => 10,
                                },
                            },
                            ActionKindChoice::Toggle => Action::Toggle {
                                code: match &existing {
                                    Action::Toggle { code } => code.clone(),
                                    _ => "A".to_string(),
                                },
                            },
                            ActionKindChoice::Combo => Action::Combo { name: combo_name },
                            ActionKindChoice::Chord => Action::Chord {
                                targets: match &existing {
                                    Action::Chord { targets } => targets.clone(),
                                    _ => {
                                        vec!["key:KEY_LEFTCTRL".into(), "key:KEY_C".into()]
                                    }
                                },
                            },
                            ActionKindChoice::Radial => Action::Radial {
                                menu: match &existing {
                                    Action::Radial { menu } => menu.clone(),
                                    _ => radial_name,
                                },
                            },
                            ActionKindChoice::GyroToggle => Action::GyroToggle,
                            ActionKindChoice::GyroOn => Action::GyroOn,
                            ActionKindChoice::GyroOff => Action::GyroOff,
                        };
                    }
                }
            });
            Task::none()
        }
        LayoutMessage::BindingTargetChanged(bi, target) => {
            let target = target.trim().to_string();
            if target.is_empty() {
                return Task::none();
            }
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    if let Some(b) = layer.activator_bindings.get_mut(bi) {
                        match &mut b.action {
                            Action::Button { code }
                            | Action::Key { code }
                            | Action::Turbo { code, .. }
                            | Action::Toggle { code } => *code = target.clone(),
                            Action::MouseButton { button } => *button = target.clone(),
                            Action::Combo { name } => *name = target.clone(),
                            Action::Radial { menu } => *menu = target.clone(),
                            Action::Chord { .. }
                            | Action::Shift { .. }
                            | Action::GyroToggle
                            | Action::GyroOn
                            | Action::GyroOff => {}
                        }
                    }
                }
            });
            Task::none()
        }
        LayoutMessage::BindingTurboRateChanged(bi, rate) => {
            let rate_hz = (rate as u32).clamp(1, 50);
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    if let Some(b) = layer.activator_bindings.get_mut(bi) {
                        if let Action::Turbo { rate_hz: r, .. } = &mut b.action {
                            *r = rate_hz;
                        }
                    }
                }
            });
            Task::none()
        }
        LayoutMessage::BindingChordTargetKindChanged(bi, i, kind) => {
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    if let Some(b) = layer.activator_bindings.get_mut(bi) {
                        if let Action::Chord { targets } = &mut b.action {
                            if let Some(t) = targets.get_mut(i) {
                                let old = layout::ChordTargetKind::from_mapping(t);
                                let code = input_engine::profile::parse_target(t)
                                    .map(|(_, c)| c.to_string())
                                    .unwrap_or_default();
                                let new_code = if old == kind {
                                    code
                                } else {
                                    kind.default_code().to_string()
                                };
                                *t = format!("{}{new_code}", kind.prefix());
                            }
                        }
                    }
                }
            });
            Task::none()
        }
        LayoutMessage::BindingChordTargetChanged(bi, i, code) => {
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    if let Some(b) = layer.activator_bindings.get_mut(bi) {
                        if let Action::Chord { targets } = &mut b.action {
                            if let Some(t) = targets.get_mut(i) {
                                let kind = layout::ChordTargetKind::from_mapping(t);
                                *t = format!("{}{code}", kind.prefix());
                            }
                        }
                    }
                }
            });
            Task::none()
        }
        LayoutMessage::BindingAddChordTarget(bi) => {
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    if let Some(b) = layer.activator_bindings.get_mut(bi) {
                        if let Action::Chord { targets } = &mut b.action {
                            if targets.len() < input_engine::profile::MAX_CHORD_TARGETS {
                                targets.push("key:KEY_A".into());
                            }
                        }
                    }
                }
            });
            Task::none()
        }
        LayoutMessage::BindingDeleteChordTarget(bi, i) => {
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|profile| {
                if let Some(layer) = profile.layers.iter_mut().find(|l| l.name == layer_name) {
                    if let Some(b) = layer.activator_bindings.get_mut(bi) {
                        if let Action::Chord { targets } = &mut b.action {
                            if i < targets.len() {
                                targets.remove(i);
                            }
                        }
                    }
                }
            });
            Task::none()
        }
    }
}

fn update_analog(state: &mut FlyStation, msg: AnalogMessage) -> Task<Message> {
    let control = state.analog_control;
    match msg {
        AnalogMessage::Ignore => Task::none(),
        AnalogMessage::ToggleZones => {
            state.zones_open = !state.zones_open;
            Task::none()
        }
        AnalogMessage::SelectControl(c) => {
            state.analog_control = c;
            Task::none()
        }
        AnalogMessage::DeadzoneChanged(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| *analog::deadzone_mut(p, control) = v.clamp(0.0, 0.9));
            Task::none()
        }
        AnalogMessage::ApplyCurvePreset(preset) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                let curve = analog::curve_mut(p, control);
                *curve = preset.to_curve(curve);
            });
            Task::none()
        }
        AnalogMessage::ExponentChanged(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| {
                if let Curve::Exponential { exponent } = analog::curve_mut(p, control) {
                    *exponent = v.clamp(0.1, 5.0);
                }
            });
            Task::none()
        }
        AnalogMessage::CustomPointChanged(i, v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| {
                if let Curve::Custom { points } = analog::curve_mut(p, control) {
                    // Концы (0,0) и (1,1) закреплены — двигаем только interior.
                    if i > 0 && i < points.len().saturating_sub(1) {
                        points[i].1 = v.clamp(0.0, 1.0);
                    }
                }
            });
            Task::none()
        }
        AnalogMessage::InvertX(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| match control {
                AnalogControl::LeftStick => p.analog.left_stick.invert_x = v,
                AnalogControl::RightStick => p.analog.right_stick.invert_x = v,
                _ => {}
            });
            Task::none()
        }
        AnalogMessage::InvertY(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| match control {
                AnalogControl::LeftStick => p.analog.left_stick.invert_y = v,
                AnalogControl::RightStick => p.analog.right_stick.invert_y = v,
                _ => {}
            });
            Task::none()
        }
        AnalogMessage::StickMouseEnabled(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(sm) = analog::stick_mouse_side_mut(p, control) {
                    sm.enabled = v;
                }
            });
            Task::none()
        }
        AnalogMessage::StickMouseInvertX(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(sm) = analog::stick_mouse_side_mut(p, control) {
                    sm.invert_x = v;
                }
            });
            Task::none()
        }
        AnalogMessage::StickMouseInvertY(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(sm) = analog::stick_mouse_side_mut(p, control) {
                    sm.invert_y = v;
                }
            });
            Task::none()
        }
        AnalogMessage::StickMouseSensitivityX(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| {
                if let Some(sm) = analog::stick_mouse_side_mut(p, control) {
                    sm.sensitivity_x = v.clamp(0.0, 10000.0);
                }
            });
            Task::none()
        }
        AnalogMessage::StickMouseSensitivityY(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| {
                if let Some(sm) = analog::stick_mouse_side_mut(p, control) {
                    sm.sensitivity_y = v.clamp(0.0, 10000.0);
                }
            });
            Task::none()
        }
        AnalogMessage::StickMouseDeadzone(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| {
                if let Some(sm) = analog::stick_mouse_side_mut(p, control) {
                    sm.deadzone = v.clamp(0.0, 0.9);
                }
            });
            Task::none()
        }
        AnalogMessage::ZoneNameChanged(idx, s) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| {
                if let Some(zone) = analog::zones_mut(p, control).get_mut(idx) {
                    zone.name = s;
                }
            });
            Task::none()
        }
        AnalogMessage::ZoneMinChanged(idx, v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| {
                if let Some(zone) = analog::zones_mut(p, control).get_mut(idx) {
                    zone.min = v.clamp(0.0, 0.99);
                    if zone.min >= zone.max {
                        zone.max = (zone.min + 0.05).min(1.0);
                        if zone.min >= zone.max {
                            zone.min = (zone.max - 0.05).max(0.0);
                        }
                    }
                }
            });
            Task::none()
        }
        AnalogMessage::ZoneMaxChanged(idx, v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| {
                if let Some(zone) = analog::zones_mut(p, control).get_mut(idx) {
                    zone.max = v.clamp(0.01, 1.0);
                    if zone.max <= zone.min {
                        zone.min = (zone.max - 0.05).max(0.0);
                        if zone.max <= zone.min {
                            zone.max = (zone.min + 0.05).min(1.0);
                        }
                    }
                }
            });
            Task::none()
        }
        AnalogMessage::ZoneDirectionChanged(idx, dir) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(zone) = analog::zones_mut(p, control).get_mut(idx) {
                    zone.direction = dir;
                }
            });
            Task::none()
        }
        AnalogMessage::ZoneMappingKindChanged(idx, mi, kind) => {
            // Макрос и Radial без единого комбо/меню выбрать нельзя —
            // тост, как в инспекторе кнопки (иначе невалидная ссылка).
            let has_combos = state
                .draft
                .as_ref()
                .map(|d| !d.current().combos.is_empty())
                .unwrap_or(false);
            let has_menus = state
                .draft
                .as_ref()
                .map(|d| !d.current().radial_menus.is_empty())
                .unwrap_or(false);
            if kind == analog::ZoneMappingKind::Combo && !has_combos {
                push_toast(
                    state,
                    "в профиле нет макросов — сначала создайте макрос в панели «Макросы»".into(),
                );
                return Task::none();
            }
            if kind == analog::ZoneMappingKind::Radial && !has_menus {
                push_toast(
                    state,
                    "в профиле нет radial-меню — сначала создайте его в панели Radial".into(),
                );
                return Task::none();
            }
            let layer_name = layout_layer_name(state);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                // Имена по умолчанию — до заимствования зоны.
                let first_combo = p.combos.first().map(|c| c.name.clone()).unwrap_or_default();
                let first_menu = p
                    .radial_menus
                    .first()
                    .map(|m| m.name.clone())
                    .unwrap_or_default();
                let shift_target = p
                    .layers
                    .iter()
                    .find(|l| l.name != layer_name)
                    .map(|l| l.name.clone())
                    .or_else(|| p.layers.first().map(|l| l.name.clone()))
                    .unwrap_or_default();
                if let Some(zone) = analog::zones_mut(p, control).get_mut(idx) {
                    if let Some(m) = zone.mappings.get_mut(mi) {
                        let old = analog::parse_zone_mapping_full(m);
                        // Цель/частота сохраняются между режимами, где
                        // это осмысленно (как SetActionKind у кнопок).
                        let (old_inner, old_code, old_rate) = match &old {
                            analog::ParsedZoneMapping::Single { kind: k, code } => {
                                (Some(*k), code.to_string(), None)
                            }
                            analog::ParsedZoneMapping::Turbo {
                                rate_hz,
                                inner,
                                code,
                            } => (Some(*inner), code.to_string(), Some(*rate_hz)),
                            analog::ParsedZoneMapping::Toggle { inner, code } => {
                                (Some(*inner), code.to_string(), None)
                            }
                            _ => (None, String::new(), None),
                        };
                        let preserved_code = if old_inner.is_some() {
                            old_code.clone()
                        } else {
                            analog::ZoneMappingKind::Key.default_code().to_string()
                        };
                        let preserved_inner = old_inner.unwrap_or(analog::ZoneMappingKind::Key);
                        *m = match kind {
                            analog::ZoneMappingKind::Key
                            | analog::ZoneMappingKind::Button
                            | analog::ZoneMappingKind::Mouse => {
                                let code = if old_inner == Some(kind) {
                                    old_code.clone()
                                } else {
                                    kind.default_code().to_string()
                                };
                                analog::build_zone_mapping(kind, &code)
                            }
                            analog::ZoneMappingKind::Turbo => analog::build_turbo_mapping(
                                old_rate.unwrap_or(10),
                                preserved_inner,
                                &preserved_code,
                            ),
                            analog::ZoneMappingKind::Toggle => {
                                analog::build_toggle_mapping(preserved_inner, &preserved_code)
                            }
                            analog::ZoneMappingKind::Chord => {
                                if matches!(old, analog::ParsedZoneMapping::Chord(_)) {
                                    m.clone()
                                } else {
                                    analog::build_chord_mapping(&[
                                        (analog::ZoneMappingKind::Key, "KEY_LEFTCTRL".to_string()),
                                        (analog::ZoneMappingKind::Key, "KEY_C".to_string()),
                                    ])
                                }
                            }
                            analog::ZoneMappingKind::Combo => {
                                analog::build_zone_mapping(kind, &first_combo)
                            }
                            analog::ZoneMappingKind::Shift => {
                                analog::build_zone_mapping(kind, &shift_target)
                            }
                            analog::ZoneMappingKind::Radial => {
                                analog::build_zone_mapping(kind, &first_menu)
                            }
                            analog::ZoneMappingKind::GyroToggle
                            | analog::ZoneMappingKind::GyroOn
                            | analog::ZoneMappingKind::GyroOff => {
                                analog::build_zone_mapping(kind, "")
                            }
                        };
                    }
                }
            });
            Task::none()
        }
        AnalogMessage::ZoneMappingTargetChanged(idx, mi, code) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(zone) = analog::zones_mut(p, control).get_mut(idx) {
                    if let Some(m) = zone.mappings.get_mut(mi) {
                        let parsed = analog::parse_zone_mapping_full(m);
                        *m = match parsed {
                            analog::ParsedZoneMapping::Single { kind, .. } => {
                                analog::build_zone_mapping(kind, &code)
                            }
                            analog::ParsedZoneMapping::Turbo { rate_hz, inner, .. } => {
                                analog::build_turbo_mapping(rate_hz, inner, &code)
                            }
                            analog::ParsedZoneMapping::Toggle { inner, .. } => {
                                analog::build_toggle_mapping(inner, &code)
                            }
                            analog::ParsedZoneMapping::Named { kind, .. } => {
                                analog::build_zone_mapping(kind, &code)
                            }
                            analog::ParsedZoneMapping::Gyro(kind) => {
                                analog::build_zone_mapping(kind, "")
                            }
                            analog::ParsedZoneMapping::Chord(targets) => {
                                analog::build_chord_mapping(&targets)
                            }
                        };
                    }
                }
            });
            Task::none()
        }
        AnalogMessage::ZoneMappingSubKindChanged(idx, mi, inner_kind) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(zone) = analog::zones_mut(p, control).get_mut(idx) {
                    if let Some(m) = zone.mappings.get_mut(mi) {
                        let parsed = analog::parse_zone_mapping_full(m);
                        *m = match parsed {
                            analog::ParsedZoneMapping::Turbo {
                                rate_hz,
                                inner: old_inner,
                                code,
                            } => {
                                let new_code = if old_inner == inner_kind {
                                    code.to_string()
                                } else {
                                    inner_kind.default_code().to_string()
                                };
                                analog::build_turbo_mapping(rate_hz, inner_kind, &new_code)
                            }
                            analog::ParsedZoneMapping::Toggle {
                                inner: old_inner,
                                code,
                            } => {
                                let new_code = if old_inner == inner_kind {
                                    code.to_string()
                                } else {
                                    inner_kind.default_code().to_string()
                                };
                                analog::build_toggle_mapping(inner_kind, &new_code)
                            }
                            _ => m.clone(),
                        };
                    }
                }
            });
            Task::none()
        }
        AnalogMessage::ZoneTurboRateChanged(idx, mi, value) => {
            let rate_hz = (value as u32).clamp(1, 50);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| {
                if let Some(zone) = analog::zones_mut(p, control).get_mut(idx) {
                    if let Some(m) = zone.mappings.get_mut(mi) {
                        if let analog::ParsedZoneMapping::Turbo { inner, code, .. } =
                            analog::parse_zone_mapping_full(m)
                        {
                            *m = analog::build_turbo_mapping(rate_hz, inner, code);
                        }
                    }
                }
            });
            Task::none()
        }
        AnalogMessage::ZoneChordTargetKindChanged(idx, mi, ti, kind) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(zone) = analog::zones_mut(p, control).get_mut(idx) {
                    if let Some(m) = zone.mappings.get_mut(mi) {
                        let mut targets = analog::chord_targets_of(m);
                        if ti < targets.len() {
                            let code = if targets[ti].0 == kind {
                                targets[ti].1.clone()
                            } else {
                                kind.default_code().to_string()
                            };
                            targets[ti] = (kind, code);
                            *m = analog::build_chord_mapping(&targets);
                        }
                    }
                }
            });
            Task::none()
        }
        AnalogMessage::ZoneChordTargetChanged(idx, mi, ti, code) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(zone) = analog::zones_mut(p, control).get_mut(idx) {
                    if let Some(m) = zone.mappings.get_mut(mi) {
                        let mut targets = analog::chord_targets_of(m);
                        if ti < targets.len() {
                            targets[ti].1 = code;
                            *m = analog::build_chord_mapping(&targets);
                        }
                    }
                }
            });
            Task::none()
        }
        AnalogMessage::ZoneAddChordTarget(idx, mi) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(zone) = analog::zones_mut(p, control).get_mut(idx) {
                    if let Some(m) = zone.mappings.get_mut(mi) {
                        let mut targets = analog::chord_targets_of(m);
                        if targets.len() < input_engine::profile::MAX_CHORD_TARGETS {
                            targets.push((analog::ZoneMappingKind::Key, "KEY_A".to_string()));
                            *m = analog::build_chord_mapping(&targets);
                        }
                    }
                }
            });
            Task::none()
        }
        AnalogMessage::ZoneDeleteChordTarget(idx, mi, ti) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(zone) = analog::zones_mut(p, control).get_mut(idx) {
                    if let Some(m) = zone.mappings.get_mut(mi) {
                        let mut targets = analog::chord_targets_of(m);
                        if ti < targets.len() {
                            targets.remove(ti);
                            *m = analog::build_chord_mapping(&targets);
                        }
                    }
                }
            });
            Task::none()
        }
        AnalogMessage::AddZoneMapping(idx) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(zone) = analog::zones_mut(p, control).get_mut(idx) {
                    if zone.mappings.len() < input_engine::analog::MAX_ZONE_MAPPINGS {
                        zone.mappings.push(analog::build_zone_mapping(
                            analog::ZoneMappingKind::Key,
                            "KEY_A",
                        ));
                    }
                }
            });
            Task::none()
        }
        AnalogMessage::DeleteZoneMapping(idx, mi) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(zone) = analog::zones_mut(p, control).get_mut(idx) {
                    if mi < zone.mappings.len() {
                        zone.mappings.remove(mi);
                    }
                }
            });
            Task::none()
        }
        AnalogMessage::AddZone => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                let zones = analog::zones_mut(p, control);
                let mut n = zones.len() + 1;
                let mut name = format!("zone{n}");
                while zones.iter().any(|z| z.name == name) {
                    n += 1;
                    name = format!("zone{n}");
                }
                zones.push(input_engine::analog::AnalogZone {
                    name,
                    min: 0.25,
                    max: 0.75,
                    mappings: Vec::new(),
                    direction: input_engine::analog::ZoneDirection::Any,
                });
            });
            Task::none()
        }
        AnalogMessage::DeleteZone(idx) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                let zones = analog::zones_mut(p, control);
                if idx < zones.len() {
                    zones.remove(idx);
                }
            });
            Task::none()
        }
        AnalogMessage::GyroTarget(target) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| p.gyro.target = target);
            Task::none()
        }
        AnalogMessage::GyroActivationMode(mode) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| p.gyro.activation_mode = mode);
            Task::none()
        }
        AnalogMessage::GyroActivationChanged(s) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                let trimmed = s.trim().to_string();
                p.gyro.activation_button = if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed)
                };
            });
            Task::none()
        }
        AnalogMessage::GyroActivationInvert(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| p.gyro.activation_invert = v);
            Task::none()
        }
        AnalogMessage::GyroFullScaleChanged(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| p.gyro.stick_full_scale_dps = v.clamp(10.0, 5000.0));
            Task::none()
        }
        AnalogMessage::FlickEnabled(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| p.gyro.flick.enabled = v);
            Task::none()
        }
        AnalogMessage::FlickThresholdChanged(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| p.gyro.flick.threshold_dps = v.clamp(10.0, 5000.0));
            Task::none()
        }
        AnalogMessage::FlickDurationChanged(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| p.gyro.flick.duration_ms = (v as u64).min(5000));
            Task::none()
        }
        AnalogMessage::FlickCooldownChanged(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| p.gyro.flick.cooldown_ms = (v as u64).min(10000));
            Task::none()
        }
        AnalogMessage::FlickMagnitudeChanged(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| p.gyro.flick.magnitude = v.clamp(0.0, 1.0));
            Task::none()
        }
        AnalogMessage::VirtualEnabled(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| p.gyro.virtual_gyro.enabled = v);
            Task::none()
        }
        AnalogMessage::VirtualSource(source) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| p.gyro.virtual_gyro.source = source);
            Task::none()
        }
        AnalogMessage::VirtualScaleChanged(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| p.gyro.virtual_gyro.scale_dps = v.clamp(1.0, 5000.0));
            Task::none()
        }
        AnalogMessage::VirtualInvertX(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| p.gyro.virtual_gyro.invert_x = v);
            Task::none()
        }
        AnalogMessage::VirtualInvertY(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| p.gyro.virtual_gyro.invert_y = v);
            Task::none()
        }
        AnalogMessage::NumberEditStarted(target) => start_number_edit(state, target),
        AnalogMessage::NumberTextChanged(text) => {
            change_number_text(state, text);
            Task::none()
        }
        AnalogMessage::SliderReleased => {
            if let Some(draft) = &mut state.draft {
                draft.commit_transient();
            }
            Task::none()
        }
        AnalogMessage::NumberSubmitted => {
            let task = submit_number_edit(state);
            if let Some(draft) = &mut state.draft {
                draft.commit_transient();
            }
            task
        }
    }
}

fn is_xinput(state: &FlyStation) -> bool {
    state
        .status
        .as_ref()
        .is_some_and(|s| s.device_kind == "xinput")
}

fn is_switch_pro(state: &FlyStation) -> bool {
    state
        .status
        .as_ref()
        .is_some_and(|s| s.device_kind == "switch-pro")
}

/// Подключён ли Sony-контроллер (DS4/DualSense/DualSense Edge).
fn is_sony(state: &FlyStation) -> bool {
    matches!(
        connected_kind(state),
        "dualshock4" | "dualsense" | "dualsense-edge"
    )
}

/// Подключён ли именно DualSense Edge (лепестки M1–M4).
fn is_sony_edge(state: &FlyStation) -> bool {
    connected_kind(state) == "dualsense-edge"
}

/// Тип подключённого геймпада из статуса сервиса ("" — нет устройства).
fn connected_kind(state: &FlyStation) -> &str {
    state
        .status
        .as_ref()
        .map(|s| s.device_kind.as_str())
        .unwrap_or("")
}

/// DeviceType из ответа 0xEC (None — ещё не ответил/не V1).
fn connected_device_type(state: &FlyStation) -> Option<u16> {
    state.device_info.as_ref().map(|i| i.device_type)
}

/// Возможности подключённого устройства с учётом модели V1.
fn capabilities(state: &FlyStation) -> adapter::Capabilities {
    state
        .backend
        .capabilities(connected_kind(state), connected_device_type(state))
}

/// Модель V1 по device info. None — это не flydigi-v1 или ответа ещё нет.
fn connected_v1_model(state: &FlyStation) -> Option<input_engine::V1Model> {
    if connected_kind(state) != "flydigi-v1" {
        return None;
    }
    connected_device_type(state).map(|t| input_engine::V1Model::from_device_type(t as u8))
}

/// Человекочитаемая модель подключённого геймпада для подписей.
fn connected_model_label(state: &FlyStation) -> &'static str {
    match connected_v1_model(state) {
        Some(model) => model.name(),
        None => input_engine::profile::device_label(connected_kind(state)),
    }
}

fn diagnostics_text(state: &FlyStation) -> String {
    let daemon = match &state.status {
        Some(s) => format!("сервис: pid {}, версия {}, протокол {}, uptime {} мс\nустройство: {}\nтип: {}\nпуть: {}\nкадры: {} Гц, p50/p95/max: {}/{}/{} мкс", s.pid, s.daemon_version, s.protocol_version, s.uptime_ms, if s.device_connected { "подключено" } else { "нет" }, if s.device_kind.is_empty() { "-" } else if s.device_connected { connected_model_label(state) } else { s.device_kind.as_str() }, s.device_path.as_deref().unwrap_or("-"), s.frames_hz, s.latency_p50_us, s.latency_p95_us, s.latency_max_us),
        None => format!("сервис недоступен: {}", state.error.as_deref().unwrap_or("нет ответа")),
    };
    let draft_info = match &state.draft {
        Some(d) => {
            let p = d.current();
            let validation = match p.validate() {
                Ok(()) => "валиден".to_string(),
                Err(e) => format!("ошибка валидации: {e}"),
            };
            format!(
                "черновик: {} ({}), несохранённых изменений: {}, комбо: {}, слоёв: {}",
                p.name,
                validation,
                d.is_dirty(),
                p.combos.len(),
                p.layers.len()
            )
        }
        None => "черновик не загружен".to_string(),
    };
    format!(
        "{daemon}\nактивный профиль: {}\n{draft_info}\nпрофилей известно: {}\nживое состояние: {}\nошибка активного профиля: {}\nошибка информации об устройстве: {}",
        state
            .profile_name
            .as_deref()
            .unwrap_or("не применён (см. ошибку ниже)"),
        state.profiles.len(),
        if state.live_state.is_some() {
            "есть"
        } else {
            "нет"
        },
        state.snapshot_profile_error.as_deref().unwrap_or("-"),
        state.snapshot_device_info_error.as_deref().unwrap_or("-")
    )
}

fn update_settings(state: &mut FlyStation, msg: SettingsMessage) -> Task<Message> {
    match msg {
        SettingsMessage::DarkTheme(v) => {
            state.app_settings.dark_theme = v;
            Task::none()
        }
        SettingsMessage::LiveMonitor(v) => {
            state.app_settings.live_monitor = v;
            Task::none()
        }
        SettingsMessage::Language(lang) => {
            state.app_settings.lang = lang;
            Task::none()
        }
        SettingsMessage::ReduceMotion(v) => {
            state.app_settings.reduce_motion = v;
            Task::none()
        }
        SettingsMessage::PollingRate(hz) => {
            Task::perform(state.backend.set_polling_rate(hz), Message::PollingRateDone)
        }
        SettingsMessage::Save => save_app_settings_task(state.app_settings.clone()),
        SettingsMessage::RefreshLog => {
            state.app_log = None;
            state.app_log_error = None;
            load_log_task()
        }
        SettingsMessage::ToggleLog => {
            state.app_log_open = !state.app_log_open;
            if state.app_log_open && state.app_log.is_none() && state.app_log_error.is_none() {
                return load_log_task();
            }
            Task::none()
        }
        SettingsMessage::InstallService => {
            if state.service_busy {
                return Task::none();
            }
            state.service_busy = true;
            Task::perform(service::install(), Message::ServiceOpDone)
        }
        SettingsMessage::RemoveService => {
            if state.service_busy {
                return Task::none();
            }
            state.service_busy = true;
            Task::perform(service::remove(), Message::ServiceOpDone)
        }
        SettingsMessage::StartService => {
            if state.service_busy || state.daemon_starting {
                return Task::none();
            }
            state.service_busy = true;
            Task::perform(service::start(), Message::ServiceOpDone)
        }
        SettingsMessage::StopService => {
            if state.service_busy {
                return Task::none();
            }
            state.service_busy = true;
            Task::perform(service::stop(), Message::ServiceOpDone)
        }
    }
}

fn update_combos(state: &mut FlyStation, msg: CombosMessage) -> Task<Message> {
    use input_engine::combos::ComboStep;
    match msg {
        CombosMessage::Select(idx) => {
            state.combo_selected = Some(idx);
            Task::none()
        }
        CombosMessage::StartRecording => start_macro_recording(state),
        CombosMessage::StopRecording => stop_macro_recording(state),
        CombosMessage::CancelRecording => cancel_macro_recording(state),
        CombosMessage::CaptureKey(idx, j) => {
            state.layout_key_capture = false;
            state.combo_key_capture = Some((idx, j));
            Task::none()
        }
        CombosMessage::CancelKeyCapture => {
            state.combo_key_capture = None;
            cancel_button_capture(state)
        }
        CombosMessage::KeyCaptured(code) => {
            let Some((idx, j)) = state.combo_key_capture.take() else {
                return Task::none();
            };
            if let Some(draft) = &mut state.draft {
                draft.edit(|p| {
                    if let Some(
                        ComboStep::PressKey { code: c } | ComboStep::ReleaseKey { code: c },
                    ) = p.combos.get_mut(idx).and_then(|c| c.steps.get_mut(j))
                    {
                        *c = code.clone();
                    }
                });
            }
            push_toast(state, format!("клавиша записана: {code}"));
            Task::none()
        }
        CombosMessage::CaptureButton(idx, j) => {
            if state
                .status
                .as_ref()
                .map(|s| s.device_connected)
                .unwrap_or(false)
            {
                state.combo_key_capture = None;
                state.combo_button_capture = None;
                state.combo_button_capture = Some((idx, j));
                state.combo_button_armed = false;
                state.combo_button_seq = 0;
                // Mute глушит вывод, первый запрос пропускает историю буфера.
                Task::batch([
                    macro_mute_task(&state.backend, true),
                    button_events_task(state, 0, true),
                ])
            } else {
                push_toast(
                    state,
                    "запись кнопки недоступна: устройство не подключено".into(),
                );
                Task::none()
            }
        }
        CombosMessage::CancelButtonCapture => {
            state.combo_button_capture = None;
            state.combo_button_armed = false;
            macro_mute_task(&state.backend, false)
        }
        CombosMessage::NumberEditStarted(target) => start_number_edit(state, target),
        CombosMessage::NumberTextChanged(text) => {
            change_number_text(state, text);
            Task::none()
        }
        CombosMessage::SliderReleased => {
            if let Some(draft) = &mut state.draft {
                draft.commit_transient();
            }
            Task::none()
        }
        CombosMessage::NumberSubmitted => {
            let task = submit_number_edit(state);
            if let Some(draft) = &mut state.draft {
                draft.commit_transient();
            }
            task
        }
        CombosMessage::AddCombo => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            let mut new_idx = 0usize;
            draft.edit(|p| {
                let mut n = p.combos.len() + 1;
                let mut name = format!("combo{n}");
                while p.combos.iter().any(|c| c.name == name) {
                    n += 1;
                    name = format!("combo{n}");
                }
                new_idx = p.combos.len();
                p.combos.push(input_engine::combos::Combo {
                    name,
                    steps: vec![
                        ComboStep::PressKey {
                            code: "KEY_R".into(),
                        },
                        ComboStep::Pause { ms: 100 },
                        ComboStep::ReleaseKey {
                            code: "KEY_R".into(),
                        },
                    ],
                    repeat: 1,
                });
            });
            state.combo_selected = Some(new_idx);
            Task::none()
        }
        CombosMessage::Delete(idx) => {
            state.combo_key_capture = None;
            let unmute_task = cancel_button_capture(state);
            state.number_edit = None;
            let Some((name, used)) = state.draft.as_ref().and_then(|d| {
                let p = d.current();
                let c = p.combos.get(idx)?;
                let used = p
                    .layers
                    .iter()
                    .flat_map(|l| l.map.values())
                    .any(|a| matches!(a, Action::Combo { name: n } if n == &c.name));
                Some((c.name.clone(), used))
            }) else {
                return Task::none();
            };
            if used {
                push_toast(
                    state,
                    format!(
                        "комбо {name} используется в раскладке — сначала уберите действие Combo"
                    ),
                );
                return Task::none();
            }
            if let Some(draft) = &mut state.draft {
                draft.edit(|p| {
                    if idx < p.combos.len() {
                        p.combos.remove(idx);
                    }
                });
            }
            if state.combo_selected == Some(idx) {
                state.combo_selected = None;
            }
            unmute_task
        }
        CombosMessage::NameChanged(idx, s) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(combo) = p.combos.get_mut(idx) {
                    let old = combo.name.clone();
                    combo.name = s.clone();
                    for layer in &mut p.layers {
                        for action in layer.map.values_mut() {
                            if let Action::Combo { name } = action {
                                if *name == old {
                                    *name = s.clone();
                                }
                            }
                        }
                    }
                }
            });
            Task::none()
        }
        CombosMessage::RepeatChanged(idx, v) => {
            if matches!(state.number_edit.as_ref().map(|e| &e.target), Some(NumberTarget::ComboRepeat(i)) if *i == idx)
            {
                state.number_edit = None;
            }
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| {
                if let Some(c) = p.combos.get_mut(idx) {
                    c.repeat = v.min(input_engine::combos::MAX_COMBO_REPEAT);
                }
            });
            Task::none()
        }
        CombosMessage::AddStep(idx, kind) => {
            let step = combos::default_step(kind);
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(c) = p.combos.get_mut(idx) {
                    c.steps.push(step);
                }
            });
            Task::none()
        }
        CombosMessage::DeleteStep(idx, j) => {
            state.combo_key_capture = None;
            let unmute_task = cancel_button_capture(state);
            state.number_edit = None;
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(c) = p.combos.get_mut(idx) {
                    if j < c.steps.len() {
                        c.steps.remove(j);
                    }
                }
            });
            unmute_task
        }
        CombosMessage::MoveStepUp(idx, j) => {
            state.combo_key_capture = None;
            let unmute_task = cancel_button_capture(state);
            state.number_edit = None;
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(c) = p.combos.get_mut(idx) {
                    if j > 0 && j < c.steps.len() {
                        c.steps.swap(j - 1, j);
                    }
                }
            });
            unmute_task
        }
        CombosMessage::MoveStepDown(idx, j) => {
            state.combo_key_capture = None;
            let unmute_task = cancel_button_capture(state);
            state.number_edit = None;
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(c) = p.combos.get_mut(idx) {
                    if j + 1 < c.steps.len() {
                        c.steps.swap(j, j + 1);
                    }
                }
            });
            unmute_task
        }
        CombosMessage::StepTargetChanged(idx, j, s) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(step) = p.combos.get_mut(idx).and_then(|c| c.steps.get_mut(j)) {
                    match step {
                        ComboStep::PressButton { code }
                        | ComboStep::ReleaseButton { code }
                        | ComboStep::PressKey { code }
                        | ComboStep::ReleaseKey { code } => *code = s,
                        ComboStep::PressMouse { button } | ComboStep::ReleaseMouse { button } => {
                            *button = s
                        }
                        _ => {}
                    }
                }
            });
            Task::none()
        }
        CombosMessage::StepNumberChanged(idx, j, v) => {
            if matches!(state.number_edit.as_ref().map(|e| &e.target), Some(NumberTarget::ComboStep(i, k)) if *i == idx && *k == j)
            {
                state.number_edit = None;
            }
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit_transient(|p| {
                if let Some(step) = p.combos.get_mut(idx).and_then(|c| c.steps.get_mut(j)) {
                    match step {
                        ComboStep::Pause { ms } => {
                            *ms = v.min(input_engine::combos::MAX_COMBO_PAUSE_MS)
                        }
                        ComboStep::Rumble { duration_ms, .. } => *duration_ms = v.min(10_000),
                        _ => {}
                    }
                }
            });
            Task::none()
        }
    }
}

fn update_radial(state: &mut FlyStation, msg: RadialMessage) -> Task<Message> {
    match msg {
        RadialMessage::Select(idx) => {
            state.radial_selected = Some(idx);
            Task::none()
        }
        RadialMessage::AddMenu => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            let mut new_idx = 0usize;
            draft.edit(|p| {
                let mut n = p.radial_menus.len() + 1;
                let mut name = format!("radial{n}");
                while p.radial_menus.iter().any(|m| m.name == name) {
                    n += 1;
                    name = format!("radial{n}");
                }
                new_idx = p.radial_menus.len();
                p.radial_menus.push(input_engine::profile::RadialMenu {
                    name,
                    sectors: vec![
                        input_engine::profile::RadialSector {
                            label: "Вверх".into(),
                            target: "key:KEY_W".into(),
                        },
                        input_engine::profile::RadialSector {
                            label: "Вправо".into(),
                            target: "key:KEY_D".into(),
                        },
                        input_engine::profile::RadialSector {
                            label: "Вниз".into(),
                            target: "key:KEY_S".into(),
                        },
                        input_engine::profile::RadialSector {
                            label: "Влево".into(),
                            target: "key:KEY_A".into(),
                        },
                    ],
                });
            });
            state.radial_selected = Some(new_idx);
            Task::none()
        }
        RadialMessage::Delete(idx) => {
            let Some((name, used)) = state.draft.as_ref().and_then(|d| {
                let p = d.current();
                let m = p.radial_menus.get(idx)?;
                let used = p
                    .layers
                    .iter()
                    .flat_map(|l| l.map.values())
                    .any(|a| matches!(a, Action::Radial { menu } if menu == &m.name));
                Some((m.name.clone(), used))
            }) else {
                return Task::none();
            };
            if used {
                push_toast(
                    state,
                    format!(
                        "radial-меню {name} используется в раскладке — сначала уберите действие Radial"
                    ),
                );
                return Task::none();
            }
            if let Some(draft) = &mut state.draft {
                draft.edit(|p| {
                    if idx < p.radial_menus.len() {
                        p.radial_menus.remove(idx);
                    }
                });
            }
            if state.radial_selected == Some(idx) {
                state.radial_selected = None;
            }
            Task::none()
        }
        RadialMessage::NameChanged(idx, s) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(menu) = p.radial_menus.get_mut(idx) {
                    let old = menu.name.clone();
                    menu.name = s.clone();
                    for layer in &mut p.layers {
                        for action in layer.map.values_mut() {
                            if let Action::Radial { menu: m } = action {
                                if *m == old {
                                    *m = s.clone();
                                }
                            }
                        }
                    }
                }
            });
            Task::none()
        }
        RadialMessage::AddSector(idx) => {
            let full = state
                .draft
                .as_ref()
                .and_then(|d| d.current().radial_menus.get(idx))
                .map(|m| m.sectors.len() >= input_engine::profile::MAX_RADIAL_SECTORS)
                .unwrap_or(true);
            if full {
                push_toast(
                    state,
                    format!(
                        "секторов не больше {}",
                        input_engine::profile::MAX_RADIAL_SECTORS
                    ),
                );
                return Task::none();
            }
            if let Some(draft) = &mut state.draft {
                draft.edit(|p| {
                    if let Some(m) = p.radial_menus.get_mut(idx) {
                        let n = m.sectors.len() + 1;
                        m.sectors.push(radial::default_sector(n));
                    }
                });
            }
            Task::none()
        }
        RadialMessage::DeleteSector(idx, j) => {
            let minimal = state
                .draft
                .as_ref()
                .and_then(|d| d.current().radial_menus.get(idx))
                .map(|m| m.sectors.len() <= input_engine::profile::MIN_RADIAL_SECTORS)
                .unwrap_or(true);
            if minimal {
                push_toast(
                    state,
                    format!(
                        "секторов не меньше {}",
                        input_engine::profile::MIN_RADIAL_SECTORS
                    ),
                );
                return Task::none();
            }
            if let Some(draft) = &mut state.draft {
                draft.edit(|p| {
                    if let Some(m) = p.radial_menus.get_mut(idx) {
                        if j < m.sectors.len() {
                            m.sectors.remove(j);
                        }
                    }
                });
            }
            Task::none()
        }
        RadialMessage::MoveSectorUp(idx, j) => {
            if let Some(draft) = &mut state.draft {
                draft.edit(|p| {
                    if let Some(m) = p.radial_menus.get_mut(idx) {
                        if j > 0 && j < m.sectors.len() {
                            m.sectors.swap(j - 1, j);
                        }
                    }
                });
            }
            Task::none()
        }
        RadialMessage::MoveSectorDown(idx, j) => {
            if let Some(draft) = &mut state.draft {
                draft.edit(|p| {
                    if let Some(m) = p.radial_menus.get_mut(idx) {
                        if j + 1 < m.sectors.len() {
                            m.sectors.swap(j, j + 1);
                        }
                    }
                });
            }
            Task::none()
        }
        RadialMessage::SectorLabelChanged(idx, j, s) => {
            if let Some(draft) = &mut state.draft {
                draft.edit(|p| {
                    if let Some(sector) = p
                        .radial_menus
                        .get_mut(idx)
                        .and_then(|m| m.sectors.get_mut(j))
                    {
                        sector.label = s;
                    }
                });
            }
            Task::none()
        }
        RadialMessage::SectorTargetKindChanged(idx, j, kind) => {
            if kind == radial::SectorTargetKind::Combo
                && state
                    .draft
                    .as_ref()
                    .map(|d| d.current().combos.is_empty())
                    .unwrap_or(true)
            {
                push_toast(
                    state,
                    "в профиле нет макросов — сначала создайте макрос".into(),
                );
                return Task::none();
            }
            if let Some(draft) = &mut state.draft {
                draft.edit(|p| {
                    let target = radial::default_sector_target(kind, p);
                    if let Some(sector) = p
                        .radial_menus
                        .get_mut(idx)
                        .and_then(|m| m.sectors.get_mut(j))
                    {
                        sector.target = target;
                    }
                });
            }
            Task::none()
        }
        RadialMessage::SectorTargetValueChanged(idx, j, v) => {
            if let Some(draft) = &mut state.draft {
                draft.edit(|p| {
                    if let Some(sector) = p
                        .radial_menus
                        .get_mut(idx)
                        .and_then(|m| m.sectors.get_mut(j))
                    {
                        sector.target = match radial::sector_target_kind(&sector.target) {
                            radial::SectorTargetKind::Key => format!("key:{v}"),
                            radial::SectorTargetKind::Button => format!("button:{v}"),
                            radial::SectorTargetKind::Mouse => format!("mouse:{v}"),
                            radial::SectorTargetKind::Combo => format!("combo:{v}"),
                        };
                    }
                });
            }
            Task::none()
        }
    }
}

fn update_rumble(state: &mut FlyStation, msg: RumbleMessage) -> Task<Message> {
    match msg {
        RumbleMessage::LeftChanged(v) => {
            state.rumble_left = v.clamp(0.0, 255.0);
            Task::none()
        }
        RumbleMessage::RightChanged(v) => {
            state.rumble_right = v.clamp(0.0, 255.0);
            Task::none()
        }
        RumbleMessage::LeftTriggerChanged(v) => {
            state.rumble_left_trigger = v.clamp(0.0, 255.0);
            Task::none()
        }
        RumbleMessage::RightTriggerChanged(v) => {
            state.rumble_right_trigger = v.clamp(0.0, 255.0);
            Task::none()
        }
        RumbleMessage::DurationChanged(v) => {
            state.rumble_duration_ms = v.clamp(100.0, 5000.0);
            Task::none()
        }
        RumbleMessage::LevelChanged(v) => {
            if let Some(draft) = &mut state.draft {
                draft.edit(|p| {
                    p.rumble_level = v.clamp(0.0, 100.0) as u8;
                });
            }
            Task::none()
        }
        RumbleMessage::Test => {
            // Тест сразу учитывает уровень черновика, чтобы ползунок
            // был слышен до «Применить»; игровую FF масштабирует
            // микшер демона по уровню применённого профиля.
            let level = state
                .draft
                .as_ref()
                .map(|d| d.current().rumble_level)
                .unwrap_or(100) as f32
                / 100.0;
            let scale = |v: f32| (v * level).round().clamp(0.0, 255.0) as u8;
            Task::perform(
                state.backend.send_rumble(
                    scale(state.rumble_left),
                    scale(state.rumble_right),
                    scale(state.rumble_left_trigger),
                    scale(state.rumble_right_trigger),
                    state.rumble_duration_ms as u64,
                ),
                Message::RumbleTestDone,
            )
        }
        RumbleMessage::Stop => Task::perform(
            state.backend.send_rumble(0, 0, 0, 0, 100),
            Message::RumbleTestDone,
        ),
        RumbleMessage::NumberEditStarted(target) => start_number_edit(state, target),
        RumbleMessage::NumberTextChanged(text) => {
            change_number_text(state, text);
            Task::none()
        }
        RumbleMessage::NumberSubmitted => submit_number_edit(state),
    }
}

fn update_device(state: &mut FlyStation, msg: DeviceMessage) -> Task<Message> {
    match msg {
        DeviceMessage::RefreshLed => {
            state.led_summary = None;
            state.led_error = None;
            led_task(state, true, true)
        }
        DeviceMessage::RefreshDevice => {
            state.device_summary = None;
            state.device_error = None;
            device_config_task(state, true, true)
        }
        DeviceMessage::ColorChanged(s) => {
            // HEX и каналы R/G/B синхронны: валидный HEX обновляет каналы.
            // Невалидный HEX показываем ошибкой, а не молча оставляем
            // старый цвет (аудит этап 4).
            match device::parse_hex_color(&s) {
                Ok(rgb) => {
                    state.led_rgb = rgb;
                    state.led_color_text = device::rgb_to_hex(rgb);
                    state.led_error = None;
                }
                Err(e) => {
                    state.led_color_text = s;
                    state.led_error = Some(e);
                }
            }
            Task::none()
        }
        DeviceMessage::RgbChanged(ch, v) => {
            if ch < 3 {
                state.led_rgb[ch] = v.clamp(0.0, 255.0) as u8;
                state.led_color_text = device::rgb_to_hex(state.led_rgb);
                state.led_error = None;
            }
            Task::none()
        }
        DeviceMessage::BrightnessChanged(v) => {
            state.led_brightness = v.clamp(0.0, 100.0);
            Task::none()
        }
        DeviceMessage::SpeedChanged(v) => {
            state.led_speed = v.clamp(0.0, 100.0);
            Task::none()
        }
        DeviceMessage::ApplySteady => {
            // Невалидный HEX в поле не должен молча записывать старый цвет.
            if let Err(e) = device::parse_hex_color(&state.led_color_text) {
                state.led_error = Some(e.clone());
                push_toast(
                    state,
                    format!("запись LED отменена: {e} — исправьте HEX или выберите цвет"),
                );
                return Task::none();
            }
            state.device_busy = true;
            let rgb = state.led_rgb;
            let brightness = state.led_brightness as u8;
            Task::perform(
                state.backend.set_led_steady(rgb, Some(brightness)),
                Message::LedWriteDone,
            )
        }
        DeviceMessage::ApplyStreamlined => {
            state.device_busy = true;
            // UI-шкала 0..100 → loop_time устройства (минимум = бывшие 50).
            let speed = 100u8.saturating_sub(device::speed_to_loop_time(state.led_speed));
            let brightness = state.led_brightness as u8;
            Task::perform(
                state.backend.set_led_streamlined(speed, Some(brightness)),
                Message::LedWriteDone,
            )
        }
        DeviceMessage::ApplyOff => {
            state.device_busy = true;
            Task::perform(
                state.backend.set_led_steady([0, 0, 0], Some(0)),
                Message::LedWriteDone,
            )
        }
        DeviceMessage::NumberEditStarted(target) => start_number_edit(state, target),
        DeviceMessage::NumberTextChanged(text) => {
            change_number_text(state, text);
            Task::none()
        }
        DeviceMessage::NumberSubmitted => submit_number_edit(state),
    }
}

fn update_motion(state: &mut FlyStation, msg: MotionMessage) -> Task<Message> {
    match msg {
        MotionMessage::ResetVader4Pro => {
            if state.draft.is_some() {
                if let Some(draft) = &mut state.draft {
                    draft.edit(|p| {
                        p.gyro.invert_x = true;
                        p.gyro.invert_y = true;
                        p.gyro.sensitivity_x = 6.0;
                        p.gyro.sensitivity_y = 6.0;
                    });
                }
                sync_motion_from_draft(state);
                push_toast(
                    state,
                    "сброшено к значениям Vader 4 Pro в черновике — примените изменения".into(),
                );
                return Task::none();
            }
            if let Some(mut settings) = state.motion.clone() {
                settings.gyro.invert_x = true;
                settings.gyro.invert_y = true;
                settings.gyro.sensitivity_x = 6.0;
                settings.gyro.sensitivity_y = 6.0;
                return save_task(
                    &state.backend,
                    settings,
                    "сброшено к значениям Vader 4 Pro".into(),
                );
            }
            Task::none()
        }
        MotionMessage::NumberEditStarted(target) => start_number_edit(state, target),
        MotionMessage::NumberTextChanged(text) => {
            change_number_text(state, text);
            Task::none()
        }
        MotionMessage::SliderReleased => {
            if let Some(draft) = &mut state.draft {
                draft.commit_transient();
            }
            Task::none()
        }
        MotionMessage::NumberSubmitted => {
            let task = submit_number_edit(state);
            if let Some(draft) = &mut state.draft {
                draft.commit_transient();
            }
            task
        }
        other => {
            let msg_for_draft = other.clone();
            // Слайдеры и текстовые поля идут сериями: transient, коммит
            // по отпусканию слайдера или следующей дискретной правке.
            let transient = matches!(
                msg_for_draft,
                MotionMessage::GyroSensitivityX(_)
                    | MotionMessage::GyroSensitivityY(_)
                    | MotionMessage::GyroDeadzone(_)
                    | MotionMessage::GyroSmoothing(_)
                    | MotionMessage::MouseStickSensitivity(_)
                    | MotionMessage::MouseStickDecay(_)
            );
            let FlyStation {
                motion,
                mouse_sensitivity_text,
                decay_text,
                ..
            } = state;
            if let Some(m) = motion {
                apply_motion_message(m, mouse_sensitivity_text, decay_text, other);
            }
            if let Some(draft) = &mut state.draft {
                let apply = |profile: &mut Profile| {
                    let mut settings = MotionSettings::from(&*profile);
                    apply_motion_to_settings(&mut settings, msg_for_draft);
                    profile.gyro = settings.gyro;
                    profile.stick_to_mouse = settings.stick_to_mouse;
                    profile.mouse_to_stick = settings.mouse_to_stick;
                };
                if transient {
                    draft.edit_transient(apply);
                } else {
                    draft.edit(apply);
                }
            }
            Task::none()
        }
    }
}

/// Применить сообщение страницы движения к MotionSettings без
/// текстовых полей ввода (для черновика профиля).
fn apply_motion_to_settings(m: &mut MotionSettings, msg: MotionMessage) {
    match msg {
        MotionMessage::GyroEnabled(v) => m.gyro.enabled = v,
        MotionMessage::GyroTarget(v) => m.gyro.target = v,
        MotionMessage::GyroInvertX(v) => m.gyro.invert_x = v,
        MotionMessage::GyroInvertY(v) => m.gyro.invert_y = v,
        MotionMessage::GyroInvertZ(v) => m.gyro.invert_z = v,
        MotionMessage::GyroSensitivityX(v) => m.gyro.sensitivity_x = v,
        MotionMessage::GyroSensitivityY(v) => m.gyro.sensitivity_y = v,
        MotionMessage::GyroDeadzone(v) => m.gyro.deadzone_dps = v,
        MotionMessage::GyroSmoothing(v) => m.gyro.smoothing = v,
        MotionMessage::MouseStickEnabled(v) => m.mouse_to_stick.enabled = v,
        MotionMessage::MouseStickInvertX(v) => m.mouse_to_stick.invert_x = v,
        MotionMessage::MouseStickInvertY(v) => m.mouse_to_stick.invert_y = v,
        MotionMessage::MouseStickSensitivity(s) => {
            // Числовое поле: только finite, кламп по лимитам движка
            // (mouse_to_stick::is_valid), nan/inf/-5 не проходят.
            if let Ok(v) = s.parse::<f32>() {
                if v.is_finite() {
                    m.mouse_to_stick.sensitivity = v.clamp(0.0001, 0.1);
                }
            }
        }
        MotionMessage::MouseStickDecay(s) => {
            if let Ok(v) = s.parse::<u64>() {
                m.mouse_to_stick.decay_ms = v.min(10_000);
            }
        }
        MotionMessage::ResetVader4Pro | MotionMessage::SliderReleased => {}
        // Ручной ввод чисел обрабатывается в update_motion до этих
        // helper-ов; сюда не попадает.
        MotionMessage::NumberEditStarted(_)
        | MotionMessage::NumberTextChanged(_)
        | MotionMessage::NumberSubmitted => {}
    }
}

fn apply_motion_message(
    m: &mut MotionSettings,
    mouse_sensitivity_text: &mut String,
    decay_text: &mut String,
    msg: MotionMessage,
) {
    match msg {
        MotionMessage::GyroEnabled(v) => m.gyro.enabled = v,
        MotionMessage::GyroTarget(v) => m.gyro.target = v,
        MotionMessage::GyroInvertX(v) => m.gyro.invert_x = v,
        MotionMessage::GyroInvertY(v) => m.gyro.invert_y = v,
        MotionMessage::GyroInvertZ(v) => m.gyro.invert_z = v,
        MotionMessage::GyroSensitivityX(v) => m.gyro.sensitivity_x = v,
        MotionMessage::GyroSensitivityY(v) => m.gyro.sensitivity_y = v,
        MotionMessage::GyroDeadzone(v) => m.gyro.deadzone_dps = v,
        MotionMessage::GyroSmoothing(v) => m.gyro.smoothing = v,
        MotionMessage::MouseStickEnabled(v) => m.mouse_to_stick.enabled = v,
        MotionMessage::MouseStickInvertX(v) => m.mouse_to_stick.invert_x = v,
        MotionMessage::MouseStickInvertY(v) => m.mouse_to_stick.invert_y = v,
        MotionMessage::MouseStickSensitivity(s) => {
            *mouse_sensitivity_text = s.clone();
            if let Ok(v) = s.parse::<f32>() {
                if v.is_finite() {
                    m.mouse_to_stick.sensitivity = v.clamp(0.0001, 0.1);
                }
            }
        }
        MotionMessage::MouseStickDecay(s) => {
            *decay_text = s.clone();
            if let Ok(v) = s.parse::<u64>() {
                m.mouse_to_stick.decay_ms = v.min(10_000);
            }
        }
        MotionMessage::ResetVader4Pro | MotionMessage::SliderReleased => {}
        // Ручной ввод чисел обрабатывается в update_motion до этих
        // helper-ов; сюда не попадает.
        MotionMessage::NumberEditStarted(_)
        | MotionMessage::NumberTextChanged(_)
        | MotionMessage::NumberSubmitted => {}
    }
}

fn section_icon(section: NavSection) -> Icon {
    match section {
        NavSection::Device => Icon::Mapping,
        NavSection::Buttons => Icon::Buttons,
        NavSection::Sticks => Icon::Sticks,
        NavSection::Triggers => Icon::Triggers,
        NavSection::Gyro => Icon::Gyro,
        NavSection::Macros => Icon::Macros,
        NavSection::Rumble => Icon::Rumble,
        NavSection::Light => Icon::Light,
        NavSection::Profiles => Icon::Profiles,
        NavSection::Tester => Icon::Tester,
        NavSection::Settings => Icon::Settings,
    }
}

fn section_label(lang: Lang, section: NavSection) -> &'static str {
    let key = match section {
        NavSection::Device => "nav_device",
        NavSection::Buttons => "nav_buttons",
        NavSection::Sticks => "nav_sticks",
        NavSection::Triggers => "nav_triggers",
        NavSection::Gyro => "nav_gyro",
        NavSection::Macros => "nav_macros",
        NavSection::Rumble => "nav_rumble",
        NavSection::Light => "nav_light",
        NavSection::Profiles => "nav_profiles",
        NavSection::Tester => "nav_tester",
        NavSection::Settings => "nav_settings",
    };
    i18n::t(lang, key)
}

/// Бейдж секции: «•» несохранённое (dirty), «!» конфликт маппинга,
/// счётчик макросов. Пусто — секции без бейджа.
fn section_badge(state: &FlyStation, section: NavSection) -> String {
    let dirty = state.draft.as_ref().map(|d| d.is_dirty()).unwrap_or(false);
    match section {
        NavSection::Buttons => {
            if let Some(draft) = &state.draft {
                let profile = draft.current();
                let layer_name = layout_layer_name(state);
                if let Some(layer) = profile
                    .layers
                    .iter()
                    .find(|l| l.name == layer_name)
                    .or(profile.layers.first())
                {
                    if !layout::find_conflicts(profile, layer).is_empty() {
                        return "!".to_string();
                    }
                }
            }
            if dirty {
                "•".to_string()
            } else {
                String::new()
            }
        }
        NavSection::Macros => state
            .draft
            .as_ref()
            .map(|d| d.current().combos.len().to_string())
            .unwrap_or_default(),
        NavSection::Rumble | NavSection::Sticks | NavSection::Triggers | NavSection::Gyro => {
            if dirty {
                "•".to_string()
            } else {
                String::new()
            }
        }
        _ => String::new(),
    }
}

/// Кнопка секции сайдбара: одинаковая ширина, векторный значок,
/// фокус-кольцо 2px при геймпад-фокусе, бейдж справа.
fn section_button(
    state: &FlyStation,
    section: NavSection,
    rail: bool,
) -> Element<'static, Message> {
    let lang = state.app_settings.lang;
    let active = section_is_active(state, section);
    let sections = nav_sections(state);
    let focused = sections.get(state.nav_focus) == Some(&section);
    let badge = section_badge(state, section);
    let mut content = row![icon::icon(
        section_icon(section),
        16.0,
        if active { Tone::Accent } else { Tone::Muted },
    ),]
    .spacing(8)
    .align_y(Alignment::Center);
    if !rail {
        content = content.push(text(section_label(lang, section)).size(13));
        if !badge.is_empty() {
            content = content
                .push(iced::widget::horizontal_space().width(Length::Fill))
                .push(
                    text(badge.clone())
                        .size(11)
                        .font(theme::MONO)
                        .style(if badge == "!" {
                            theme::danger_style
                        } else {
                            theme::accent_style
                        }),
                );
        }
    }
    button(content)
        .width(Length::Fill)
        .padding(if rail { [8, 0] } else { [8, 12] })
        .style(theme::nav_style_focused(active, focused))
        .on_press(Message::ActivateSection(section))
        .into()
}

fn app_chip(label: String, active: bool, msg: Message) -> Element<'static, Message> {
    button(text(label).size(13))
        .style(theme::chip_style(active))
        .padding([5, 12])
        .on_press(msg)
        .into()
}

/// Чип прогрессивного раскрытия с векторным шевроном (глифы ▾/▸
/// шрифт iced не содержит — рисовались пустыми квадратами).
fn disclosure_chip(label: &'static str, open: bool, msg: Message) -> Element<'static, Message> {
    button(
        row![
            text(label).size(13),
            icon::icon(
                if open {
                    Icon::ChevronDown
                } else {
                    Icon::ChevronRight
                },
                12.0,
                if open { Tone::Accent } else { Tone::Text },
            ),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .style(theme::chip_style(open))
    .padding([5, 12])
    .on_press(msg)
    .into()
}

/// Строка профиля (вкладка «Профили», правая колонка): имя
/// применённого профиля, индикатор черновика и выходной стандарт.
/// Длинный текст ошибки сюда не кладётся (раньше он сжимался в
/// вертикальную полосу и ломал чипы «Выход»): вместо него — короткое
/// «не применён» в строке и приглушённая строка ошибки под ней.
fn profile_info_row(state: &FlyStation) -> Element<'_, Message> {
    let dirty = state.draft.as_ref().map(|d| d.is_dirty()).unwrap_or(false);
    let applied = state.profile_name.clone();
    let name_text = applied.clone().unwrap_or_else(|| "не применён".to_string());
    let mut info = row![
        text("Профиль").size(12).style(theme::muted_style),
        text(name_text).size(14).width(Length::FillPortion(2)),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    if dirty {
        info = info.push(
            row![
                icon::dot(theme::WARNING, 8.0),
                text("изменён")
                    .size(12)
                    .style(|_| iced::widget::text::Style {
                        color: Some(theme::WARNING),
                    }),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        );
    }
    if let Some(draft) = &state.draft {
        let output = draft.current().output_device.as_str();
        info = info.push(text("Выход").size(12).style(theme::muted_style));
        info = info.push(app_chip(
            "XInput".to_string(),
            output == "xinput",
            Message::SetOutputDevice("xinput".to_string()),
        ));
        info = info.push(app_chip(
            "Switch Pro".to_string(),
            output == "switch-pro",
            Message::SetOutputDevice("switch-pro".to_string()),
        ));
        info = info.push(app_chip(
            "Родной".to_string(),
            output == "native",
            Message::SetOutputDevice("native".to_string()),
        ));
    }
    let mut col = column![info.wrap()].spacing(4);
    if applied.is_none() {
        if let Some(err) = &state.snapshot_profile_error {
            col = col.push(
                text(err.clone())
                    .size(11)
                    .style(theme::faint_style)
                    .width(Length::Fill),
            );
        }
    }
    col.into()
}

/// Топбар (56px, редизайн): лого → устройство → профиль (комбо
/// со списком демона) → индикатор применённости → Undo/Redo →
/// Тестер → пауза вывода → палитра команд (Ctrl+K).
fn topbar(state: &FlyStation) -> Element<'_, Message> {
    let lang = state.app_settings.lang;
    let rail = state.window_width < 900.0;
    // Профиль: список имён демона; выбор применяет профиль целиком.
    let names: Vec<String> = state.profiles.iter().map(|p| p.name.clone()).collect();
    let current_name = state
        .profile_name
        .clone()
        .or_else(|| state.draft.as_ref().map(|d| d.current().name.clone()));
    let profile_pick = pick_list(names.clone(), current_name.clone(), |name: String| {
        let stem = state
            .profiles
            .iter()
            .find(|p| p.name == name)
            .map(|p| p.stem.clone())
            .unwrap_or_else(|| name.clone());
        Message::Profiles(ProfilesMessage::Apply(stem))
    })
    .placeholder("Профиль…")
    .padding([6, 10]);
    let dirty = state.draft.as_ref().map(|d| d.is_dirty()).unwrap_or(false);
    let applied_text = if dirty {
        format!(
            "● {} {}",
            state.draft.as_ref().map(|d| d.diff_count()).unwrap_or(0),
            if lang == Lang::En {
                "changes"
            } else {
                "изменений"
            }
        )
    } else {
        i18n::t(lang, "changes_saved").to_string()
    };
    let mut undo_btn = button(icon::icon(Icon::Undo, 14.0, Tone::Text))
        .style(theme::ghost_style)
        .padding([6, 8]);
    if state.draft.as_ref().map(|d| d.can_undo()).unwrap_or(false) {
        undo_btn = undo_btn.on_press(Message::DraftUndo);
    }
    let mut redo_btn = button(icon::icon(Icon::Redo, 14.0, Tone::Text))
        .style(theme::ghost_style)
        .padding([6, 8]);
    if state.draft.as_ref().map(|d| d.can_redo()).unwrap_or(false) {
        redo_btn = redo_btn.on_press(Message::DraftRedo);
    }
    let pause_active = state.output_muted;
    let mut row = row![]
        .spacing(10)
        .align_y(Alignment::Center)
        .push(
            row![
                icon::icon(Icon::Mapping, 20.0, Tone::Accent),
                text("FlyStation").size(16).style(theme::accent_style),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .push(
            button(text(device_chip_text(state)).size(theme::T_SMALL))
                .style(theme::chip_style(false))
                .padding([6, 10])
                .on_press(Message::ActivateSection(NavSection::Device)),
        );
    if !rail {
        row = row
            .push(profile_pick.width(Length::Fixed(200.0)))
            .push(
                text(applied_text)
                    .size(12)
                    .font(theme::MONO)
                    .style(if dirty {
                        theme::warning_style
                    } else {
                        theme::success_style
                    }),
            )
            .push(undo_btn)
            .push(redo_btn)
            .push(iced::widget::horizontal_space().width(Length::Fill))
            .push(
                button(text(i18n::t(lang, "nav_tester")).size(12))
                    .style(theme::chip_style(
                        state.mapping_panel == MappingPanel::Tester && state.page == Page::Mapping,
                    ))
                    .padding([6, 12])
                    .on_press(Message::ActivateSection(NavSection::Tester)),
            )
            .push(
                button(
                    row![
                        icon::icon(
                            Icon::Pause,
                            13.0,
                            if pause_active {
                                Tone::Accent
                            } else {
                                Tone::Muted
                            }
                        ),
                        text(i18n::t(lang, "pause_output")).size(12),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .style(theme::chip_style(pause_active))
                .padding([6, 12])
                .on_press(Message::ToggleOutputPause),
            )
            .push(
                button(
                    row![
                        icon::icon(Icon::Search, 13.0, Tone::Muted),
                        text("Ctrl+K").size(12).font(theme::MONO),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .style(theme::ghost_style)
                .padding([6, 10])
                .on_press(Message::TogglePalette),
            );
    } else {
        row = row
            .push(iced::widget::horizontal_space().width(Length::Fill))
            .push(undo_btn)
            .push(
                button(icon::icon(Icon::Pause, 14.0, Tone::Muted))
                    .style(theme::chip_style(pause_active))
                    .padding([6, 8])
                    .on_press(Message::ToggleOutputPause),
            )
            .push(
                button(icon::icon(Icon::Search, 14.0, Tone::Muted))
                    .style(theme::ghost_style)
                    .padding([6, 8])
                    .on_press(Message::TogglePalette),
            );
    }
    container(row)
        .style(theme::card_style)
        .height(Length::Fixed(theme::TOPBAR_H))
        .width(Length::Fill)
        .padding([0, 14])
        .align_y(iced::Alignment::Center)
        .into()
}

/// Командная палитра (Ctrl+K): поиск по действиям оболочки,
/// запуск — кликом; Esc/Ctrl+K закрывают (см. palette_key_event).
fn palette_panel(state: &FlyStation) -> Element<'_, Message> {
    let lang = state.app_settings.lang;
    let query = state.palette_query.to_lowercase();
    let all: [(PaletteAction, &str, &str); 18] = [
        (PaletteAction::GoDevice, "Устройство", "Device"),
        (PaletteAction::GoButtons, "Кнопки", "Buttons"),
        (PaletteAction::GoSticks, "Стики", "Sticks"),
        (PaletteAction::GoTriggers, "Триггеры", "Triggers"),
        (PaletteAction::GoGyro, "Гироскоп", "Gyro"),
        (PaletteAction::GoMacros, "Макросы", "Macros"),
        (PaletteAction::GoRumble, "Вибрация", "Rumble"),
        (PaletteAction::GoLight, "Подсветка", "Lighting"),
        (PaletteAction::GoProfiles, "Профили", "Profiles"),
        (PaletteAction::GoSettings, "Настройки", "Settings"),
        (PaletteAction::GoTester, "Тестер ввода", "Input tester"),
        (PaletteAction::Apply, "Применить профиль", "Apply profile"),
        (
            PaletteAction::SaveProfile,
            "Сохранить профиль в файл",
            "Save profile to file",
        ),
        (
            PaletteAction::Discard,
            "Сбросить изменения",
            "Discard changes",
        ),
        (PaletteAction::Undo, "Отменить правку", "Undo edit"),
        (PaletteAction::Redo, "Вернуть правку", "Redo edit"),
        (PaletteAction::TogglePause, "Пауза вывода", "Pause output"),
        (
            PaletteAction::Refresh,
            "Обновить состояние",
            "Refresh state",
        ),
    ];
    let mut list = column![].spacing(2);
    let mut shown = 0usize;
    for (action, ru, en) in all {
        let label = if lang == Lang::En { en } else { ru };
        if !query.is_empty()
            && !label.to_lowercase().contains(&query)
            && !ru.to_lowercase().contains(&query)
            && !en.to_lowercase().contains(&query)
        {
            continue;
        }
        shown += 1;
        list = list.push(
            button(text(label.to_string()).size(theme::T_BODY))
                .width(Length::Fill)
                .style(theme::ghost_style)
                .padding([7, 12])
                .on_press(Message::PaletteRun(action)),
        );
    }
    if shown == 0 {
        list = list.push(text("Ничего не найдено").size(12).style(theme::muted_style));
    }
    let card = container(
        column![
            text_input(i18n::t(lang, "palette_hint"), &state.palette_query)
                .on_input(Message::PaletteQuery)
                .style(theme::text_input_style)
                .padding([8, 12]),
            scrollable(list)
                .style(theme::scrollable_style)
                .height(Length::Fixed(280.0)),
        ]
        .spacing(8),
    )
    .style(theme::overlay_style)
    .padding(12)
    .width(Length::Fixed(560.0));
    container(card)
        .width(Length::Fill)
        .align_x(Alignment::Center)
        .into()
}

/// Поднавигация маппинга (редизайн): Radial, список биндов, тестер.
fn header(state: &FlyStation) -> Element<'_, Message> {
    if state.page != Page::Mapping {
        return row![].into();
    }
    let Some(draft) = &state.draft else {
        return row![].into();
    };
    let profile = draft.current();
    let panel = state.mapping_panel;
    // Поднавигация внутри маппинга: секции сайдбара ведут в панели,
    // здесь остаются Radial (нет отдельной секции в макете),
    // список биндов и тестер.
    let row = row![
        app_chip(
            format!("Radial ({})", profile.radial_menus.len()),
            panel == MappingPanel::Radial,
            Message::SetPanel(MappingPanel::Radial),
        ),
        app_chip(
            "Список биндов".to_string(),
            panel == MappingPanel::Bindings,
            Message::FocusLayoutSearch,
        ),
        app_chip(
            "Тестер".to_string(),
            panel == MappingPanel::Tester,
            Message::SetPanel(MappingPanel::Tester),
        ),
    ]
    .spacing(6)
    .wrap();
    container(row)
        .style(theme::card_style)
        .padding(10)
        .width(Length::Fill)
        .into()
}

/// Apply-bar (редизайн): выезжает снизу при dirty — «N изменений •
/// Сбросить • Сохранить • Применить». Число изменений — реальный
/// diff черновика (`ProfileDraft::diff_count`).
fn apply_bar(state: &FlyStation) -> Element<'_, Message> {
    let Some(draft) = &state.draft else {
        return column![].into();
    };
    if !draft.is_dirty() {
        return column![].into();
    }
    let lang = state.app_settings.lang;
    let n = draft.diff_count();
    let kind = connected_kind(state);
    let can_apply = input_engine::profile::profile_matches_connected(&draft.current().device, kind);
    let mut apply = button(text(i18n::apply_changes_label(lang, n)).size(13))
        .style(theme::primary_style)
        .padding([7, 16]);
    if can_apply && !kind.is_empty() {
        apply = apply.on_press(Message::DraftApply);
    }
    let mut row = row![]
        .spacing(8)
        .align_y(Alignment::Center)
        .push(icon::dot(theme::WARNING, 8.0))
        .push(
            text(format!(
                "{} · {}",
                n,
                if lang == Lang::En {
                    "changes"
                } else {
                    "изменений"
                }
            ))
            .size(12)
            .font(theme::MONO),
        )
        .push(iced::widget::horizontal_space().width(Length::Fill));
    row = row
        .push(
            button(text(i18n::t(lang, "discard")).size(13))
                .style(theme::secondary_style)
                .padding([7, 14])
                .on_press(Message::DraftRevert),
        )
        .push(
            button(text(i18n::t(lang, "save")).size(13))
                .style(theme::secondary_style)
                .padding([7, 14])
                .on_press(Message::DraftSave),
        )
        .push(apply);
    if !can_apply {
        row = row.push(
            text("профиль для другого устройства — только сохранить")
                .size(11)
                .style(theme::muted_style),
        );
    }
    container(row)
        .style(theme::surface2_style)
        .padding([8, 12])
        .width(Length::Fill)
        .into()
}

fn service_status_sidebar(state: &FlyStation) -> Element<'_, Message> {
    let running = state.status.is_some();
    let label = if state.service_busy || state.daemon_starting {
        "Сервис: выполняется…"
    } else if running && state.service_installed {
        "Сервис: работает · в автозапуске"
    } else if running {
        "Сервис: работает"
    } else if state.service_installed {
        "Сервис: остановлен · в автозапуске"
    } else {
        "Сервис: остановлен"
    };
    let mut col = column![text(label).size(11).style(theme::faint_style)].spacing(2);
    // Глобальный индикатор mute (аудит этап 4): виден на любой странице,
    // пока идёт запись макроса/захват кнопки или демон подтвердил mute.
    if state.output_muted || state.macro_recording.is_some() || state.combo_button_capture.is_some()
    {
        col = col.push(text("● Вывод заглушён (запись)").size(11).style(|_| {
            iced::widget::text::Style {
                color: Some(theme::WARNING),
            }
        }));
    }
    col.into()
}

/// Сайдбар редизайна: секции capability-driven (нет gyro — нет
/// секции), бейджи dirty/конфликтов/счётчика макросов, фокус-кольцо
/// геймпад-навигации. <900px — rail 64px (только значки).
fn sidebar(state: &FlyStation) -> Element<'_, Message> {
    let rail = state.window_width < 900.0;
    let width = if rail {
        theme::RAIL_W
    } else {
        theme::SIDEBAR_W
    };
    let sections = nav_sections(state);
    let mut nav = column![].spacing(4);
    for section in sections {
        nav = nav.push(section_button(state, section, rail));
    }
    let mut col = column![nav, vertical_space().height(Length::Fill)].spacing(6);
    if rail {
        let connected = state
            .status
            .as_ref()
            .map(|s| s.device_connected)
            .unwrap_or(false);
        col = col.push(
            container(icon::dot(
                if connected {
                    theme::SUCCESS
                } else {
                    theme::TEXT_MUTED
                },
                10.0,
            ))
            .width(Length::Fill)
            .align_x(Alignment::Center),
        );
    } else {
        col = col.push(service_status_sidebar(state));
    }
    let col = col
        .padding(if rail { 8 } else { 12 })
        .width(Length::Fixed(width))
        .height(Length::Fill);
    container(col).style(theme::card_style).into()
}

/// Компактная карточка устройства для топбара: имя, вид подключения,
/// батарея, статус — текст берётся из реальных снимков демона.
fn device_chip_text(state: &FlyStation) -> String {
    let lang = state.app_settings.lang;
    let connected = state
        .status
        .as_ref()
        .map(|s| s.device_connected)
        .unwrap_or(false);
    let name = if is_xinput(state) {
        "XInput Controller"
    } else if is_switch_pro(state) {
        "Switch Pro Controller"
    } else if is_sony(state) {
        input_engine::profile::device_label(connected_kind(state))
    } else if connected_v1_model(state).is_some() {
        connected_model_label(state)
    } else {
        "Vader 4 Pro"
    };
    let battery = state
        .live_state
        .as_ref()
        .and_then(|l| l.battery)
        .map(|b| {
            if is_switch_pro(state) {
                if b == 6 {
                    "зарядка".to_string()
                } else {
                    format!("уровень {b}/5")
                }
            } else {
                format!("{b}%")
            }
        })
        .unwrap_or_else(|| "—".to_string());
    format!(
        "{name} · {} · {battery}",
        if connected {
            i18n::t(lang, "device_connected")
        } else {
            i18n::t(lang, "device_disconnected")
        }
    )
}

/// Тестер ввода (редизайн): все кнопки с raw-подсветкой, оси/триггеры/
/// gyro числами (mono), Hz опроса и latency из DaemonStatus, запись
/// 10 с → CSV. Залипание/ дрейф подсвечиваются предупреждением.
fn tester_view(state: &FlyStation) -> Element<'_, Message> {
    let lang = state.app_settings.lang;
    let live = state.live_state.as_ref();
    let pressed: Vec<String> = live.map(|l| l.buttons.clone()).unwrap_or_default();
    let mut grid = row![].spacing(6);
    for (name, _) in input_engine::engine::ALL_BUTTONS {
        let on = pressed.iter().any(|b| b == name);
        let btn = button(text(name.to_string()).size(12).font(theme::MONO))
            .style(if on {
                theme::primary_style
            } else {
                theme::secondary_style
            })
            .padding([6, 10]);
        grid = grid.push(btn);
    }
    let raw = match live {
        Some(l) => format!(
            "LX {:>6}  LY {:>6}   RX {:>6}  RY {:>6}\nLT {:>3}  RT {:>3}   hat {}\ngyro {:.2} {:.2} {:.2} °/s\naccel {:.2} {:.2} {:.2}\nбатарея {} · слой {}",
            l.lx,
            l.ly,
            l.rx,
            l.ry,
            l.lt,
            l.rt,
            l.hat,
            l.gyro[0],
            l.gyro[1],
            l.gyro[2],
            l.accel[0],
            l.accel[1],
            l.accel[2],
            l.battery.map(|b| format!("{b}%")).unwrap_or_else(|| "—".into()),
            l.active_layer
        ),
        None => "нет живого состояния — включён ли живой монитор и подключён ли геймпад?"
            .to_string(),
    };
    // Дрейф стика в покое: ненулевое отклонение при отпущенных стиках.
    let drift = live.filter(|l| {
        (l.lx.abs() > 1000 || l.ly.abs() > 1000 || l.rx.abs() > 1000 || l.ry.abs() > 1000)
            && l.buttons.is_empty()
    });
    let status = state.status.as_ref();
    let hz = status.map(|s| s.frames_hz).unwrap_or(0);
    let lat = status
        .map(|s| format!("p50 {} мс", s.latency_p50_us / 1000))
        .unwrap_or_else(|| "—".into());
    let mut col = column![
        text(i18n::t(lang, "nav_tester")).size(theme::T_TITLE),
        text(format!("Опрос: {hz} Hz · latency {lat}"))
            .size(12)
            .font(theme::MONO)
            .style(theme::muted_style),
        grid.wrap(),
        text(raw).size(12).font(theme::MONO),
    ]
    .spacing(10);
    if let Some(l) = drift {
        col = col.push(
            text(format!(
                "Стик дрейфует в покое (LX {} LY {} RX {} RY {}) — запустите калибровку: проверьте мёртвую зону в «Стиках»",
                l.lx, l.ly, l.rx, l.ry
            ))
            .size(12)
            .style(theme::warning_style),
        );
    }
    let mut rec = button(text(if state.tester_recording {
        format!("Остановить запись… ({})", state.tester_samples.len())
    } else {
        "Запись 10 с → экспорт CSV".to_string()
    }))
    .style(theme::primary_style)
    .padding([6, 14]);
    rec = rec.on_press(Message::TesterToggleRecord);
    col = col.push(rec);
    col.push(
        text(
            "CSV пишется в файл из поля экспорта профилей (или flystation-tester.csv в рабочей папке). \
             Во время записи навигация геймпадом по UI отключена.",
        )
        .size(12)
        .style(theme::muted_style),
    )
    .into()
}

/// Маппинг: слева карточка пада с профилем и слоем, справа
/// контекстный инспектор; переключатель разделов — в шапке окна.
fn mapping_view(state: &FlyStation) -> Element<'_, Message> {
    let Some(draft) = &state.draft else {
        return column![
            text(
                state
                    .draft_error
                    .clone()
                    .unwrap_or_else(|| "профиль загружается…".to_string())
            )
            .size(14),
            button(text("Обновить").size(13))
                .style(theme::secondary_style)
                .padding([5, 12])
                .on_press(Message::Refresh),
        ]
        .spacing(8)
        .into();
    };
    let profile = draft.current();
    let layer_name = layout_layer_name(state);
    let layer = profile
        .layers
        .iter()
        .find(|l| l.name == layer_name)
        .or(profile.layers.first());
    let pressed: Vec<String> = state
        .live_state
        .as_ref()
        .map(|s| s.buttons.clone())
        .unwrap_or_default();
    let mapped: Vec<(String, String)> = layer
        .map(|l| {
            l.map
                .iter()
                .map(|(name, action)| (name.clone(), layout::action_badge(action)))
                .collect()
        })
        .unwrap_or_default();
    let xinput = is_xinput(state);
    let switch_pro = is_switch_pro(state);
    // Цели кнопок (button:/chord/зоны/radial) фильтруются по стандарту
    // выхода профиля, а не по подключённому входу: XInput-пад может
    // выдавать CAPTURE виртуального Switch Pro, а M1–M4/C/Z на выходе
    // Switch Pro нет. Источники (схема пада) по-прежнему фильтруются
    // по входу через xinput/switch_pro выше.
    let kind = profile.output_device.as_str();
    let sony = is_sony(state);
    let sony_edge = is_sony_edge(state);
    let pad_view = if xinput || switch_pro || (sony && !sony_edge) {
        PadView::Top
    } else {
        state.layout_view
    };
    let has_cz = connected_v1_model(state)
        .map(|m| m.has_cz())
        .unwrap_or(true);
    // Выбранный источник, отсутствующий на входном устройстве
    // (M1–M4/C/Z у XInput/DS4, C/Z у Apex 4 и т.п.), сбрасываем.
    let caps = capabilities(state);
    let selected = match state.layout_selected.as_deref() {
        Some(name) if caps.hidden_buttons.contains(&name) => None,
        _ => state.layout_selected.clone(),
    };
    let diagram = PadDiagram {
        pressed,
        selected: selected.clone(),
        view: pad_view,
        mapped,
        live: state.live_state.as_ref().map(PadLive::from_live),
        xinput,
        switch_pro,
        sony,
        sony_edge,
        has_cz,
        badge_color: theme::layer_color(
            profile
                .layers
                .iter()
                .position(|l| l.name == layer_name)
                .unwrap_or(0),
        ),
        interactive: true,
    };
    // Пад занимает всё доступное место карточки и масштабируется
    // под него (scale-to-fit в PadDiagram), не вылезая под инспектор.
    let pad_canvas: Element<'_, String> = canvas::Canvas::new(diagram)
        .width(Length::Fill)
        .height(Length::Fill)
        .into();
    let pad_canvas = pad_canvas.map(|name| Message::Layout(LayoutMessage::SelectButton(name)));

    let mut view_row = row![app_chip(
        "Сверху".to_string(),
        pad_view == PadView::Top,
        Message::Layout(LayoutMessage::SetView(PadView::Top)),
    )]
    .spacing(6)
    .align_y(Alignment::Center);
    if !xinput && !switch_pro && !(sony && !sony_edge) {
        view_row = view_row.push(app_chip(
            "Сзади (M1–M4)".to_string(),
            pad_view == PadView::Back,
            Message::Layout(LayoutMessage::SetView(PadView::Back)),
        ));
    }
    let view_row = view_row
        .push(
            text("Нажмите кнопку на геймпаде — она подсветится")
                .size(12)
                .style(theme::muted_style),
        )
        .wrap();

    let panel = match state.mapping_panel {
        MappingPanel::Gyro if xinput => MappingPanel::Button,
        MappingPanel::Button => MappingPanel::Button,
        MappingPanel::Analog => MappingPanel::Analog,
        MappingPanel::Gyro => MappingPanel::Gyro,
        MappingPanel::Combos => MappingPanel::Combos,
        MappingPanel::Radial => MappingPanel::Radial,
        MappingPanel::Rumble => MappingPanel::Rumble,
        MappingPanel::Bindings => MappingPanel::Bindings,
        MappingPanel::Tester => MappingPanel::Tester,
    };
    let left = column![container(
        column![view_row, pad_canvas]
            .spacing(10)
            .height(Length::Fill),
    )
    .style(theme::card_style)
    .padding(14)
    .width(Length::Fill)
    .height(Length::Fill),]
    .spacing(12)
    .width(Length::FillPortion(9))
    .height(Length::Fill);

    let recording_view = state
        .macro_recording
        .as_ref()
        .map(|rec| combos::RecordingView {
            finishing: rec.finishing,
            elapsed_ms: rec.elapsed_ms,
            event_count: rec.events.len(),
            recent: macro_recorder::recent_lines(&rec.events, rec.start_wall_ms, 8),
        });
    let inspector_body: Element<'_, Message> = match panel {
        MappingPanel::Button => layout::button_inspector(
            profile,
            if (xinput || switch_pro)
                && matches!(
                    state.layout_selected.as_deref(),
                    Some("M1" | "M2" | "M3" | "M4" | "C" | "Z")
                )
            {
                None
            } else {
                state.layout_selected.as_deref()
            },
            &layer_name,
            state.layout_key_capture,
            state.advanced_open,
            state.number_edit.as_ref(),
            kind,
        )
        .map(Message::Layout),
        MappingPanel::Analog => analog::control_editor(
            profile,
            state.analog_control,
            state.live_state.as_ref(),
            state.zones_open,
            state.number_edit.as_ref(),
            kind,
        )
        .map(Message::Analog),
        MappingPanel::Gyro => {
            let mut col = column![].spacing(10);
            match &state.motion {
                Some(m) => {
                    col = col.push(
                        motion::view(
                            m,
                            &state.mouse_sensitivity_text,
                            &state.decay_text,
                            state.number_edit.as_ref(),
                        )
                        .map(Message::Motion),
                    );
                }
                None => {
                    col = col.push(
                        text(state.motion_error.clone().unwrap_or_else(|| {
                            "настройки движения недоступны — примените профиль".to_string()
                        }))
                        .size(13)
                        .style(theme::muted_style),
                    );
                }
            }
            col = col.push(disclosure_chip(
                "Дополнительно: цель, flick, virtual gyro",
                state.gyro_advanced_open,
                Message::ToggleGyroAdvanced,
            ));
            if state.gyro_advanced_open {
                col = col.push(
                    analog::gyro_advanced(profile, state.number_edit.as_ref()).map(Message::Analog),
                );
            }
            col.into()
        }
        MappingPanel::Combos => combos::view(
            profile,
            state.combo_selected,
            recording_view.as_ref(),
            state.combo_key_capture,
            state.combo_button_capture,
            state.number_edit.as_ref(),
            kind,
        )
        .map(Message::Combos),
        MappingPanel::Radial => {
            radial::view(profile, state.radial_selected, kind).map(Message::Radial)
        }
        MappingPanel::Rumble => rumble::view(rumble::RumbleViewState {
            left: state.rumble_left,
            right: state.rumble_right,
            left_trigger: state.rumble_left_trigger,
            right_trigger: state.rumble_right_trigger,
            duration_ms: state.rumble_duration_ms,
            level: profile.rumble_level as f32,
            xinput,
            switch_pro,
            has_trigger_rumble: capabilities(state).has_trigger_rumble,
            number_edit: state.number_edit.as_ref(),
        })
        .map(Message::Rumble),
        MappingPanel::Bindings => {
            let caps = capabilities(state);
            layout::bindings_list(
                profile,
                &layer_name,
                &state.layout_search,
                caps.hidden_buttons,
            )
            .map(Message::Layout)
        }
        MappingPanel::Tester => tester_view(state),
    };
    let right = container(
        scrollable(inspector_body)
            .style(theme::scrollable_style)
            .height(Length::Fill),
    )
    .style(theme::card_style)
    .padding(14)
    .width(Length::FillPortion(10))
    .height(Length::Fill);

    // Адаптивность макета: <1200px инспектор уходит вниз под рендер.
    if state.window_width < 1200.0 {
        column![
            left.height(Length::FillPortion(5)),
            right.height(Length::FillPortion(5))
        ]
        .spacing(12)
        .height(Length::Fill)
        .into()
    } else {
        row![left, right].spacing(12).height(Length::Fill).into()
    }
}

/// Hero-карточки устройства (редизайн, экран «Устройство»):
/// батарея, подключение, прошивка, измеренный polling, latency.
/// Кнопки «Калибровка»/«Тестер» ведут в реальные секции; обновления
/// прошивки и сеттера polling в IPC демона нет — честная подпись.
fn hero_card(title: &'static str, value: String, sub: String) -> Element<'static, Message> {
    container(
        column![
            row![
                text(title).size(theme::T_SMALL).style(theme::muted_style),
                icon::dot(theme::ACCENT2, 6.0),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
            text(value).size(theme::T_HEADING).font(theme::MONO),
            text(sub).size(theme::T_HINT).style(theme::faint_style),
        ]
        .spacing(4),
    )
    .style(theme::card_style)
    .padding(12)
    .width(Length::Fixed(196.0))
    .into()
}

fn hero_cards(state: &FlyStation) -> Element<'_, Message> {
    let card = hero_card;
    let battery_value = state
        .live_state
        .as_ref()
        .and_then(|l| l.battery)
        .map(|b| {
            if is_switch_pro(state) && b == 6 {
                "зарядка".to_string()
            } else if is_switch_pro(state) {
                format!("{b}/5")
            } else {
                format!("{b}%")
            }
        })
        .unwrap_or_else(|| "—".into());
    let battery_sub = if is_xinput(state) {
        "в XInput-режиме не сообщается".to_string()
    } else {
        state
            .device_info
            .as_ref()
            .map(|i| format!("код сенсора {}", i.battery))
            .unwrap_or_else(|| "процент из живого состояния".into())
    };
    let connected = state
        .status
        .as_ref()
        .map(|s| s.device_connected)
        .unwrap_or(false);
    let fw_value = state
        .device_info
        .as_ref()
        .map(|i| format!("0x{:04X}", i.firmware))
        .unwrap_or_else(|| "—".into());
    let hz = state.status.as_ref().map(|s| s.frames_hz).unwrap_or(0);
    let lat_value = state
        .status
        .as_ref()
        .map(|s| format!("{} мс", s.latency_p50_us / 1000))
        .unwrap_or_else(|| "—".into());
    let lat_sub = state
        .status
        .as_ref()
        .map(|s| format!("p95 {} мс", s.latency_p95_us / 1000))
        .unwrap_or_else(|| "нет данных демона".into());
    let kind_label = if is_xinput(state) {
        "XInput Controller"
    } else if is_switch_pro(state) {
        "Switch Pro Controller"
    } else if connected {
        connected_model_label(state)
    } else {
        "Vader 4 Pro"
    };
    if state.status.is_none() {
        // Онбординг: демон недоступен / геймпад не подключён.
        return container(
            column![
                text("Подключите геймпад").size(theme::T_HERO),
                text(
                    "USB-кабель, Bluetooth или 2.4G-донгл: после подключения устройство \
                     появится здесь, а демон подхватит его автоматически. \
                     Пока устройства нет — онбординг, правки профиля сохраняются локально."
                )
                .size(13)
                .style(theme::muted_style),
                button(text("Обновить").size(13))
                    .style(theme::primary_style)
                    .padding([6, 14])
                    .on_press(Message::Refresh),
            ]
            .spacing(8),
        )
        .style(theme::overlay_style)
        .padding(20)
        .width(Length::Fill)
        .into();
    }
    column![
        row![
            card("Батарея", battery_value, battery_sub),
            card(
                "Подключение",
                kind_label.to_string(),
                if connected {
                    "подключено".to_string()
                } else {
                    "не подключено".into()
                },
            ),
            card(
                "Прошивка",
                fw_value,
                "обновление — отдельной командой, IPC нет".into()
            ),
            card(
                "Polling",
                format!("{hz} Hz"),
                if let Some(target) = state
                    .status
                    .as_ref()
                    .map(|s| s.polling_rate_hz)
                    .filter(|v| *v > 0)
                {
                    format!("цель {target} Гц (хост-опрос)")
                } else {
                    "авто · измерено демоном".into()
                },
            ),
            card("Latency", lat_value, lat_sub),
        ]
        .spacing(10)
        .wrap(),
        row![
            button(text("Калибровка").size(theme::T_MEDIUM))
                .style(theme::secondary_style)
                .padding([7, 14])
                .on_press(Message::ActivateSection(NavSection::Sticks)),
            button(text("Тестер ввода").size(theme::T_MEDIUM))
                .style(theme::secondary_style)
                .padding([7, 14])
                .on_press(Message::ActivateSection(NavSection::Tester)),
            button(text("Переподключить").size(theme::T_MEDIUM))
                .style(theme::ghost_style)
                .padding([7, 14])
                .on_press(Message::Refresh),
        ]
        .spacing(8),
    ]
    .spacing(10)
    .into()
}

/// Экран «Устройство»: hero-карточки + живой рендер геймпада.
/// Информация о профиле и слоях здесь намеренно отсутствует —
/// она живёт на экране «Профили» и в редакторе маппинга.
fn overview_view(state: &FlyStation) -> Element<'_, Message> {
    let pressed = state
        .live_state
        .as_ref()
        .map(|s| s.buttons.clone())
        .unwrap_or_default();
    let xinput = is_xinput(state);
    let switch_pro = is_switch_pro(state);
    let sony = is_sony(state);
    let sony_edge = is_sony_edge(state);
    let pad_view = if xinput || switch_pro || (sony && !sony_edge) {
        PadView::Top
    } else {
        state.layout_view
    };
    let diagram = PadDiagram {
        pressed,
        selected: None,
        view: pad_view,
        mapped: Vec::new(),
        live: state.live_state.as_ref().map(PadLive::from_live),
        xinput,
        switch_pro,
        sony,
        sony_edge,
        has_cz: connected_v1_model(state)
            .map(|m| m.has_cz())
            .unwrap_or(true),
        badge_color: theme::ACCENT,
        interactive: false,
    };
    let pad_canvas: Element<'_, String> = canvas::Canvas::new(diagram)
        .width(Length::Fill)
        .height(Length::Fill)
        .into();
    let pad_canvas = pad_canvas.map(|name| Message::Layout(LayoutMessage::SelectButton(name)));
    let mut view_row = row![app_chip(
        "Сверху".to_string(),
        pad_view == PadView::Top,
        Message::Layout(LayoutMessage::SetView(PadView::Top)),
    )]
    .spacing(6)
    .align_y(Alignment::Center);
    if !xinput && !switch_pro && !(sony && !sony_edge) {
        view_row = view_row.push(app_chip(
            "Сзади (M1–M4)".to_string(),
            pad_view == PadView::Back,
            Message::Layout(LayoutMessage::SetView(PadView::Back)),
        ));
    }
    let pad_card = container(
        column![
            text("Геймпад — живой просмотр").size(15),
            text("Нажатия и отклонение стиков — в реальном времени. Назначения кнопок — в разделе «Кнопки», профили и слои — в разделе «Профили».")
                .size(12)
                .style(theme::muted_style),
            view_row.wrap(),
            pad_canvas,
        ]
        .spacing(10)
        .align_x(Alignment::Center)
        .height(Length::Fill),
    )
    .style(theme::card_style)
    .padding(14)
    .width(Length::Fill)
    .height(Length::Fill);
    column![hero_cards(state), pad_card]
        .spacing(10)
        .height(Length::Fill)
        .into()
}

/// «Профили»: пад предпросмотра (с информацией о профиле/слое над
/// геймпадом) и библиотека профилей. Экран «Устройство» этой
/// информации намеренно не содержит.
fn profiles_view(state: &FlyStation) -> Element<'_, Message> {
    let pressed = state
        .live_state
        .as_ref()
        .map(|s| s.buttons.clone())
        .unwrap_or_default();
    let layer_name = layout_layer_name(state);
    // Просмотр чужого профиля: бейджи берутся из него, а схема пада —
    // по его типу геймпада, а не по подключённому.
    let preview = state.preview_profile.as_ref();
    // Слой предпросмотра выбирается по слоям самого профиля, а не
    // черновика: иначе слой, которого нет в черновике, не показать.
    let preview_layer_name: Option<String> = preview.and_then(|profile| {
        state
            .layout_layer
            .as_deref()
            .filter(|name| profile.layers.iter().any(|l| l.name == *name))
            .map(|name| name.to_string())
            .or_else(|| profile.layers.first().map(|l| l.name.clone()))
    });
    let mapped: Vec<(String, String)> = preview
        .map(|profile| {
            profile
                .layers
                .iter()
                .find(|l| Some(l.name.as_str()) == preview_layer_name.as_deref())
                .or(profile.layers.first())
                .map(|l| {
                    l.map
                        .iter()
                        .map(|(name, action)| (name.clone(), layout::action_badge(action)))
                        .collect()
                })
                .unwrap_or_default()
        })
        .unwrap_or_else(|| {
            state
                .draft
                .as_ref()
                .and_then(|d| {
                    let profile = d.current();
                    profile
                        .layers
                        .iter()
                        .find(|l| l.name == layer_name)
                        .or(profile.layers.first())
                        .map(|l| {
                            l.map
                                .iter()
                                .map(|(name, action)| (name.clone(), layout::action_badge(action)))
                                .collect()
                        })
                })
                .unwrap_or_default()
        });
    let xinput = match preview {
        Some(p) => input_engine::profile::connected_kind_of(&p.device) == Some("xinput"),
        None => is_xinput(state),
    };
    let switch_pro = match preview {
        Some(p) => input_engine::profile::connected_kind_of(&p.device) == Some("switch-pro"),
        None => is_switch_pro(state),
    };
    let sony = match preview {
        Some(p) => matches!(
            input_engine::profile::connected_kind_of(&p.device),
            Some("dualshock4" | "dualsense" | "dualsense-edge")
        ),
        None => is_sony(state),
    };
    let sony_edge = match preview {
        Some(p) => p.device == input_engine::profile::DEVICE_DUALSENSE_EDGE,
        None => is_sony_edge(state),
    };
    let pad_view = if xinput || switch_pro || (sony && !sony_edge) {
        PadView::Top
    } else {
        state.layout_view
    };
    let diagram = PadDiagram {
        pressed,
        selected: None,
        view: pad_view,
        mapped,
        live: state.live_state.as_ref().map(PadLive::from_live),
        xinput,
        switch_pro,
        sony,
        sony_edge,
        has_cz: preview
            .map(|p| p.device != input_engine::profile::DEVICE_APEX4)
            .unwrap_or_else(|| {
                connected_v1_model(state)
                    .map(|m| m.has_cz())
                    .unwrap_or(true)
            }),
        badge_color: theme::layer_color(match preview {
            Some(p) => p
                .layers
                .iter()
                .position(|l| Some(l.name.as_str()) == preview_layer_name.as_deref())
                .unwrap_or(0),
            None => state
                .draft
                .as_ref()
                .and_then(|d| d.current().layers.iter().position(|l| l.name == layer_name))
                .unwrap_or(0),
        }),
        interactive: false,
    };
    let pad_canvas: Element<'_, String> = canvas::Canvas::new(diagram)
        .width(Length::Fill)
        .height(Length::Fill)
        .into();
    let pad_canvas = pad_canvas.map(|name| Message::Layout(LayoutMessage::SelectButton(name)));
    let mut view_row = row![app_chip(
        "Сверху".to_string(),
        pad_view == PadView::Top,
        Message::Layout(LayoutMessage::SetView(PadView::Top)),
    )]
    .spacing(6)
    .align_y(Alignment::Center);
    if !xinput && !switch_pro && !(sony && !sony_edge) {
        view_row = view_row.push(app_chip(
            "Сзади (M1–M4)".to_string(),
            pad_view == PadView::Back,
            Message::Layout(LayoutMessage::SetView(PadView::Back)),
        ));
    }
    if preview.is_some() {
        view_row = view_row.push(app_chip(
            "Назад".to_string(),
            false,
            Message::Profiles(ProfilesMessage::ClosePreview),
        ));
    }
    let view_row = view_row.wrap();
    let pad_col = column![view_row, pad_canvas]
        .spacing(10)
        .align_x(Alignment::Center)
        .height(Length::Fill);
    let pad = pad_col;
    // Информация о профиле/слоях — только здесь, в правой колонке
    // вкладки «Профили»; над рисунком геймпада её нет.
    let mut profiles_head = column![].spacing(8);
    if let Some(profile) = preview {
        let kind = connected_kind(state);
        let note = if !input_engine::profile::profile_matches_connected(&profile.device, kind) {
            "только просмотр, применить нельзя"
        } else {
            "применённый профиль не изменён"
        };
        profiles_head = profiles_head.push(
            text(format!(
                "Просмотр профиля «{}» ({}) — {}",
                profile.name,
                input_engine::profile::device_label(&profile.device),
                note
            ))
            .size(12)
            .style(theme::muted_style),
        );
        let mut layer_row = row![text("Слой").size(13).style(theme::muted_style)]
            .spacing(6)
            .align_y(Alignment::Center);
        for l in &profile.layers {
            layer_row = layer_row.push(app_chip(
                l.name.clone(),
                Some(l.name.as_str()) == preview_layer_name.as_deref(),
                Message::Layout(LayoutMessage::SelectLayer(l.name.clone())),
            ));
        }
        profiles_head = profiles_head.push(layer_row.wrap());
    } else if let Some(draft) = &state.draft {
        profiles_head = profiles_head.push(profile_info_row(state)).push(
            layout::layer_strip(draft.current(), &layer_name, &state.layout_new_layer)
                .map(Message::Layout),
        );
    }
    let mut profiles_col = column![
        profiles_head,
        profiles::view(profiles::ProfilesView {
            profiles: &state.profiles,
            active: state.profile_name.as_deref(),
            connected_kind: connected_kind(state),
            preview_stem: state.preview_stem.as_deref(),
            new_name: &state.new_profile_name,
            confirm_delete: state.confirm_delete.as_deref(),
            export_path: &state.export_path,
            import_path: &state.import_path,
        })
        .map(Message::Profiles)
    ]
    .spacing(8);
    if let Some(err) = &state.profiles_error {
        profiles_col = profiles_col.push(
            text(format!("ошибка списка профилей: {err}"))
                .size(13)
                .style(theme::danger_style),
        );
    }
    overview::view(pad.into(), profiles_col.into())
}

pub fn view(state: &FlyStation) -> Element<'_, Message> {
    let diagnostics = diagnostics_text(state);
    let page_content: Element<'_, Message> = match state.page {
        Page::Overview => overview_view(state),
        Page::Profiles => profiles_view(state),
        Page::Mapping => mapping_view(state),
        Page::Device => {
            if is_xinput(state) || is_switch_pro(state) || is_sony(state) {
                container(
                    column![
                        text("Подсветка").size(16),
                        text(if is_switch_pro(state) {
                            "У Switch Pro Controller нет конфига Flydigi и LED-подсветки: демон включает только светодиод игрока P1. Настройки подсветки доступны для Vader 4 Pro в DInput-режиме."
                        } else if is_sony(state) {
                            "У Sony-контроллеров нет Flydigi-конфига: подсветка (lightbar) пока не управляется, доступна только вибрация моторов ручек. Настройки подсветки Flydigi — для Vader в DInput-режиме."
                        } else {
                            "В XInput-режиме подсветка и конфиг устройства недоступны: геймпад работает как Xbox 360 без HID-конфига Flydigi. Переключите геймпад в DInput, чтобы управлять LED."
                        })
                            .size(13)
                            .style(theme::muted_style),
                    ]
                    .spacing(10),
                )
                .style(theme::card_style)
                .padding(16)
                .width(Length::Fill)
                .into()
            } else {
                device::view(device::DeviceViewState {
                    led_summary: state.led_summary.as_deref(),
                    led_error: state.led_error.as_deref(),
                    device_summary: state.device_summary.as_deref(),
                    device_error: state.device_error.as_deref(),
                    color_text: &state.led_color_text,
                    led_rgb: state.led_rgb,
                    brightness: state.led_brightness,
                    speed: state.led_speed,
                    busy: state.device_busy,
                    led_writable: capabilities(state).led_writable,
                    led_blob_supported: capabilities(state).has_led_blob,
                    number_edit: state.number_edit.as_ref(),
                })
                .map(Message::Device)
            }
        }
        Page::Settings => settings_page::view(
            &state.app_settings,
            diagnostics,
            &settings_page::ServiceView {
                installed: state.service_installed,
                running: state.status.is_some(),
                busy: state.service_busy || state.daemon_starting,
            },
            &settings_page::PollingView {
                kind_label: connected_model_label(state).to_string(),
                measured_hz: state.status.as_ref().map(|s| s.frames_hz).unwrap_or(0),
                current_hz: state
                    .status
                    .as_ref()
                    .map(|s| s.polling_rate_hz)
                    .unwrap_or(0),
                rates: capabilities(state).polling_rates_hz.to_vec(),
                mutable: capabilities(state).polling_mutable,
            },
            state.app_log_open,
            state.app_log.as_deref(),
            state.app_log_error.as_deref(),
        )
        .map(Message::Settings),
    };
    // Маппинг и «Профили» занимают весь viewport: скроллится только
    // инспектор/список профилей, страница не скроллится в пустоту.
    // Остальные разделы — скролл.
    let content: Element<'_, Message> =
        if matches!(state.page, Page::Mapping | Page::Overview | Page::Profiles) {
            container(page_content)
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        } else {
            scrollable(page_content)
                .style(theme::scrollable_style)
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        };
    // Radial-оверлей (4b): пока меню открыто, показываем колесо с
    // выбранным сектором в карточке под шапкой, чтобы выбор правым
    // стиком был виден без перехода в редактор. Выбор и срабатывание
    // идут через движок/демон, ввод в игре оверлей не перехватывает.
    let mut main_col = column![section_header(state), header(state)].spacing(10);
    if let Some(live) = state
        .live_state
        .as_ref()
        .and_then(|s| s.radial_menu.as_ref())
    {
        let overlay: Element<'_, Message> =
            container(radial::overlay_view(live).map(Message::Radial))
                .style(theme::card_style)
                .padding(12)
                .width(Length::Fill)
                .into();
        main_col = main_col.push(overlay);
    }
    main_col = main_col.push(content);
    // Apply-bar выезжает только при несохранённых изменениях.
    main_col = main_col.push(apply_bar(state));
    if !state.toasts.is_empty() {
        main_col = main_col.push(toasts_view(state));
    }
    main_col = main_col.push(status_bar(state));
    let body = row![
        sidebar(state),
        main_col
            .width(Length::Fill)
            .height(Length::Fill)
            .padding([12, 16]),
    ]
    .spacing(12)
    .height(Length::Fill);
    let mut outer = column![topbar(state)].spacing(10).padding([12, 16]);
    if state.palette_open {
        outer = outer.push(palette_panel(state));
    }
    outer.push(body).into()
}

/// Заголовок секции контента: название + однострочное описание
/// (редизайн; строки оболочки — через i18n-словарь).
fn section_header(state: &FlyStation) -> Element<'_, Message> {
    let lang = state.app_settings.lang;
    let (title_key, desc_ru, desc_en) = match state.page {
        Page::Overview => (
            "nav_device",
            "Состояние устройства и живой ввод",
            "Device state and live input",
        ),
        Page::Profiles => (
            "nav_profiles",
            "Библиотека профилей и предпросмотр слоёв",
            "Profile library and layer preview",
        ),
        Page::Device => (
            "nav_light",
            "Подсветка устройства (steady/streamlined)",
            "Device lighting (steady/streamlined)",
        ),
        Page::Settings => (
            "nav_settings",
            "Приложение, сервис и диагностика",
            "App, service and diagnostics",
        ),
        Page::Mapping => match state.mapping_panel {
            MappingPanel::Button => (
                "nav_buttons",
                "Назначение действий кнопкам и слоям",
                "Assign actions to buttons and layers",
            ),
            MappingPanel::Analog => (
                "nav_sticks",
                "Стики и триггеры: мёртвые зоны, кривые, зоны",
                "Sticks and triggers: deadzones, curves, zones",
            ),
            MappingPanel::Gyro => (
                "nav_gyro",
                "Гироскоп, прицеливание и stick↔mouse",
                "Gyro, aiming and stick↔mouse",
            ),
            MappingPanel::Combos => (
                "nav_macros",
                "Макросы и комбо с таймлайном шагов",
                "Macros and combos with a step timeline",
            ),
            MappingPanel::Radial => (
                "nav_macros",
                "Radial-меню: сектора по правому стику",
                "Radial menus: sectors via right stick",
            ),
            MappingPanel::Rumble => (
                "nav_rumble",
                "Уровень и тест вибрации",
                "Rumble level and test",
            ),
            MappingPanel::Bindings => (
                "nav_buttons",
                "Полный список назначений слоя",
                "Full binding list of the layer",
            ),
            MappingPanel::Tester => (
                "nav_tester",
                "Живой ввод: кнопки, оси, gyro, Hz и latency",
                "Live input: buttons, axes, gyro, Hz, latency",
            ),
        },
    };
    let desc = if lang == Lang::En { desc_en } else { desc_ru };
    // Offline-состояние: устройство отключено посреди работы.
    let offline = state.status.is_some()
        && !state
            .status
            .as_ref()
            .map(|s| s.device_connected)
            .unwrap_or(false);
    let mut col = column![
        text(i18n::t(lang, title_key)).size(theme::T_TITLE),
        text(desc).size(12).style(theme::muted_style),
    ]
    .spacing(2);
    if offline {
        col = col.push(
            text(i18n::t(lang, "offline_editing"))
                .size(12)
                .style(theme::warning_style),
        );
    }
    col.into()
}

/// Статус-бар (28px, редизайн): подключение, батарея, измеренный
/// polling Hz, версия прошивки, активный слой, latency p50, статус
/// ремапа — всё моноширинным из реальных снимков демона.
fn status_bar(state: &FlyStation) -> Element<'_, Message> {
    let lang = state.app_settings.lang;
    let status = state.status.as_ref();
    let kind = if is_xinput(state) {
        "XInput"
    } else if is_switch_pro(state) {
        "Switch Pro"
    } else if is_sony(state) {
        input_engine::profile::device_label(connected_kind(state))
    } else if connected_v1_model(state).is_some() {
        connected_model_label(state)
    } else if status.is_some() {
        "Vader 4 Pro"
    } else {
        "—"
    };
    let battery = state
        .live_state
        .as_ref()
        .and_then(|l| l.battery)
        .map(|b| format!("{b}%"))
        .or_else(|| {
            state
                .device_info
                .as_ref()
                .filter(|_| !is_xinput(state))
                .map(|i| format!("код {}", i.battery))
        })
        .unwrap_or_else(|| "—".into());
    let hz = status.map(|s| s.frames_hz).unwrap_or(0);
    let fw = state
        .device_info
        .as_ref()
        .map(|i| format!("0x{:04X}", i.firmware))
        .unwrap_or_else(|| "—".into());
    let layer = state
        .live_state
        .as_ref()
        .map(|l| l.active_layer.clone())
        .unwrap_or_else(|| "—".into());
    let lat = status
        .map(|s| format!("{} мс", s.latency_p50_us / 1000))
        .unwrap_or_else(|| "—".into());
    let remap = if state.output_muted
        || state.macro_recording.is_some()
        || state.combo_button_capture.is_some()
    {
        i18n::t(lang, "output_muted_recording")
    } else {
        i18n::t(lang, "remap_active")
    };
    let line = format!(
        "{kind} · батарея {battery} · {hz} Hz · fw {fw} · {} {layer} · latency {lat} · {remap}",
        i18n::t(lang, "active_layer")
    );
    container(
        text(line)
            .size(theme::T_HINT)
            .font(theme::MONO)
            .style(theme::muted_style),
    )
    .height(Length::Fixed(theme::STATUSBAR_H))
    .width(Length::Fill)
    .align_y(iced::Alignment::Center)
    .into()
}

/// Тосты справа снизу (редизайн): стек до 5, вид-точка, действие
/// «Отменить»/«Снять паузу», крестик. Автопропадание — по ttl_ms
/// в обработчике Tick.
fn toasts_view(state: &FlyStation) -> Element<'_, Message> {
    let mut col = column![].spacing(8).align_x(Alignment::End);
    for (i, toast) in state.toasts.iter().enumerate() {
        let (dot_color, action_label) = match (toast.kind, &toast.action) {
            (ToastKind::Success, _) => (theme::SUCCESS, None),
            (ToastKind::Warning, _) => (theme::WARNING, Some("Снять паузу")),
            (ToastKind::Error, _) => (theme::DANGER, None),
            (ToastKind::Info, _) => (theme::INFO, None),
        };
        let action_label = match &toast.action {
            Some(ToastAction::RestoreProfile(_)) => Some("Отменить"),
            Some(ToastAction::UnmuteOutput) => Some("Снять паузу"),
            None => action_label,
        };
        let mut row = row![]
            .spacing(8)
            .align_y(Alignment::Center)
            .push(icon::dot(dot_color, 8.0))
            .push(text(toast.text.clone()).size(12))
            .push(iced::widget::horizontal_space().width(Length::Fixed(8.0)));
        if let Some(label) = action_label {
            row = row.push(
                button(text(label).size(12))
                    .style(theme::chip_style(true))
                    .padding([4, 10])
                    .on_press(Message::ToastActionPressed(i)),
            );
        }
        row = row.push(
            button(icon::icon(Icon::Close, 12.0, Tone::Text))
                .style(theme::ghost_style)
                .padding([4, 6])
                .on_press(Message::DismissToast(i)),
        );
        col = col.push(
            container(row.width(Length::Fixed(360.0)))
                .style(theme::overlay_style)
                .padding([8, 10]),
        );
    }
    container(col)
        .width(Length::Fill)
        .align_x(Alignment::End)
        .into()
}

#[cfg(test)]
mod tests;
