//! FlyStation application shell (UI 2.0, stages 6c.2–6c.3):
//! sidebar with 4 sections (Profiles / Mapping / Lighting / Settings),
//! header with the profile and an explicit "Apply", status bar.
//! Landing — Mapping: vector pad + contextual inspector.
//! All IPC calls go through Task, update/view perform no
//! blocking I/O.
//!
//! The profile draft (`ProfileDraft`) is the single source of edits:
//! "Apply" sends ApplyProfile to the daemon, "Save" writes TOML
//! without applying, Revert/Undo/Redo manage the draft. Toasts are
//! non-blocking result notifications: a close button on the right and
//! auto-dismiss after 10 seconds.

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
use crate::widgets::pad_diagram::{PadDiagram, PadLive, PadLiveKey, PadView};
use flystation_ipc::{DaemonStatus, DeviceInfo, InputEvent, LiveState, MotionSettings};
use iced::widget::{button, canvas, column, container, pick_list, row, text, text_input};
use iced::{Alignment, Element, Length, Subscription, Task};
use input_engine::activators::{ActivatorConfig, ActivatorKind};
use input_engine::analog::Curve;
use input_engine::profile::{Action, Profile};
use std::time::{Duration, Instant};

/// Toast kind (colored dot + accent border on the left).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Warning,
    Error,
}

/// Toast action ("Undo"/"Redo" button): restoring
/// a deleted profile from the saved TOML or lifting the mute.
#[derive(Debug, Clone)]
pub enum ToastAction {
    RestoreProfile(String),
    UnmuteOutput,
}

/// Toast notification: text, visual kind, hold duration and optional action.
#[derive(Debug, Clone)]
pub struct Toast {
    pub text: String,
    pub kind: ToastKind,
    pub ttl_ms: u64,
    pub action: Option<ToastAction>,
}

/// TTL of a toast with an "Undo" action (profile deletion): 10 s,
/// so there is time to undo. Regular toasts live 5 s (mockup: 4–6 s).
const TOAST_TTL_MS: u64 = 10_000;
const TOAST_TTL_DEFAULT_MS: u64 = 5_000;

/// Status-bar notification animation phases. A new notification slides up
/// from below; it leaves upward either after its hold time or immediately
/// when another notification arrives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ToastPhase {
    #[default]
    Idle,
    Entering,
    Holding,
    Leaving,
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ToastAnim {
    pub phase: ToastPhase,
    pub since_ms: u64,
    /// Vertical offset fraction when leaving starts (1 = below, 0 = visible).
    pub from_y: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    /// "Device" screen: hero + live gamepad render (no profile/layers).
    Overview,
    #[default]
    Mapping,
    Device,
    Settings,
    /// "Profiles" screen: library + profile preview with layers.
    Profiles,
}

/// Settings panel in mapping: what is shown in the bottom panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MappingPanel {
    #[default]
    Button,
    Analog,
    Gyro,
    Combos,
    Radial,
    Rumble,
    /// Rumble patterns: global library + step builder.
    RumblePatterns,
    /// Input tester: raw values from LiveState + CSV recording.
    Tester,
}

