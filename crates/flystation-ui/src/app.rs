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

use crate::daemon_launch;
use crate::draft::ProfileDraft;
use crate::ipc_client::{self, DaemonSnapshot};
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
use crate::pages::rumble::{self, RumbleMessage};
use crate::pages::settings::{self as settings_page, AppSettings, SettingsMessage};
use crate::service;
use crate::theme;
use crate::widgets::icon::{self, Icon, Tone};
use crate::widgets::pad_diagram::{PadDiagram, PadLive, PadView};
use flystation_ipc::{DaemonStatus, DeviceInfo, InputEvent, LiveState, MotionSettings};
use iced::widget::{button, canvas, column, container, row, scrollable, text, vertical_space};
use iced::{Alignment, Element, Length, Subscription, Task};
use input_engine::activators::{ActivatorConfig, ActivatorKind};
use input_engine::analog::Curve;
use input_engine::profile::{Action, Profile};
use std::time::Duration;

/// Тост-уведомление: текст + момент появления для автопропадания.
#[derive(Debug, Clone)]
pub struct Toast {
    pub text: String,
    pub born_ms: u64,
}

/// Через сколько тост пропадает сам (замечание пользователя 2026-12-06).
const TOAST_TTL_MS: u64 = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    Overview,
    #[default]
    Mapping,
    Device,
    Settings,
}

/// Панель настроек в маппинге: что показано в нижней панели.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MappingPanel {
    #[default]
    Button,
    Analog,
    Gyro,
    Combos,
    Rumble,
    Bindings,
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
    SnapshotLoaded(DaemonSnapshot),
    MotionLoaded(Result<MotionSettings, String>),
    ProfileLoaded(Result<(String, String), String>),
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
    FocusLayoutSearch,
    ProfileApplied(Result<String, String>),
    ProfileSaved(Result<String, String>),
    DismissToast(usize),
    LiveTick,
    LiveStateLoaded(Result<LiveState, String>),
    ProfilesLoaded(Result<Vec<flystation_ipc::ProfileSummary>, String>),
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
        result: Result<(), String>,
    },
    ProfileExported(Result<String, String>),
    ProfileImported(Result<(String, String), String>),
    Layout(LayoutMessage),
    Analog(AnalogMessage),
    Device(DeviceMessage),
    Combos(CombosMessage),
    Rumble(RumbleMessage),
    Settings(SettingsMessage),
    AppSettingsLoaded(AppSettings),
    AppSettingsSaved(Result<(), String>),
    LogLoaded(Result<String, String>),
    LedLoaded(Result<String, String>),
    DeviceConfigLoaded(Result<String, String>),
    LedWriteDone(Result<(), String>),
    RumbleTestDone(Result<(), String>),
    DaemonStarted(Result<bool, String>),
    MacroRecordTick,
    MacroEventsLoaded(Result<Vec<InputEvent>, String>),
    MacroMuteSet(Result<(), String>),
    ComboButtonTick,
    ComboButtonEventsLoaded(Result<Vec<InputEvent>, String>),
    ServiceOpDone(Result<String, String>),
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
    let timers = Subscription::batch(timers);
    // В режиме записи клавиши слушаем только её: иначе Ctrl+S/Ctrl+Z
    // срабатывали бы как хоткеи вместо записи физической клавиши.
    let keys = if state.layout_key_capture {
        iced::event::listen_with(layout_key_event)
    } else if state.combo_key_capture.is_some() {
        iced::event::listen_with(combo_key_event)
    } else {
        iced::event::listen_with(hotkey_event)
    };
    Subscription::batch([timers, keys])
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
        Physical::Code(Code::KeyK) => Some(Message::FocusLayoutSearch),
        Physical::Code(Code::KeyS) => Some(Message::DraftSave),
        Physical::Code(Code::KeyZ) if modifiers.shift() => Some(Message::DraftRedo),
        Physical::Code(Code::KeyZ) => Some(Message::DraftUndo),
        _ => None,
    }
}

fn snapshot_task() -> Task<Message> {
    Task::perform(ipc_client::load_snapshot(), Message::SnapshotLoaded)
}

fn daemon_task() -> Task<Message> {
    Task::perform(daemon_launch::ensure_daemon(), Message::DaemonStarted)
}

fn macro_events_task(since_seq: u64) -> Task<Message> {
    Task::perform(
        ipc_client::load_input_events(since_seq),
        Message::MacroEventsLoaded,
    )
}

fn button_events_task(since_seq: u64) -> Task<Message> {
    Task::perform(
        ipc_client::load_input_events(since_seq),
        Message::ComboButtonEventsLoaded,
    )
}

