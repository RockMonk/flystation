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
use crate::pages::rumble_patterns::{self, RumblePatternsMessage};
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
    /// Паттерны вибрации: глобальная библиотека + конструктор шагов.
    RumblePatterns,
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
    /// Панель «Паттерны вибрации»: глобальная библиотека (из демона),
    /// выбранный индекс и локальная редактируемая копия паттерна.
    rumble_lib: Vec<input_engine::rumble::RumblePattern>,
    rumble_lib_error: Option<String>,
    rumble_lib_in_flight: bool,
    rumble_sel: Option<usize>,
    rumble_edit: Option<input_engine::rumble::RumblePattern>,
    rumble_advanced: bool,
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
            rumble_lib: Vec::new(),
            rumble_lib_error: None,
            rumble_lib_in_flight: false,
            rumble_sel: None,
            rumble_edit: None,
            rumble_advanced: false,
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
    RumblePatterns(RumblePatternsMessage),
    Settings(SettingsMessage),
    AppSettingsLoaded(AppSettings),
    AppSettingsSaved(Result<(), String>),
    LogLoaded(Result<String, String>),
    LedLoaded(u64, Result<String, String>),
    DeviceConfigLoaded(u64, Result<String, String>),
    LedWriteDone(Result<(), String>),
    RumbleTestDone(Result<(), String>),
    RumbleLibLoaded(Result<Vec<input_engine::rumble::RumblePattern>, String>),
    RumblePatternSaved(Result<(), String>),
    RumblePatternDeleted(Result<(), String>),
    RumblePreviewDone(Result<(), String>),
    RumblePreviewStopped(Result<(), String>),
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
    GoRumblePatterns,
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

// Разбиение монолита (аудит 2026-12-13, этап C): обработчики разделов,
// задачи и представления вынесены в app/*; здесь — типы и каркас.
mod helpers;
mod subscription;
mod tasks;
mod update;
mod update_analog;
mod update_combos;
mod update_device;
mod update_layout;
mod update_motion;
mod update_profiles;
mod update_radial;
mod update_rumble;
mod update_rumble_patterns;
mod update_settings;
mod view_chrome;
mod view_mapping;
mod view_nav;
mod view_overview;
mod view_profiles;

pub(crate) use helpers::*;
pub(crate) use subscription::*;
pub(crate) use tasks::*;
pub(crate) use update::*;
pub(crate) use update_analog::*;
pub(crate) use update_combos::*;
pub(crate) use update_device::*;
pub(crate) use update_layout::*;
pub(crate) use update_motion::*;
pub(crate) use update_profiles::*;
pub(crate) use update_radial::*;
pub(crate) use update_rumble::*;
pub(crate) use update_rumble_patterns::*;
pub(crate) use update_settings::*;
pub(crate) use view_chrome::*;
pub(crate) use view_mapping::*;
pub(crate) use view_nav::*;
pub(crate) use view_overview::*;
pub(crate) use view_profiles::*;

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
    RumblePatterns,
    Light,
    Profiles,
    Tester,
    Settings,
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

#[cfg(test)]
mod tests;