pub struct FlyStation {
    page: Page,
    status: Option<DaemonStatus>,
    error: Option<String>,
    profile_name: Option<String>,
    /// Active profile file stem (from the daemon) — marks the active row in the
    /// list unambiguously (names can collide). None for old daemons/no profile.
    active_stem: Option<String>,
    /// File stem the current draft was loaded from (None for a new unsaved draft).
    /// Sent with ApplyProfile so the daemon reports the correct active identity.
    draft_stem: Option<String>,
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
    toast_anim: ToastAnim,
    profiles: Vec<flystation_ipc::ProfileSummary>,
    profiles_error: Option<String>,
    /// Viewing someone else's profile in "Profiles": the profile and the file stem.
    /// The draft and the applied profile are not changed by this.
    preview_profile: Option<Profile>,
    preview_stem: Option<String>,
    new_profile_name: String,
    confirm_delete: Option<String>,
    export_path: String,
    import_path: String,
    layout_selected: Option<String>,
    layout_layer: Option<String>,
    layout_search: String,
    bindings_open: bool,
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
    sleep_minutes: Option<u8>,
    /// Slider position for the sleep timer (draft; committed on release).
    sleep_draft: Option<u8>,
    sleep_error: Option<String>,
    led_color_text: String,
    led_rgb: [u8; 3],
    led_brightness: f32,
    led_speed: f32,
    device_busy: bool,
    combo_selected: Option<usize>,
    radial_selected: Option<usize>,
    app_settings: AppSettings,
    app_settings_loaded: bool,
    /// Language chosen before the asynchronous settings load finished.
    /// The loaded file must not overwrite this explicit user choice.
    pending_language: Option<Lang>,
    app_log: Option<String>,
    app_log_error: Option<String>,
    daemon_starting: bool,
    daemon_autostart_done: bool,
    macro_recording: Option<MacroRecording>,
    combo_key_capture: Option<(usize, usize)>,
    /// Capturing a gamepad button into a macro step: (combo, step), the last
    /// seq of the event buffer and the "skipped old events" flag.
    combo_button_capture: Option<(usize, usize)>,
    combo_button_seq: u64,
    combo_button_armed: bool,
    /// "Rumble response" panel: motor strength 0..=255 and test duration.
    rumble_left: f32,
    rumble_right: f32,
    rumble_left_trigger: f32,
    rumble_right_trigger: f32,
    rumble_duration_ms: f32,
    /// "Rumble patterns" panel: global library (from the daemon),
    /// selected index and a local editable copy of the pattern.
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
    /// System tray (owner request 2026-12-21): true when the tray icon was
    /// created — the window close button then hides to the tray instead of
    /// exiting; exit is only via the tray menu. Set once at boot (main.rs).
    pub(crate) tray_active: bool,
    // --- Polling (audit stage 4): in-flight guard + response seq ---
    // Tick/LiveTick no longer spawn parallel tasks of the same type:
    // while a request is in flight, new ones do not start; a response with an old seq
    // (stale after a force restart) is ignored entirely.
    snapshot_seq: u64,
    snapshot_in_flight: bool,
    live_seq: u64,
    live_in_flight: bool,
    // Adaptive live polling: while the pad is at rest the interval
    // backs off 33 ms -> 66 -> 133 -> 200 ms; any input resets it.
    last_live_poll: Instant,
    live_poll_interval: Duration,
    live_idle_polls: u32,
    motion_seq: u64,
    motion_in_flight: bool,
    profile_seq: u64,
    profile_in_flight: bool,
    profiles_seq: u64,
    profiles_in_flight: bool,
    // --- Multi-gamepad switcher (Phase 2, user request 2026-12-20) ---
    /// Connected pads from ListDevices; the active one is marked.
    devices: Vec<flystation_ipc::DeviceSummary>,
    /// The pad pinned via SelectDevice (None = automatic priority selection).
    selected_device: Option<String>,
    devices_seq: u64,
    devices_in_flight: bool,
    led_seq: u64,
    led_in_flight: bool,
    device_seq: u64,
    device_in_flight: bool,
    sleep_seq: u64,
    sleep_in_flight: bool,
    macro_poll_seq: u64,
    macro_poll_in_flight: bool,
    button_poll_seq: u64,
    button_poll_in_flight: bool,
    /// Output mute state confirmed by the daemon (indicator).
    output_muted: bool,
    /// Errors of snapshot parts while the daemon is alive (distinguishable states).
    snapshot_profile_error: Option<String>,
    snapshot_device_info_error: Option<String>,
    // --- Redesign 2026-12-11: adapter, responsiveness, palette, tester ---
    /// Unified access to the backend (DaemonBackend or MockBackend).
    backend: std::sync::Arc<dyn DeviceBackend>,
    /// Window width (responsive: <1200 inspector moves down, <900 compact sidebar).
    window_width: f32,
    /// Gamepad navigation focus: index in the sidebar section list.
    nav_focus: usize,
    /// Buttons of the previous LiveState frame (edge detection for D-pad/A/B).
    prev_nav_buttons: Vec<String>,
    /// Whether the command palette is open (Ctrl+K).
    palette_open: bool,
    palette_query: String,
    /// Tester CSV recording (LiveState rows).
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
            active_stem: None,
            draft_stem: None,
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
            toast_anim: ToastAnim::default(),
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
            bindings_open: false,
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
            sleep_minutes: None,
            sleep_draft: None,
            sleep_error: None,
            led_color_text: "FF0000".to_string(),
            led_rgb: [255, 0, 0],
            led_brightness: 100.0,
            led_speed: 0.0,
            device_busy: false,
            combo_selected: None,
            radial_selected: None,
            app_settings: AppSettings::default(),
            app_settings_loaded: false,
            pending_language: None,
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
            tray_active: false,
            snapshot_seq: 0,
            snapshot_in_flight: false,
            live_seq: 0,
            live_in_flight: false,
            last_live_poll: Instant::now() - Duration::from_secs(1),
            live_poll_interval: Duration::from_millis(33),
            live_idle_polls: 0,
            motion_seq: 0,
            motion_in_flight: false,
            profile_seq: 0,
            profile_in_flight: false,
            profiles_seq: 0,
            profiles_in_flight: false,
            devices: Vec::new(),
            selected_device: None,
            devices_seq: 0,
            devices_in_flight: false,
            led_seq: 0,
            led_in_flight: false,
            device_seq: 0,
            device_in_flight: false,
            sleep_seq: 0,
            sleep_in_flight: false,
            macro_poll_seq: 0,
            macro_poll_in_flight: false,
            button_poll_seq: 0,
            button_poll_in_flight: false,
            output_muted: false,
            snapshot_profile_error: None,
            snapshot_device_info_error: None,
            backend: adapter::default_backend(),
            window_width: 1440.0,
            // The landing section is Buttons, the second sidebar entry.
            nav_focus: 1,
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
    ProfileLoaded(u64, Result<(String, String, Option<String>), String>),
    Motion(MotionMessage),
    DraftApply,
    DraftSave,
    DraftRevert,
    DraftUndo,
    DraftRedo,
    /// Re-bind the draft to the connected gamepad's device type
    /// (user request 2026-12-20): fixes profiles stamped with a
    /// transport mode the pad has since left (XInput → DInput).
    DraftRetarget,
    SetOutputDevice(String),
    FocusLayoutSearch,
    ToggleBindings,
    SidebarHandle(crate::widgets::sidebar_handle::SidebarHandleMessage),
    ProfileApplied(Result<String, String>),
    ProfileSaved(Result<(String, Option<String>), String>),
    DismissToast(usize),
    /// Animation/auto-dismiss timer for the status-bar notification.
    ToastTick,
    LiveTick,
    LiveStateLoaded(u64, Result<LiveState, String>),
    ProfilesLoaded(u64, Result<Vec<flystation_ipc::ProfileSummary>, String>),
    /// Multi-gamepad switcher (Phase 2): the connected pads + pinned selection.
    DevicesLoaded(
        u64,
        Result<(Vec<flystation_ipc::DeviceSummary>, Option<String>), String>,
    ),
    /// Choose the active pad (None = automatic priority selection).
    SelectDevice(Option<String>),
    DeviceSelected(Result<(), String>),
    Profiles(ProfilesMessage),
    NamedProfileForApply {
        stem: String,
        result: Result<(String, String), String>,
    },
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
        /// TOML before deletion (for the undo toast); None — failed to read.
        toml: Option<String>,
        result: Result<(), String>,
    },
    /// Profile read before deletion: next — the deletion itself with the TOML.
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
    /// Silent autosave result (language, sidebar width): only errors toast.
    AppSettingsAutosaved(Result<(), String>),
    LogLoaded(Result<String, String>),
    LedLoaded(u64, Result<String, String>),
    DeviceConfigLoaded(u64, Result<String, String>),
    SleepLoaded(u64, Result<u8, String>),
    SleepWriteDone(Result<u8, String>),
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
    // --- Redesign 2026-12-11 ---
    /// Window resize (responsive breakpoints 1200/900).
    WindowResized(f32),
    /// Ctrl+K: open/close the command palette.
    TogglePalette,
    PaletteQuery(String),
    PaletteRun(PaletteAction),
    /// Toast action button ("Undo"/"Redo" by index).
    ToastActionPressed(usize),
    /// Global output pause (daemon mute; protective lift after 10 s).
    ToggleOutputPause,
    /// Tester: start/stop CSV recording and export result.
    TesterToggleRecord,
    TesterExportDone(Result<String, String>),
    /// Sidebar section activation (mouse or gamepad navigation).
    ActivateSection(NavSection),
    /// Result of setting the host polling rate.
    PollingRateDone(Result<(), String>),
    // --- System tray (owner request 2026-12-21) ---
    /// Tray: show/restore the main window (menu or left click).
    TrayShow,
    /// Window lookup result for TrayShow.
    TrayShowReady(Option<iced::window::Id>),
    /// Tray menu «Выход»: graceful daemon stop, then UI exit.
    TrayExit,
    /// Daemon stop finished (or failed) — exit the UI.
    TrayExitReady,
    /// Window close request: close to tray when active, else exit.
    WindowCloseRequested(iced::window::Id),
}