/// Завершение захвата кнопки геймпада: код пишется в шаг, mute снимается.
fn finish_button_capture(state: &mut FlyStation, code: String) -> Task<Message> {
    use input_engine::combos::ComboStep;
    let Some((idx, j)) = state.combo_button_capture.take() else {
        return macro_mute_task(false);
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
    macro_mute_task(false)
}

fn macro_mute_task(muted: bool) -> Task<Message> {
    Task::perform(ipc_client::set_output_mute(muted), Message::MacroMuteSet)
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
    Task::batch([macro_mute_task(true), macro_events_task(0)])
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
    macro_events_task(seq)
}

fn cancel_macro_recording(state: &mut FlyStation) -> Task<Message> {
    if state.macro_recording.take().is_none() {
        return Task::none();
    }
    push_toast(state, "запись макроса отменена".into());
    macro_mute_task(false)
}

/// Конвертация событий в комбо черновика, выбор нового макроса, unmute.
fn finalize_macro_recording(state: &mut FlyStation, truncated: bool) -> Task<Message> {
    use input_engine::combos::Combo;
    let Some(rec) = state.macro_recording.take() else {
        return Task::none();
    };
    let steps = macro_recorder::events_to_steps(&rec.events);
    let unmute = macro_mute_task(false);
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

fn motion_task() -> Task<Message> {
    Task::perform(ipc_client::load_motion(), Message::MotionLoaded)
}

fn profile_task() -> Task<Message> {
    Task::perform(ipc_client::load_profile(), Message::ProfileLoaded)
}

fn profiles_task() -> Task<Message> {
    Task::perform(ipc_client::list_profiles(), Message::ProfilesLoaded)
}

fn named_for_apply_task(stem: String) -> Task<Message> {
    Task::perform(
        ipc_client::load_named_profile(stem),
        Message::NamedProfileForApply,
    )
}

fn named_for_preview_task(stem: String) -> Task<Message> {
    Task::perform(
        ipc_client::load_named_profile(stem.clone()),
        move |result| Message::NamedProfileForPreview {
            source_stem: stem.clone(),
            result,
        },
    )
}

fn named_for_duplicate_task(stem: String) -> Task<Message> {
    Task::perform(
        ipc_client::load_named_profile(stem.clone()),
        move |result| Message::NamedProfileForDuplicate {
            source_stem: stem.clone(),
            result,
        },
    )
}

fn delete_profile_task(stem: String) -> Task<Message> {
    Task::perform(ipc_client::delete_profile(stem.clone()), move |result| {
        Message::ProfileDeleted {
            stem: stem.clone(),
            result,
        }
    })
}

fn live_state_task() -> Task<Message> {
    Task::perform(ipc_client::load_live_state(), Message::LiveStateLoaded)
}

fn led_task(force: bool) -> Task<Message> {
    Task::perform(ipc_client::load_led_config(force), Message::LedLoaded)
}

fn device_config_task(force: bool) -> Task<Message> {
    Task::perform(
        ipc_client::load_device_config(force),
        Message::DeviceConfigLoaded,
    )
}

fn save_task(settings: MotionSettings, notice: String) -> Task<Message> {
    Task::perform(ipc_client::save_motion(settings), move |result| {
        Message::MotionSaved {
            result,
            notice: notice.clone(),
        }
    })
}

fn apply_profile_task(toml: String) -> Task<Message> {
    Task::perform(ipc_client::apply_profile(toml), Message::ProfileApplied)
}

fn save_profile_task(toml: String) -> Task<Message> {
    Task::perform(ipc_client::save_profile_file(toml), Message::ProfileSaved)
}

fn app_settings_path() -> std::path::PathBuf {
    let home = std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    home.join(".config")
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
    let home = std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    home.join(".local")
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
    state.toasts.push(Toast {
        text: toast,
        born_ms: macro_recorder::now_wall_ms(),
    });
    if state.toasts.len() > 5 {
        state.toasts.remove(0);
    }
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
        NumberTarget::StickMouseSensX => {
            return update_motion(
                state,
                MotionMessage::StickMouseSensitivityX(value.clamp(0.0, 10000.0) as f32),
            );
        }
        NumberTarget::StickMouseSensY => {
            return update_motion(
                state,
                MotionMessage::StickMouseSensitivityY(value.clamp(0.0, 10000.0) as f32),
            );
        }
        NumberTarget::StickMouseDeadzone => {
            return update_motion(
                state,
                MotionMessage::StickMouseDeadzone(value.clamp(0.0, 0.9) as f32),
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
                .retain(|t| now.saturating_sub(t.born_ms) < TOAST_TTL_MS);
            let mut tasks = vec![snapshot_task()];
            if state.motion.is_none() && state.motion_error.is_none() {
                tasks.push(motion_task());
            }
            if state.draft.is_none() && state.draft_error.is_none() {
                tasks.push(profile_task());
            }
            if state.profiles.is_empty() && state.profiles_error.is_none() {
                tasks.push(profiles_task());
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
            if state.page == Page::Device && !state.device_busy && !is_xinput(state) {
                if state.led_summary.is_none() {
                    tasks.push(led_task(false));
                }
                if state.device_summary.is_none() {
                    tasks.push(device_config_task(false));
                }
            }
            Task::batch(tasks)
        }
        Message::Refresh => {
            state.draft_error = None;
            state.profiles_error = None;
            Task::batch([
                snapshot_task(),
                motion_task(),
                profile_task(),
                profiles_task(),
            ])
        }
        Message::Navigate(page) => {
            state.layout_key_capture = false;
            state.combo_key_capture = None;
            state.combo_button_capture = None;
            state.number_edit = None;
            state.page = page;
            match page {
                Page::Mapping => {
                    let mut tasks = Vec::new();
                    if state.draft.is_none() && state.draft_error.is_none() {
                        tasks.push(profile_task());
                    }
                    if state.motion.is_none() && state.motion_error.is_none() && !is_xinput(state) {
                        tasks.push(motion_task());
                    }
                    Task::batch(tasks)
                }
                Page::Device => {
                    if is_xinput(state) {
                        Task::none()
                    } else {
                        Task::batch([led_task(false), device_config_task(false)])
                    }
                }
                Page::Settings => {
                    state.service_installed = service::is_installed();
                    if !state.app_settings_loaded {
                        load_app_settings_task()
                    } else {
                        Task::none()
                    }
                }
                Page::Overview => {
                    state.profiles_error = None;
                    profiles_task()
                }
            }
        }
        Message::SetPanel(panel) => {
            state.mapping_panel = if panel == MappingPanel::Gyro && is_xinput(state) {
                MappingPanel::Button
            } else {
                panel
            };
            state.layout_key_capture = false;
            state.combo_key_capture = None;
            state.combo_button_capture = None;
            state.number_edit = None;
            if panel == MappingPanel::Gyro && state.motion.is_none() && !is_xinput(state) {
                state.motion_error = None;
                return motion_task();
            }
            Task::none()
        }
        Message::ToggleGyroAdvanced => {
            state.gyro_advanced_open = !state.gyro_advanced_open;
            Task::none()
        }
        Message::LiveTick => {
            if state.page == Page::Overview || state.page == Page::Mapping {
                live_state_task()
            } else {
                Task::none()
            }
        }
        Message::LiveStateLoaded(result) => {
            match result {
                Ok(live) => {
                    state.live_state = Some(live);
                    state.live_error = None;
                }
                Err(e) => {
                    state.live_state = None;
                    state.live_error = Some(e);
                }
            }
            Task::none()
        }
        Message::SnapshotLoaded(snap) => {
            state.status = snap.status;
            state.error = snap.error;
            state.profile_name = snap.profile_name;
            state.device_info = snap.device_info;
            state.live_state = snap.live_state;
            state.live_error = snap.live_error;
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
                    Task::batch([
                        snapshot_task(),
                        motion_task(),
                        profile_task(),
                        profiles_task(),
                    ])
                }
                Err(e) => {
                    push_toast(state, format!("ошибка операции с сервисом: {e}"));
                    snapshot_task()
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
                    Task::batch([
                        snapshot_task(),
                        motion_task(),
                        profile_task(),
                        profiles_task(),
                    ])
                }
                Err(e) => {
                    push_toast(state, format!("не удалось запустить сервис: {e}"));
                    snapshot_task()
                }
            }
        }
        Message::MacroRecordTick => {
            let Some(rec) = &mut state.macro_recording else {
                return Task::none();
            };
            rec.ticks += 1;
            rec.elapsed_ms = macro_recorder::now_wall_ms().saturating_sub(rec.start_wall_ms);
            let seq = rec.last_seq;
            let mut tasks = vec![macro_events_task(seq)];
            // Продление mute каждые 2 с (демон снимает сам через 10 с).
            if rec.ticks % 20 == 0 && !rec.finishing {
                tasks.push(macro_mute_task(true));
            }
            Task::batch(tasks)
        }
        Message::MacroEventsLoaded(result) => {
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
                    macro_mute_task(false)
                }
            }
        }
        Message::MacroMuteSet(result) => {
            if let Err(e) = result {
                push_toast(state, format!("mute вывода: {e}"));
            }
            Task::none()
        }
        Message::ComboButtonTick => {
            if state.combo_button_capture.is_none() {
                return Task::none();
            }
            button_events_task(state.combo_button_seq)
        }
        Message::ComboButtonEventsLoaded(result) => {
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
                    macro_mute_task(false)
                }
            }
        }
        Message::MotionLoaded(result) => {
            match result {
                Ok(settings) => apply_motion(state, settings),
                Err(e) => state.motion_error = Some(e),
            }
            Task::none()
        }
        Message::ProfileLoaded(result) => {
            match result {
                Ok((name, toml)) => match Profile::from_toml(&toml) {
                    Ok(profile) => {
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
                    return profile_task();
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
                Ok(toml) => apply_profile_task(toml),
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
                Ok(toml) => save_profile_task(toml),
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
        Message::FocusLayoutSearch => {
            state.page = Page::Mapping;
            state.mapping_panel = MappingPanel::Bindings;
            let focus =
                iced::widget::text_input::focus(iced::widget::text_input::Id::new("layout-search"));
            if state.draft.is_none() && state.draft_error.is_none() {
                return Task::batch([profile_task(), focus]);
            }
            focus
        }
        Message::ProfileApplied(result) => {
            match result {
                Ok(name) => {
                    state.profile_name = Some(name.clone());
                    state.preview_profile = None;
                    state.preview_stem = None;
                    sync_motion_from_draft(state);
                    push_toast(state, format!("профиль применён: {name}"));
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
                    return profiles_task();
                }
                Err(e) => {
                    push_toast(state, format!("не удалось сохранить профиль: {e}"));
                }
            }
            Task::none()
        }
        Message::ProfilesLoaded(result) => {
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
        Message::LedLoaded(result) => {
            match result {
                Ok(summary) => {
                    state.led_summary = Some(summary);
                    state.led_error = None;
                }
                Err(e) => state.led_error = Some(e),
            }
            Task::none()
        }
        Message::DeviceConfigLoaded(result) => {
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
                    led_task(false)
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
            Ok((_name, toml)) => apply_profile_task(toml),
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
                            ipc_client::save_profile_file(new_toml),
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
        Message::ProfileDeleted { stem, result } => {
            state.confirm_delete = None;
            match result {
                Ok(()) => push_toast(state, format!("профиль удалён: {stem}")),
                Err(e) => push_toast(state, format!("не удалось удалить профиль: {e}")),
            }
            profiles_task()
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
                Task::perform(ipc_client::save_profile_file(toml), Message::ProfileSaved)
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
            named_for_apply_task(stem)
        }
        ProfilesMessage::View(stem) => named_for_preview_task(stem),
        ProfilesMessage::ClosePreview => {
            state.preview_profile = None;
            state.preview_stem = None;
            Task::none()
        }
        ProfilesMessage::Duplicate(stem) => named_for_duplicate_task(stem),
        ProfilesMessage::ConfirmDelete(stem) => {
            state.confirm_delete = Some(stem);
            Task::none()
        }
        ProfilesMessage::CancelDelete => {
            state.confirm_delete = None;
            Task::none()
        }
        ProfilesMessage::Delete(stem) => delete_profile_task(stem),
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
            profile.device =
                input_engine::profile::default_device_for_connected_kind(connected_kind(state))
                    .to_string();
            let created = profile
                .validate()
                .map_err(|e| e.to_string())
                .and_then(|_| profile.to_toml().map_err(|e| e.to_string()));
            match created {
                Ok(toml) => {
                    state.new_profile_name.clear();
                    Task::perform(ipc_client::save_profile_file(toml), Message::ProfileSaved)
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
                    ipc_client::export_profile_file(path, toml),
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
                ipc_client::import_profile_file(path),
                Message::ProfileImported,
            )
        }
        ProfilesMessage::Refresh => profiles_task(),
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
                        // Цели комбо правятся отдельными сообщениями.
                        Action::Chord { .. } => {}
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
            draft.edit(|profile| {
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
            draft.edit(|profile| {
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
            draft.edit(|profile| {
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
        LayoutMessage::NumberSubmitted => submit_number_edit(state),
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
            draft.edit(|p| *analog::deadzone_mut(p, control) = v.clamp(0.0, 0.9));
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
            draft.edit(|p| {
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
            draft.edit(|p| {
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
        AnalogMessage::ZoneNameChanged(idx, s) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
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
            draft.edit(|p| {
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
            draft.edit(|p| {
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
        AnalogMessage::ZoneMappingKindChanged(idx, mi, kind) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| {
                if let Some(zone) = analog::zones_mut(p, control).get_mut(idx) {
                    if let Some(m) = zone.mappings.get_mut(mi) {
                        let (old_kind, code) = analog::parse_zone_mapping(m);
                        // При смене типа — дефолтная цель, иначе сохраняем.
                        let new_code = if old_kind == kind {
                            code.to_string()
                        } else {
                            kind.default_code().to_string()
                        };
                        *m = analog::build_zone_mapping(kind, &new_code);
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
                        let (kind, _) = analog::parse_zone_mapping(m);
                        *m = analog::build_zone_mapping(kind, &code);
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
            draft.edit(|p| p.gyro.stick_full_scale_dps = v.clamp(10.0, 5000.0));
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
            draft.edit(|p| p.gyro.flick.threshold_dps = v.clamp(10.0, 5000.0));
            Task::none()
        }
        AnalogMessage::FlickDurationChanged(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| p.gyro.flick.duration_ms = (v as u64).min(5000));
            Task::none()
        }
        AnalogMessage::FlickCooldownChanged(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| p.gyro.flick.cooldown_ms = (v as u64).min(10000));
            Task::none()
        }
        AnalogMessage::FlickMagnitudeChanged(v) => {
            let Some(draft) = &mut state.draft else {
                return Task::none();
            };
            draft.edit(|p| p.gyro.flick.magnitude = v.clamp(0.0, 1.0));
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
            draft.edit(|p| p.gyro.virtual_gyro.scale_dps = v.clamp(1.0, 5000.0));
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
        AnalogMessage::NumberSubmitted => submit_number_edit(state),
    }
}

fn is_xinput(state: &FlyStation) -> bool {
    state
        .status
        .as_ref()
        .is_some_and(|s| s.device_kind == "xinput")
}

/// Тип подключённого геймпада из статуса сервиса ("" — нет устройства).
fn connected_kind(state: &FlyStation) -> &str {
    state
        .status
        .as_ref()
        .map(|s| s.device_kind.as_str())
        .unwrap_or("")
}

fn diagnostics_text(state: &FlyStation) -> String {
    let daemon = match &state.status {
        Some(s) => format!("сервис: pid {}, версия {}, протокол {}, uptime {} мс\nустройство: {}\nтип: {}\nпуть: {}\nкадры: {} Гц, p50/p95/max: {}/{}/{} мкс", s.pid, s.daemon_version, s.protocol_version, s.uptime_ms, if s.device_connected { "подключено" } else { "нет" }, if s.device_kind.is_empty() { "-" } else { s.device_kind.as_str() }, s.device_path.as_deref().unwrap_or("-"), s.frames_hz, s.latency_p50_us, s.latency_p95_us, s.latency_max_us),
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
        "{daemon}\nактивный профиль: {}\n{draft_info}\nпрофилей известно: {}\nживое состояние: {}",
        state.profile_name.as_deref().unwrap_or("не применён"),
        state.profiles.len(),
        if state.live_state.is_some() {
            "есть"
        } else {
            "нет"
        }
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
            state.combo_button_capture = None;
            Task::none()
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
                Task::batch([macro_mute_task(true), button_events_task(0)])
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
            macro_mute_task(false)
        }
        CombosMessage::NumberEditStarted(target) => start_number_edit(state, target),
        CombosMessage::NumberTextChanged(text) => {
            change_number_text(state, text);
            Task::none()
        }
        CombosMessage::NumberSubmitted => submit_number_edit(state),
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
            state.combo_button_capture = None;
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
            Task::none()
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
            draft.edit(|p| {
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
            state.combo_button_capture = None;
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
            Task::none()
        }
        CombosMessage::MoveStepUp(idx, j) => {
            state.combo_key_capture = None;
            state.combo_button_capture = None;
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
            Task::none()
        }
        CombosMessage::MoveStepDown(idx, j) => {
            state.combo_key_capture = None;
            state.combo_button_capture = None;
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
            Task::none()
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
            draft.edit(|p| {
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
                ipc_client::send_rumble(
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
            ipc_client::send_rumble(0, 0, 0, 0, 100),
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
            led_task(true)
        }
        DeviceMessage::RefreshDevice => {
            state.device_summary = None;
            state.device_error = None;
            device_config_task(true)
        }
        DeviceMessage::ColorChanged(s) => {
            // HEX и каналы R/G/B синхронны: валидный HEX обновляет каналы.
            if let Ok(rgb) = device::parse_hex_color(&s) {
                state.led_rgb = rgb;
                state.led_color_text = device::rgb_to_hex(rgb);
            } else {
                state.led_color_text = s;
            }
            Task::none()
        }
        DeviceMessage::RgbChanged(ch, v) => {
            if ch < 3 {
                state.led_rgb[ch] = v.clamp(0.0, 255.0) as u8;
                state.led_color_text = device::rgb_to_hex(state.led_rgb);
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
            state.device_busy = true;
            let rgb = state.led_rgb;
            let brightness = state.led_brightness as u8;
            Task::perform(
                ipc_client::set_led_steady(rgb, Some(brightness)),
                Message::LedWriteDone,
            )
        }
        DeviceMessage::ApplyStreamlined => {
            state.device_busy = true;
            // UI-шкала 0..100 → loop_time устройства (минимум = бывшие 50).
            let speed = 100u8.saturating_sub(device::speed_to_loop_time(state.led_speed));
            let brightness = state.led_brightness as u8;
            Task::perform(
                ipc_client::set_led_streamlined(speed, Some(brightness)),
                Message::LedWriteDone,
            )
        }
        DeviceMessage::ApplyOff => {
            state.device_busy = true;
            Task::perform(
                ipc_client::set_led_steady([0, 0, 0], Some(0)),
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
                return save_task(settings, "сброшено к значениям Vader 4 Pro".into());
            }
            Task::none()
        }
        MotionMessage::NumberEditStarted(target) => start_number_edit(state, target),
        MotionMessage::NumberTextChanged(text) => {
            change_number_text(state, text);
            Task::none()
        }
        MotionMessage::NumberSubmitted => submit_number_edit(state),
        other => {
            let msg_for_draft = other.clone();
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
                draft.edit(|profile| {
                    let mut settings = MotionSettings::from(&*profile);
                    apply_motion_to_settings(&mut settings, msg_for_draft);
                    profile.gyro = settings.gyro;
                    profile.stick_to_mouse = settings.stick_to_mouse;
                    profile.mouse_to_stick = settings.mouse_to_stick;
                });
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
        MotionMessage::GyroInvertX(v) => m.gyro.invert_x = v,
        MotionMessage::GyroInvertY(v) => m.gyro.invert_y = v,
        MotionMessage::GyroSensitivityX(v) => m.gyro.sensitivity_x = v,
        MotionMessage::GyroSensitivityY(v) => m.gyro.sensitivity_y = v,
        MotionMessage::GyroDeadzone(v) => m.gyro.deadzone_dps = v,
        MotionMessage::GyroSmoothing(v) => m.gyro.smoothing = v,
        MotionMessage::StickMouseEnabled(v) => m.stick_to_mouse.enabled = v,
        MotionMessage::StickMouseInvertX(v) => m.stick_to_mouse.invert_x = v,
        MotionMessage::StickMouseInvertY(v) => m.stick_to_mouse.invert_y = v,
        MotionMessage::StickMouseSensitivityX(v) => m.stick_to_mouse.sensitivity_x = v,
        MotionMessage::StickMouseSensitivityY(v) => m.stick_to_mouse.sensitivity_y = v,
        MotionMessage::StickMouseDeadzone(v) => m.stick_to_mouse.deadzone = v,
        MotionMessage::MouseStickEnabled(v) => m.mouse_to_stick.enabled = v,
        MotionMessage::MouseStickInvertX(v) => m.mouse_to_stick.invert_x = v,
        MotionMessage::MouseStickInvertY(v) => m.mouse_to_stick.invert_y = v,
        MotionMessage::MouseStickSensitivity(s) => {
            if let Ok(v) = s.parse::<f32>() {
                m.mouse_to_stick.sensitivity = v;
            }
        }
        MotionMessage::MouseStickDecay(s) => {
            if let Ok(v) = s.parse::<u64>() {
                m.mouse_to_stick.decay_ms = v;
            }
        }
        MotionMessage::ResetVader4Pro => {}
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
        MotionMessage::GyroInvertX(v) => m.gyro.invert_x = v,
        MotionMessage::GyroInvertY(v) => m.gyro.invert_y = v,
        MotionMessage::GyroSensitivityX(v) => m.gyro.sensitivity_x = v,
        MotionMessage::GyroSensitivityY(v) => m.gyro.sensitivity_y = v,
        MotionMessage::GyroDeadzone(v) => m.gyro.deadzone_dps = v,
        MotionMessage::GyroSmoothing(v) => m.gyro.smoothing = v,
        MotionMessage::StickMouseEnabled(v) => m.stick_to_mouse.enabled = v,
        MotionMessage::StickMouseInvertX(v) => m.stick_to_mouse.invert_x = v,
        MotionMessage::StickMouseInvertY(v) => m.stick_to_mouse.invert_y = v,
        MotionMessage::StickMouseSensitivityX(v) => m.stick_to_mouse.sensitivity_x = v,
        MotionMessage::StickMouseSensitivityY(v) => m.stick_to_mouse.sensitivity_y = v,
        MotionMessage::StickMouseDeadzone(v) => m.stick_to_mouse.deadzone = v,
        MotionMessage::MouseStickEnabled(v) => m.mouse_to_stick.enabled = v,
        MotionMessage::MouseStickInvertX(v) => m.mouse_to_stick.invert_x = v,
        MotionMessage::MouseStickInvertY(v) => m.mouse_to_stick.invert_y = v,
        MotionMessage::MouseStickSensitivity(s) => {
            *mouse_sensitivity_text = s.clone();
            if let Ok(v) = s.parse::<f32>() {
                m.mouse_to_stick.sensitivity = v;
            }
        }
        MotionMessage::MouseStickDecay(s) => {
            *decay_text = s.clone();
            if let Ok(v) = s.parse::<u64>() {
                m.mouse_to_stick.decay_ms = v;
            }
        }
        MotionMessage::ResetVader4Pro => {}
        // Ручной ввод чисел обрабатывается в update_motion до этих
        // helper-ов; сюда не попадает.
        MotionMessage::NumberEditStarted(_)
        | MotionMessage::NumberTextChanged(_)
        | MotionMessage::NumberSubmitted => {}
    }
}

/// Кнопка навигации одинаковой ширины: иначе подписи разной длины
/// выглядят рвано и «прыгают» при переключении страниц. Значок —
/// векторный (глифы-символы шрифт iced не содержит).
fn nav_button(
    icon_kind: Icon,
    label: &'static str,
    page: Page,
    active: bool,
) -> iced::widget::Button<'static, Message> {
    button(
        row![
            icon::icon(
                icon_kind,
                16.0,
                if active { Tone::Accent } else { Tone::Muted },
            ),
            text(label).size(14),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([8, 12])
    .style(theme::nav_style(active))
    .on_press(Message::Navigate(page))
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

/// Строка профиля внутри карточки пада: имя применённого профиля
/// и индикатор несохранённого черновика.
fn profile_info_row(state: &FlyStation) -> Element<'_, Message> {
    let dirty = state.draft.as_ref().map(|d| d.is_dirty()).unwrap_or(false);
    let mut info = row![
        text("Профиль").size(12).style(theme::muted_style),
        text(
            state
                .profile_name
                .clone()
                .unwrap_or_else(|| "не применён".to_string())
        )
        .size(14),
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

    info.into()
}

/// Верх основного окна: на «Маппинге» — переключатель разделов
/// настроек («Кнопки», «Стики и триггеры», ...). Профиль и слой —
/// в карточке пада, кнопки черновика — в сайдбаре.
fn header(state: &FlyStation) -> Element<'_, Message> {
    if state.page != Page::Mapping {
        return row![].into();
    }
    let Some(draft) = &state.draft else {
        return row![].into();
    };
    let profile = draft.current();
    let xinput = is_xinput(state);
    let panel = match state.mapping_panel {
        MappingPanel::Gyro if xinput => MappingPanel::Button,
        other => other,
    };
    let mut panel_row = row![
        app_chip(
            "Кнопки".to_string(),
            panel == MappingPanel::Button,
            Message::SetPanel(MappingPanel::Button)
        ),
        app_chip(
            "Стики и триггеры".to_string(),
            panel == MappingPanel::Analog,
            Message::SetPanel(MappingPanel::Analog)
        ),
    ]
    .spacing(6);
    if !xinput {
        panel_row = panel_row.push(app_chip(
            "Gyro и мышь".to_string(),
            panel == MappingPanel::Gyro,
            Message::SetPanel(MappingPanel::Gyro),
        ));
    }
    let panel_row = panel_row
        .push(app_chip(
            format!("Макросы ({})", profile.combos.len()),
            panel == MappingPanel::Combos,
            Message::SetPanel(MappingPanel::Combos),
        ))
        .push(app_chip(
            "Виброотклик".to_string(),
            panel == MappingPanel::Rumble,
            Message::SetPanel(MappingPanel::Rumble),
        ))
        .push(app_chip(
            "Список биндов".to_string(),
            panel == MappingPanel::Bindings,
            Message::SetPanel(MappingPanel::Bindings),
        ))
        .wrap();
    container(panel_row)
        .style(theme::card_style)
        .padding(10)
        .width(Length::Fill)
        .into()
}

/// Низ сайдбара: undo/redo одной строкой, ниже — Сбросить,
/// Сохранить и Применить (явное применение черновика).
fn draft_sidebar_controls(state: &FlyStation) -> Element<'_, Message> {
    let Some(draft) = &state.draft else {
        return column![].into();
    };
    let dirty = draft.is_dirty();
    let mut undo = button(icon::icon(Icon::Undo, 14.0, Tone::Text))
        .style(theme::secondary_style)
        .padding([4, 10])
        .width(Length::Fill);
    if draft.can_undo() {
        undo = undo.on_press(Message::DraftUndo);
    }
    let mut redo = button(icon::icon(Icon::Redo, 14.0, Tone::Text))
        .style(theme::secondary_style)
        .padding([4, 10])
        .width(Length::Fill);
    if draft.can_redo() {
        redo = redo.on_press(Message::DraftRedo);
    }
    let mut revert = button(text("Сбросить").size(13))
        .style(theme::secondary_style)
        .padding([4, 10])
        .width(Length::Fill);
    let mut save = button(text("Сохранить").size(13))
        .style(theme::secondary_style)
        .padding([4, 12])
        .width(Length::Fill);
    let mut apply = button(text("Применить").size(13))
        .style(theme::primary_style)
        .padding([4, 14])
        .width(Length::Fill);
    if dirty {
        revert = revert.on_press(Message::DraftRevert);
        save = save.on_press(Message::DraftSave);
        let kind = connected_kind(state);
        if input_engine::profile::profile_matches_connected(&draft.current().device, kind) {
            apply = apply.on_press(Message::DraftApply);
        }
    }
    column![row![undo, redo].spacing(6), revert, save, apply]
        .spacing(6)
        .into()
}

/// Сайдбар: карточка устройства и 5 разделов.
fn sidebar(state: &FlyStation) -> Element<'_, Message> {
    let battery = state
        .live_state
        .as_ref()
        .and_then(|l| l.battery)
        .map(|b| format!("батарея {b}%"))
        .unwrap_or_else(|| {
            state
                .device_info
                .as_ref()
                .map(|i| format!("батарея: код {}", i.battery))
                .unwrap_or_else(|| "батарея: —".to_string())
        });
    let battery = if is_xinput(state) {
        "батарея: —".to_string()
    } else {
        battery
    };
    let connected = state
        .status
        .as_ref()
        .map(|s| s.device_connected)
        .unwrap_or(false);
    let device_card = container(
        column![
            text(if is_xinput(state) {
                "XInput Controller"
            } else {
                "Vader 4 Pro"
            })
            .size(13),
            text(format!(
                "{} · {battery}",
                if connected {
                    "подключено"
                } else {
                    "не подключено"
                }
            ))
            .size(11)
            .style(theme::muted_style),
        ]
        .spacing(2),
    )
    .style(theme::card_style)
    .padding(10)
    .width(Length::Fill);
    // Блок сервиса из сайдбара убран: управление сервисом — в «Настройках».
    let nav = column![
        text("FlyStation").size(22).style(theme::accent_style),
        device_card,
        nav_button(
            Icon::Profiles,
            "Профили",
            Page::Overview,
            state.page == Page::Overview,
        ),
        nav_button(
            Icon::Mapping,
            "Маппинг",
            Page::Mapping,
            state.page == Page::Mapping,
        ),
        nav_button(
            Icon::Light,
            "Подсветка",
            Page::Device,
            state.page == Page::Device,
        ),
        nav_button(
            Icon::Settings,
            "Настройки",
            Page::Settings,
            state.page == Page::Settings,
        ),
        vertical_space().height(Length::Fill),
        draft_sidebar_controls(state),
    ]
    .spacing(6)
    .padding(14)
    .width(Length::Fixed(212.0))
    .height(Length::Fill);
    container(nav).style(theme::card_style).into()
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
    let pad_view = if xinput {
        PadView::Top
    } else {
        state.layout_view
    };
    let selected = if xinput
        && matches!(
            state.layout_selected.as_deref(),
            Some("M1" | "M2" | "M3" | "M4" | "C" | "Z")
        ) {
        None
    } else {
        state.layout_selected.clone()
    };
    let diagram = PadDiagram {
        pressed,
        selected: selected.clone(),
        view: pad_view,
        mapped,
        live: state.live_state.as_ref().map(PadLive::from_live),
        xinput,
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
    if !xinput {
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
        MappingPanel::Rumble => MappingPanel::Rumble,
        MappingPanel::Bindings => MappingPanel::Bindings,
    };
    let left = column![container(
        column![
            profile_info_row(state),
            layout::layer_strip(profile, &layer_name, &state.layout_new_layer).map(Message::Layout),
            view_row,
            pad_canvas,
        ]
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
            if xinput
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
            xinput,
        )
        .map(Message::Layout),
        MappingPanel::Analog => analog::control_editor(
            profile,
            state.analog_control,
            state.live_state.as_ref(),
            state.zones_open,
            state.number_edit.as_ref(),
            xinput,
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
            xinput,
        )
        .map(Message::Combos),
        MappingPanel::Rumble => rumble::view(rumble::RumbleViewState {
            left: state.rumble_left,
            right: state.rumble_right,
            left_trigger: state.rumble_left_trigger,
            right_trigger: state.rumble_right_trigger,
            duration_ms: state.rumble_duration_ms,
            level: profile.rumble_level as f32,
            xinput,
            number_edit: state.number_edit.as_ref(),
        })
        .map(Message::Rumble),
        MappingPanel::Bindings => {
            layout::bindings_list(profile, &layer_name, &state.layout_search, xinput)
                .map(Message::Layout)
        }
    };
    let right = container(scrollable(inspector_body).height(Length::Fill))
        .style(theme::card_style)
        .padding(14)
        .width(Length::FillPortion(10))
        .height(Length::Fill);

    row![left, right].spacing(12).height(Length::Fill).into()
}

/// «Профили» (бывший «Обзор»): пад только для просмотра (как в
/// маппинге, без кликов) и библиотека профилей. Карточка сервиса
/// убрана — информация о нём в «Настройках».
fn overview_view(state: &FlyStation) -> Element<'_, Message> {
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
    let pad_view = if xinput {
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
    if !xinput {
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
    let mut pad_col = column![view_row, pad_canvas]
        .spacing(10)
        .align_x(Alignment::Center)
        .height(Length::Fill);
    if let Some(profile) = preview {
        let kind = connected_kind(state);
        let note = if !input_engine::profile::profile_matches_connected(&profile.device, kind) {
            "только просмотр, применить нельзя"
        } else {
            "применённый профиль не изменён"
        };
        let banner = text(format!(
            "Просмотр профиля «{}» ({}) — {}",
            profile.name,
            input_engine::profile::device_label(&profile.device),
            note
        ))
        .size(12)
        .style(theme::muted_style);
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
        pad_col = column![banner, layer_row.wrap(), pad_col]
            .spacing(8)
            .height(Length::Fill);
    } else if let Some(draft) = &state.draft {
        pad_col = column![
            profile_info_row(state),
            layout::layer_strip(draft.current(), &layer_name, &state.layout_new_layer)
                .map(Message::Layout),
            pad_col,
        ]
        .spacing(8)
        .height(Length::Fill);
    }
    let pad = pad_col;
    let mut profiles_col = column![profiles::view(profiles::ProfilesView {
        profiles: &state.profiles,
        active: state.profile_name.as_deref(),
        connected_kind: connected_kind(state),
        preview_stem: state.preview_stem.as_deref(),
        new_name: &state.new_profile_name,
        confirm_delete: state.confirm_delete.as_deref(),
        export_path: &state.export_path,
        import_path: &state.import_path,
    })
    .map(Message::Profiles)]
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
        Page::Mapping => mapping_view(state),
        Page::Device => {
            if is_xinput(state) {
                container(
                    column![
                        text("Подсветка").size(16),
                        text("В XInput-режиме подсветка и конфиг устройства недоступны: геймпад работает как Xbox 360 без HID-конфига Flydigi. Переключите геймпад в DInput, чтобы управлять LED.")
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
            state.app_log_open,
            state.app_log.as_deref(),
            state.app_log_error.as_deref(),
        )
        .map(Message::Settings),
    };
    // Маппинг и «Профили» занимают весь viewport: скроллится только
    // инспектор/список профилей, страница не скроллится в пустоту.
    // Остальные разделы — скролл.
    let content: Element<'_, Message> = if matches!(state.page, Page::Mapping | Page::Overview) {
        container(page_content)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    } else {
        scrollable(page_content)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    };
    let main_col = column![header(state), content, status_bar(state)]
        .spacing(10)
        .padding([12, 16]);
    row![
        sidebar(state),
        main_col.width(Length::Fill).height(Length::Fill),
    ]
    .spacing(12)
    .padding(12)
    .into()
}

/// Статус-строка: состояние черновика и тосты последних операций.
fn status_bar(state: &FlyStation) -> Element<'_, Message> {
    let draft_status = match &state.draft {
        Some(draft) => {
            if draft.is_dirty() {
                "черновик изменён — «Применить» отправит его в сервис, «Сохранить» запишет в файл"
            } else {
                "все изменения сохранены"
            }
        }
        None => state
            .draft_error
            .as_deref()
            .unwrap_or("черновик профиля загружается…"),
    };
    let mut col = column![text(draft_status).size(12).style(theme::muted_style)].spacing(4);
    for (i, toast) in state.toasts.iter().enumerate() {
        col = col.push(
            row![
                text(toast.text.clone()).size(13),
                iced::widget::horizontal_space().width(Length::Fill),
                button(icon::icon(Icon::Close, 12.0, Tone::Text))
                    .style(theme::secondary_style)
                    .padding([4, 6])
                    .on_press(Message::DismissToast(i)),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        );
    }
    col.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn landing_is_mapping() {
        assert_eq!(FlyStation::default().page, Page::Mapping);
        assert_eq!(FlyStation::default().mapping_panel, MappingPanel::Button);
    }

    #[test]
    fn set_panel_switches_inspector_and_stops_key_capture() {
        let mut state = FlyStation {
            layout_key_capture: true,
            ..Default::default()
        };
        let _ = update(&mut state, Message::SetPanel(MappingPanel::Combos));
        assert_eq!(state.mapping_panel, MappingPanel::Combos);
        assert!(!state.layout_key_capture);
    }

    #[test]
    fn selecting_button_opens_button_panel() {
        let mut state = FlyStation {
            mapping_panel: MappingPanel::Bindings,
            ..Default::default()
        };
        let _ = update(
            &mut state,
            Message::Layout(LayoutMessage::SelectButton("A".into())),
        );
        assert_eq!(state.mapping_panel, MappingPanel::Button);
        assert_eq!(state.layout_selected.as_deref(), Some("A"));
    }

    #[test]
    fn disclosure_toggles_flip_state() {
        let mut state = FlyStation::default();
        let _ = update(&mut state, Message::Layout(LayoutMessage::ToggleAdvanced));
        assert!(state.advanced_open);
        let _ = update(&mut state, Message::Analog(AnalogMessage::ToggleZones));
        assert!(state.zones_open);
        let _ = update(&mut state, Message::ToggleGyroAdvanced);
        assert!(state.gyro_advanced_open);
    }

    #[test]
    fn first_tick_autostarts_daemon_only_once() {
        let mut state = FlyStation::default();
        let _ = update(&mut state, Message::Tick);
        assert!(state.daemon_autostart_done);
        assert!(state.daemon_starting);
        let _ = update(&mut state, Message::DaemonStarted(Ok(false)));
        assert!(!state.daemon_starting);
        // Демон так и не ответил, но повторного автозапуска нет.
        let _ = update(&mut state, Message::Tick);
        assert!(!state.daemon_starting);
    }

    #[test]
    fn daemon_started_success_clears_errors_and_toasts() {
        let mut state = FlyStation {
            draft_error: Some("сервис недоступен".into()),
            profiles_error: Some("сервис недоступен".into()),
            motion_error: Some("сервис недоступен".into()),
            daemon_starting: true,
            ..Default::default()
        };
        let _ = update(&mut state, Message::DaemonStarted(Ok(true)));
        assert!(!state.daemon_starting);
        assert!(state.draft_error.is_none());
        assert!(state.profiles_error.is_none());
        assert!(state.motion_error.is_none());
        assert!(state
            .toasts
            .iter()
            .any(|t| t.text.contains("сервис запущен")));
    }

    #[test]
    fn daemon_started_failure_toasts_and_keeps_errors() {
        let mut state = FlyStation {
            draft_error: Some("сервис недоступен".into()),
            daemon_starting: true,
            ..Default::default()
        };
        let _ = update(
            &mut state,
            Message::DaemonStarted(Err("бинарник не найден".into())),
        );
        assert!(!state.daemon_starting);
        assert!(state.draft_error.is_some());
        assert!(state
            .toasts
            .iter()
            .any(|t| t.text.contains("не удалось запустить сервис")));
    }

    fn connected_status() -> DaemonStatus {
        DaemonStatus {
            protocol_version: 1,
            daemon_version: "test".into(),
            pid: 1,
            uptime_ms: 0,
            device_connected: true,
            device_path: None,
            device_kind: "flydigi-v1".into(),
            frames_hz: 0,
            latency_p50_us: 0,
            latency_p95_us: 0,
            latency_max_us: 0,
        }
    }

    #[test]
    fn xinput_status_is_detected_by_device_kind() {
        let mut state = FlyStation {
            status: Some(connected_status()),
            ..Default::default()
        };
        assert!(!is_xinput(&state));
        state.status.as_mut().unwrap().device_kind = "xinput".into();
        assert!(is_xinput(&state));
    }

    fn recording_state() -> FlyStation {
        let mut state = FlyStation {
            status: Some(connected_status()),
            draft: Some(ProfileDraft::new(Profile::default())),
            ..Default::default()
        };
        let _ = update(&mut state, Message::Combos(CombosMessage::StartRecording));
        // Старт в прошлом — события тестов проходят фильтр по времени.
        if let Some(rec) = &mut state.macro_recording {
            rec.start_wall_ms = 1000;
        }
        state
    }

    #[test]
    fn start_recording_requires_connected_device() {
        let mut state = FlyStation::default();
        let _ = update(&mut state, Message::Combos(CombosMessage::StartRecording));
        assert!(state.macro_recording.is_none());
        assert!(state
            .toasts
            .iter()
            .any(|t| t.text.contains("запись недоступна")));
    }

    #[test]
    fn start_recording_opens_macros_panel() {
        let mut state = FlyStation {
            status: Some(connected_status()),
            draft: Some(ProfileDraft::new(Profile::default())),
            page: Page::Settings,
            ..Default::default()
        };
        let _ = update(&mut state, Message::Combos(CombosMessage::StartRecording));
        assert!(state.macro_recording.is_some());
        assert_eq!(state.page, Page::Mapping);
        assert_eq!(state.mapping_panel, MappingPanel::Combos);
    }

    #[test]
    fn stop_recording_finalizes_into_draft_combo() {
        let mut state = recording_state();
        let _ = update(&mut state, Message::Combos(CombosMessage::StopRecording));
        assert!(state.macro_recording.as_ref().unwrap().finishing);
        let events = vec![
            InputEvent {
                seq: 1,
                timestamp_ms: 1100,
                button: "A".into(),
                pressed: true,
                analog: None,
            },
            InputEvent {
                seq: 2,
                timestamp_ms: 1180,
                button: "A".into(),
                pressed: false,
                analog: None,
            },
        ];
        let _ = update(&mut state, Message::MacroEventsLoaded(Ok(events)));
        assert!(state.macro_recording.is_none());
        let draft = state.draft.as_ref().unwrap();
        assert_eq!(draft.current().combos.len(), 1);
        let combo = &draft.current().combos[0];
        assert_eq!(combo.name, "макрос1");
        assert_eq!(combo.steps.len(), 3);
        assert_eq!(combo.repeat, 1);
        assert_eq!(state.combo_selected, Some(0));
        assert!(state
            .toasts
            .iter()
            .any(|t| t.text.contains("макрос записан")));
    }

    #[test]
    fn empty_recording_does_not_create_combo() {
        let mut state = recording_state();
        let _ = update(&mut state, Message::Combos(CombosMessage::StopRecording));
        let _ = update(&mut state, Message::MacroEventsLoaded(Ok(vec![])));
        assert!(state.macro_recording.is_none());
        assert!(state.draft.as_ref().unwrap().current().combos.is_empty());
        assert!(state.toasts.iter().any(|t| t.text.contains("запись пуста")));
    }

    #[test]
    fn cancel_recording_clears_state() {
        let mut state = recording_state();
        let _ = update(&mut state, Message::Combos(CombosMessage::CancelRecording));
        assert!(state.macro_recording.is_none());
        assert!(state.toasts.iter().any(|t| t.text.contains("отменена")));
    }

    #[test]
    fn recording_error_stops_and_toasts() {
        let mut state = recording_state();
        let _ = update(
            &mut state,
            Message::MacroEventsLoaded(Err("сервис недоступен".into())),
        );
        assert!(state.macro_recording.is_none());
        assert!(state
            .toasts
            .iter()
            .any(|t| t.text.contains("запись прервана")));
    }

    #[test]
    fn combo_key_capture_writes_step_code() {
        use input_engine::combos::ComboStep;
        let mut state = FlyStation {
            draft: Some(ProfileDraft::new(Profile::default())),
            ..Default::default()
        };
        let _ = update(&mut state, Message::Combos(CombosMessage::AddCombo));
        let _ = update(&mut state, Message::Combos(CombosMessage::CaptureKey(0, 0)));
        assert_eq!(state.combo_key_capture, Some((0, 0)));
        let _ = update(
            &mut state,
            Message::Combos(CombosMessage::KeyCaptured("KEY_T".into())),
        );
        assert!(state.combo_key_capture.is_none());
        let draft = state.draft.as_ref().unwrap();
        match &draft.current().combos[0].steps[0] {
            ComboStep::PressKey { code } => assert_eq!(code, "KEY_T"),
            other => panic!("ожидался PressKey, получен {other:?}"),
        }
        assert!(state
            .toasts
            .iter()
            .any(|t| t.text.contains("клавиша записана")));
    }

    #[test]
    fn combo_button_capture_writes_step_code() {
        use input_engine::combos::ComboStep;
        let mut state = FlyStation {
            draft: Some(ProfileDraft::new(Profile::default())),
            status: Some(connected_status()),
            ..Default::default()
        };
        let _ = update(&mut state, Message::Combos(CombosMessage::AddCombo));
        // Шаг PressButton добавляется в конец (индекс 3).
        let _ = update(
            &mut state,
            Message::Combos(CombosMessage::AddStep(
                0,
                combos::StepKindChoice::PressButton,
            )),
        );
        // Первый запрос (since 0) только продвигает seq за историю буфера.
        let _ = update(
            &mut state,
            Message::Combos(CombosMessage::CaptureButton(0, 3)),
        );
        assert_eq!(state.combo_button_capture, Some((0, 3)));
        assert!(!state.combo_button_armed);
        let _ = update(
            &mut state,
            Message::ComboButtonEventsLoaded(Ok(vec![InputEvent {
                seq: 5,
                timestamp_ms: 100,
                button: "B".into(),
                pressed: true,
                analog: None,
            }])),
        );
        assert!(state.combo_button_armed);
        assert_eq!(state.combo_button_seq, 5);
        // Новое нажатие после armed записывает кнопку в шаг.
        let _ = update(
            &mut state,
            Message::ComboButtonEventsLoaded(Ok(vec![InputEvent {
                seq: 6,
                timestamp_ms: 200,
                button: "A".into(),
                pressed: true,
                analog: None,
            }])),
        );
        assert!(state.combo_button_capture.is_none());
        match &state.draft.as_ref().unwrap().current().combos[0].steps[3] {
            ComboStep::PressButton { code } => assert_eq!(code, "A"),
            other => panic!("ожидался PressButton, получен {other:?}"),
        }
        assert!(state
            .toasts
            .iter()
            .any(|t| t.text.contains("кнопка записана")));
    }

    #[test]
    fn chord_editor_adds_changes_and_deletes_targets() {
        let mut state = FlyStation {
            draft: Some(ProfileDraft::new(Profile::default())),
            layout_selected: Some("M1".into()),
            ..Default::default()
        };
        let _ = update(
            &mut state,
            Message::Layout(LayoutMessage::SetActionKind(ActionKindChoice::Chord)),
        );
        // По умолчанию две цели (Ctrl+C).
        fn targets(state: &FlyStation) -> Vec<String> {
            match &state.draft.as_ref().unwrap().current().layers[0].map["M1"] {
                Action::Chord { targets } => targets.clone(),
                other => panic!("ожидался Chord, получен {other:?}"),
            }
        }
        assert_eq!(targets(&state).len(), 2);
        let _ = update(&mut state, Message::Layout(LayoutMessage::AddChordTarget));
        assert_eq!(targets(&state).len(), 3);
        let _ = update(
            &mut state,
            Message::Layout(LayoutMessage::ChordTargetChanged(2, "KEY_V".into())),
        );
        assert_eq!(targets(&state)[2], "key:KEY_V");
        let _ = update(
            &mut state,
            Message::Layout(LayoutMessage::ChordTargetKindChanged(
                2,
                layout::ChordTargetKind::Mouse,
            )),
        );
        assert_eq!(targets(&state)[2], "mouse:BTN_LEFT");
        let _ = update(
            &mut state,
            Message::Layout(LayoutMessage::DeleteChordTarget(0)),
        );
        assert_eq!(targets(&state).len(), 2);
        assert!(state.draft.as_ref().unwrap().current().validate().is_ok());
    }

    #[test]
    fn curve_preset_and_point_drag_edit_draft() {
        let mut state = FlyStation {
            draft: Some(ProfileDraft::new(Profile::default())),
            analog_control: AnalogControl::LeftStick,
            ..Default::default()
        };
        let _ = update(
            &mut state,
            Message::Analog(AnalogMessage::ApplyCurvePreset(
                crate::pages::analog::CurvePreset::Custom,
            )),
        );
        fn points(state: &FlyStation) -> Vec<(f32, f32)> {
            match &state
                .draft
                .as_ref()
                .unwrap()
                .current()
                .analog
                .left_stick
                .curve
            {
                Curve::Custom { points } => points.clone(),
                other => panic!("ожидалась Custom, получен {other:?}"),
            }
        }
        assert_eq!(points(&state).len(), 7);
        // Перетаскивание interior точки меняет y, концы закреплены.
        let _ = update(
            &mut state,
            Message::Analog(AnalogMessage::CustomPointChanged(3, 0.8)),
        );
        assert!((points(&state)[3].1 - 0.8).abs() < 1e-6);
        let _ = update(
            &mut state,
            Message::Analog(AnalogMessage::CustomPointChanged(0, 0.9)),
        );
        assert_eq!(points(&state)[0], (0.0, 0.0));
        assert!(state.draft.as_ref().unwrap().current().validate().is_ok());
    }

    #[test]
    fn number_edit_applies_and_clamps_to_engine_limits() {
        use input_engine::combos::ComboStep;
        let mut state = FlyStation {
            draft: Some(ProfileDraft::new(Profile::default())),
            ..Default::default()
        };
        let _ = update(&mut state, Message::Combos(CombosMessage::AddCombo));
        // Повторы: слайдер до 100, ручной ввод до 1000 (лимит движка).
        let _ = update(
            &mut state,
            Message::Combos(CombosMessage::NumberEditStarted(NumberTarget::ComboRepeat(
                0,
            ))),
        );
        assert!(state.number_edit.is_some());
        let _ = update(
            &mut state,
            Message::Combos(CombosMessage::NumberTextChanged("5000".into())),
        );
        let _ = update(&mut state, Message::Combos(CombosMessage::NumberSubmitted));
        assert!(state.number_edit.is_none());
        assert_eq!(
            state.draft.as_ref().unwrap().current().combos[0].repeat,
            1000
        );
        // Пауза: слайдер до 10000, ручной ввод до 60000.
        let _ = update(
            &mut state,
            Message::Combos(CombosMessage::NumberEditStarted(NumberTarget::ComboStep(
                0, 1,
            ))),
        );
        let _ = update(
            &mut state,
            Message::Combos(CombosMessage::NumberTextChanged("90000".into())),
        );
        let _ = update(&mut state, Message::Combos(CombosMessage::NumberSubmitted));
        match &state.draft.as_ref().unwrap().current().combos[0].steps[1] {
            ComboStep::Pause { ms } => assert_eq!(*ms, 60_000),
            other => panic!("ожидалась пауза, получен {other:?}"),
        }
        // Нечисло → тост, значение не меняется.
        let _ = update(
            &mut state,
            Message::Combos(CombosMessage::NumberEditStarted(NumberTarget::ComboRepeat(
                0,
            ))),
        );
        let _ = update(
            &mut state,
            Message::Combos(CombosMessage::NumberTextChanged("abc".into())),
        );
        let _ = update(&mut state, Message::Combos(CombosMessage::NumberSubmitted));
        assert_eq!(
            state.draft.as_ref().unwrap().current().combos[0].repeat,
            1000
        );
        assert!(state
            .toasts
            .iter()
            .any(|t| t.text.contains("введите число")));
    }

    #[test]
    fn log_toggle_opens_and_closes() {
        let mut state = FlyStation::default();
        assert!(!state.app_log_open);
        let _ = update(&mut state, Message::Settings(SettingsMessage::ToggleLog));
        assert!(state.app_log_open);
        let _ = update(&mut state, Message::Settings(SettingsMessage::ToggleLog));
        assert!(!state.app_log_open);
    }

    #[test]
    fn service_op_done_clears_busy_and_toasts() {
        let mut state = FlyStation {
            service_busy: true,
            daemon_starting: true,
            draft_error: Some("сервис недоступен".into()),
            ..Default::default()
        };
        let _ = update(
            &mut state,
            Message::ServiceOpDone(Ok("сервис установлен и запущен".into())),
        );
        assert!(!state.service_busy);
        assert!(!state.daemon_starting);
        assert!(state.draft_error.is_none());
        assert!(state
            .toasts
            .iter()
            .any(|t| t.text.contains("сервис установлен")));
        let _ = update(
            &mut state,
            Message::ServiceOpDone(Err("systemctl недоступен".into())),
        );
        assert!(state
            .toasts
            .iter()
            .any(|t| t.text.contains("ошибка операции с сервисом")));
    }

    #[test]
    fn navigate_overview_clears_profiles_error() {
        let mut state = FlyStation {
            profiles_error: Some("сервис недоступен".into()),
            page: Page::Settings,
            ..Default::default()
        };
        let _ = update(&mut state, Message::Navigate(Page::Overview));
        assert_eq!(state.page, Page::Overview);
        assert!(state.profiles_error.is_none());
    }

    #[test]
    fn toasts_expire_after_ttl_and_dismiss_by_cross() {
        let mut state = FlyStation::default();
        push_toast(&mut state, "профиль применён: test".into());
        assert_eq!(state.toasts.len(), 1);
        // Крестик закрывает сразу.
        let _ = update(&mut state, Message::DismissToast(0));
        assert!(state.toasts.is_empty());
        // Автопропадание через 10 секунд, свежие остаются.
        push_toast(&mut state, "старый тост".into());
        state.toasts[0].born_ms = macro_recorder::now_wall_ms().saturating_sub(TOAST_TTL_MS + 1);
        push_toast(&mut state, "свежий тост".into());
        let _ = update(&mut state, Message::Tick);
        assert_eq!(state.toasts.len(), 1);
        assert_eq!(state.toasts[0].text, "свежий тост");
    }

    #[test]
    fn zone_mapping_editor_builds_engine_strings() {
        let mut p = Profile::default();
        p.analog
            .left_stick
            .zones
            .push(input_engine::analog::AnalogZone {
                name: "z1".into(),
                min: 0.2,
                max: 0.8,
                mappings: vec![],
            });
        let mut state = FlyStation {
            draft: Some(ProfileDraft::new(p)),
            analog_control: AnalogControl::LeftStick,
            ..Default::default()
        };
        let _ = update(
            &mut state,
            Message::Analog(AnalogMessage::AddZoneMapping(0)),
        );
        let _ = update(
            &mut state,
            Message::Analog(AnalogMessage::ZoneMappingKindChanged(
                0,
                0,
                analog::ZoneMappingKind::Mouse,
            )),
        );
        let _ = update(
            &mut state,
            Message::Analog(AnalogMessage::ZoneMappingTargetChanged(
                0,
                0,
                "BTN_WHEEL_UP".into(),
            )),
        );
        assert_eq!(
            state
                .draft
                .as_ref()
                .unwrap()
                .current()
                .analog
                .left_stick
                .zones[0]
                .mappings,
            vec!["mouse:BTN_WHEEL_UP".to_string()]
        );
        // Лимит 3 маппинга на зону.
        let _ = update(
            &mut state,
            Message::Analog(AnalogMessage::AddZoneMapping(0)),
        );
        let _ = update(
            &mut state,
            Message::Analog(AnalogMessage::AddZoneMapping(0)),
        );
        let _ = update(
            &mut state,
            Message::Analog(AnalogMessage::AddZoneMapping(0)),
        );
        assert_eq!(
            state
                .draft
                .as_ref()
                .unwrap()
                .current()
                .analog
                .left_stick
                .zones[0]
                .mappings
                .len(),
            3
        );
        let _ = update(
            &mut state,
            Message::Analog(AnalogMessage::DeleteZoneMapping(0, 1)),
        );
        assert_eq!(
            state
                .draft
                .as_ref()
                .unwrap()
                .current()
                .analog
                .left_stick
                .zones[0]
                .mappings
                .len(),
            2
        );
        assert!(
            state.draft.as_ref().unwrap().current().validate().is_ok(),
            "{:?}",
            state.draft.as_ref().unwrap().current().validate()
        );
    }

    #[test]
    fn number_edit_routes_to_analog_device_and_motion() {
        let mut state = FlyStation {
            draft: Some(ProfileDraft::new(Profile::default())),
            motion: Some(MotionSettings::from(&Profile::default())),
            ..Default::default()
        };
        // Deadzone аналога: запятая как разделитель тоже принимается.
        let _ = update(
            &mut state,
            Message::Analog(AnalogMessage::NumberEditStarted(NumberTarget::Deadzone(
                AnalogControl::RightStick,
            ))),
        );
        let _ = update(
            &mut state,
            Message::Analog(AnalogMessage::NumberTextChanged("0,35".into())),
        );
        let _ = update(&mut state, Message::Analog(AnalogMessage::NumberSubmitted));
        assert!(
            (state
                .draft
                .as_ref()
                .unwrap()
                .current()
                .analog
                .right_stick
                .deadzone
                - 0.35)
                .abs()
                < 1e-6
        );
        // Яркость LED: кламп 0..100.
        let _ = update(
            &mut state,
            Message::Device(DeviceMessage::NumberEditStarted(
                NumberTarget::LedBrightness,
            )),
        );
        let _ = update(
            &mut state,
            Message::Device(DeviceMessage::NumberTextChanged("250".into())),
        );
        let _ = update(&mut state, Message::Device(DeviceMessage::NumberSubmitted));
        assert_eq!(state.led_brightness, 100.0);
        // Чувствительность gyro: ручной ввод до 100 (лимит движка).
        let _ = update(
            &mut state,
            Message::Motion(MotionMessage::NumberEditStarted(NumberTarget::GyroSensX)),
        );
        let _ = update(
            &mut state,
            Message::Motion(MotionMessage::NumberTextChanged("500".into())),
        );
        let _ = update(&mut state, Message::Motion(MotionMessage::NumberSubmitted));
        assert_eq!(state.motion.as_ref().unwrap().gyro.sensitivity_x, 100.0);
    }

    #[test]
    fn number_edit_turbo_rate_clamps_to_engine_limit() {
        let mut p = Profile::default();
        p.layers[0].map.insert(
            "A".into(),
            Action::Turbo {
                code: "B".into(),
                rate_hz: 10,
            },
        );
        let mut state = FlyStation {
            draft: Some(ProfileDraft::new(p)),
            layout_selected: Some("A".into()),
            ..Default::default()
        };
        let _ = update(
            &mut state,
            Message::Layout(LayoutMessage::NumberEditStarted(NumberTarget::TurboRate)),
        );
        let _ = update(
            &mut state,
            Message::Layout(LayoutMessage::NumberTextChanged("99".into())),
        );
        let _ = update(&mut state, Message::Layout(LayoutMessage::NumberSubmitted));
        match &state.draft.as_ref().unwrap().current().layers[0].map["A"] {
            Action::Turbo { rate_hz, .. } => assert_eq!(*rate_hz, 50),
            other => panic!("ожидался Turbo, получен {other:?}"),
        }
    }
}