/// Command palette action (Ctrl+K): search across shell actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteAction {
    GoDevice,
    GoButtons,
    GoSticks,
    GoTriggers,
    GoGyro,
    GoMacros,
    GoRadial,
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

/// Main window settings (redesign mockup): 1440×900, minimum 1024×720.
/// Shared by the boot task (main.rs) and the tray «Показать FlyStation»
/// (update_tray): close-to-tray really closes the window (winit cannot hide
/// windows on Wayland), and Show recreates it with identical parameters.
/// `exit_on_close_request: false` — the close button is handled by the app
/// (Message::WindowCloseRequested): close to tray, or exit without a tray.
pub fn main_window_settings() -> iced::window::Settings {
    iced::window::Settings {
        size: iced::Size::new(1440.0, 900.0),
        min_size: Some(iced::Size::new(1024.0, 720.0)),
        exit_on_close_request: false,
        ..iced::window::Settings::default()
    }
}

/// Boot state with settings already read from disk, so the first frame
/// and the tray menu use the saved language instead of the default.
pub fn with_loaded_app_settings(mut state: FlyStation, settings: AppSettings) -> FlyStation {
    i18n::set_current(settings.lang);
    state.app_settings = settings;
    state.app_settings_loaded = true;
    state.pending_language = None;
    state
}

// Splitting the monolith (audit 2026-12-13, stage C): section handlers,
// tasks and views moved into app/*; types and the shell live here.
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
mod update_tray;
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
pub(crate) use update_tray::*;
pub(crate) use view_chrome::*;
pub(crate) use view_mapping::*;
pub(crate) use view_nav::*;
pub(crate) use view_overview::*;
pub(crate) use view_profiles::*;

/// Sidebar section (redesign): order matches the mockup;
/// sections unavailable to the device are absent (capability-driven).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavSection {
    Device,
    Buttons,
    Sticks,
    Triggers,
    Gyro,
    Macros,
    Radial,
    Rumble,
    RumblePatterns,
    Light,
    Profiles,
    Tester,
    Settings,
}

pub fn view(state: &FlyStation) -> Element<'_, Message> {
    i18n::set_current(state.app_settings.lang);
    let page_content: Element<'_, Message> = match state.page {
        Page::Overview => overview_view(state),
        Page::Profiles => profiles_view(state),
        Page::Mapping => mapping_view(state),
        Page::Device => {
            if is_xinput(state) || is_switch_pro(state) || is_sony(state) {
                container(
                    column![
                        text(if is_switch_pro(state) {
                            crate::i18n::tr("У Switch Pro Controller нет конфига Flydigi и LED-подсветки: демон включает только светодиод игрока P1. Настройки подсветки доступны для Vader 4 Pro в DInput-режиме.", "Switch Pro Controller has no Flydigi config or LED lighting: the daemon only enables the P1 player LED. Lighting settings are available for Vader 4 Pro in DInput mode.")
                        } else if is_sony(state) {
                            crate::i18n::tr("У Sony-контроллеров нет Flydigi-конфига: подсветка (lightbar) пока не управляется, доступна только вибрация моторов ручек. Настройки подсветки Flydigi — для Vader в DInput-режиме.", "Sony controllers have no Flydigi config: the lightbar is not controlled yet; only grip motor rumble is available. Flydigi lighting settings are for Vader in DInput mode.")
                        } else {
                            crate::i18n::tr("В XInput-режиме подсветка и конфиг устройства недоступны: геймпад работает как Xbox 360 без HID-конфига Flydigi. Переключите геймпад в DInput, чтобы управлять LED.", "Lighting and device config are unavailable in XInput mode: the gamepad works as an Xbox 360 controller without the Flydigi HID config. Switch the gamepad to DInput to control the LEDs.")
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
        Page::Settings => settings_page::view(settings_page::SettingsViewState {
            settings: &state.app_settings,
            // Expensive (profile resolve + validation): only on Settings,
            // not on every view() for the live-tick pages.
            diagnostics: diagnostics_text(state),
            service: settings_page::ServiceView {
                installed: state.service_installed,
                running: state.status.is_some(),
                busy: state.service_busy || state.daemon_starting,
            },
            polling: settings_page::PollingView {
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
            sleep: settings_page::SleepView {
                supported: capabilities(state).has_sleep_timer,
                minutes: state.sleep_minutes,
                draft: state.sleep_draft,
                error: state.sleep_error.as_deref(),
                loading: state.sleep_in_flight,
                busy: state.device_busy,
            },
            log_open: state.app_log_open,
            log_tail: state.app_log.as_deref(),
            log_error: state.app_log_error.as_deref(),
        })
        .map(Message::Settings),
    };
    // Mapping and "Profiles" take the whole viewport: only the
    // inspector/profile list scrolls, the page does not scroll into emptiness.
    // Other sections — scrollable.
    let content: Element<'_, Message> =
        if matches!(state.page, Page::Mapping | Page::Overview | Page::Profiles) {
            container(page_content)
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        } else {
            theme::thin_scrollable(page_content)
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
        };
    // Radial overlay (4b): while the menu is open, we show the wheel with
    // the selected sector in a card under the header, so selection with the right
    // stick is visible without going into the editor. Selection and triggering
    // go through the engine/daemon, the overlay does not intercept in-game input.
    let mut main_col = column![].spacing(10);
    if let Some(banner) = offline_banner(state) {
        main_col = main_col.push(banner);
    }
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
