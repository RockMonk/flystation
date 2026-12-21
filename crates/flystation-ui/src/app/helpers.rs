use super::*;

pub(crate) fn apply_motion(state: &mut FlyStation, settings: MotionSettings) {
    state.mouse_sensitivity_text = format!("{}", settings.mouse_to_stick.sensitivity);
    state.decay_text = format!("{}", settings.mouse_to_stick.decay_ms);
    state.motion = Some(settings);
    state.motion_error = None;
}

/// Synchronize the displayed motion settings with the draft.
pub(crate) fn sync_motion_from_draft(state: &mut FlyStation) {
    if let Some(draft) = &state.draft {
        let settings = MotionSettings::from(draft.current());
        apply_motion(state, settings);
    }
}

pub(crate) fn push_toast(state: &mut FlyStation, toast: String) {
    push_toast_kind(state, ToastKind::Info, toast, TOAST_TTL_DEFAULT_MS, None);
}

pub(crate) fn push_toast_kind(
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
        NavSection::RumblePatterns,
        NavSection::Light,
        NavSection::Profiles,
        NavSection::Tester,
        NavSection::Settings,
    ]);
    v
}

/// Whether the section is currently active (sidebar highlighting).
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
        NavSection::RumblePatterns => {
            state.page == Page::Mapping && state.mapping_panel == MappingPanel::RumblePatterns
        }
        NavSection::Tester => {
            state.page == Page::Mapping && state.mapping_panel == MappingPanel::Tester
        }
        NavSection::Light => state.page == Page::Device,
        NavSection::Settings => state.page == Page::Settings,
    }
}

/// Navigate to a section: page + mapping panel in one batch of tasks.
pub fn activate_nav_section(state: &mut FlyStation, section: NavSection) -> Task<Message> {
    // The focus ring follows the selected section on mouse click too:
    // otherwise the highlighted tab lags behind the actual page.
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
        NavSection::RumblePatterns => go_panel(state, MappingPanel::RumblePatterns),
        NavSection::Light => update(state, Message::Navigate(Page::Device)),
        NavSection::Tester => go_panel(state, MappingPanel::Tester),
        NavSection::Settings => update(state, Message::Navigate(Page::Settings)),
    }
}

/// Command palette action → existing update messages.
pub(crate) fn run_palette_action(state: &mut FlyStation, action: PaletteAction) -> Task<Message> {
    match action {
        PaletteAction::GoDevice => activate_nav_section(state, NavSection::Device),
        PaletteAction::GoButtons => activate_nav_section(state, NavSection::Buttons),
        PaletteAction::GoSticks => activate_nav_section(state, NavSection::Sticks),
        PaletteAction::GoTriggers => activate_nav_section(state, NavSection::Triggers),
        PaletteAction::GoGyro => activate_nav_section(state, NavSection::Gyro),
        PaletteAction::GoMacros => activate_nav_section(state, NavSection::Macros),
        PaletteAction::GoRumble => activate_nav_section(state, NavSection::Rumble),
        PaletteAction::GoRumblePatterns => activate_nav_section(state, NavSection::RumblePatterns),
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

/// Gamepad navigation of the UI (redesign): DPAD_UP/DOWN edges move
/// the focus ring across sections, A — select, B — back (to "Buttons").
/// Disabled during macro/tester recording/capture and while a
/// radial menu is open: there the buttons belong to user input.
pub(crate) fn gamepad_nav_edges(state: &mut FlyStation, live: &LiveState) -> Task<Message> {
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

/// Tester CSV row from a LiveState frame (buttons joined with ";").
pub(crate) fn tester_sample_row(live: &LiveState) -> String {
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

/// Open manual number entry and focus the field.
pub(crate) fn start_number_edit(state: &mut FlyStation, target: NumberTarget) -> Task<Message> {
    state.number_edit = Some(NumberEdit {
        target: target.clone(),
        text: String::new(),
    });
    iced::widget::text_input::focus(number_edit::input_id(&target))
}

pub(crate) fn change_number_text(state: &mut FlyStation, text: String) {
    if let Some(edit) = &mut state.number_edit {
        edit.text = text;
    }
}

/// Edit a stick coordinate in a macro step (x or y).
pub(crate) fn edit_combo_stick(state: &mut FlyStation, idx: usize, j: usize, val: i16, is_x: bool) {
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

/// Enter in a number field: parsing (comma is also accepted), clamping to
/// the engine's limits and routing to the owning page's handler.
pub(crate) fn submit_number_edit(state: &mut FlyStation) -> Task<Message> {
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
        NumberTarget::OuterDeadzone(c) => {
            state.analog_control = c;
            return update_analog(
                state,
                AnalogMessage::OuterDeadzoneChanged(value.clamp(0.0, 1.0) as f32),
            );
        }
        NumberTarget::StickFiltering(c) => {
            state.analog_control = c;
            return update_analog(
                state,
                AnalogMessage::StickFilteringChanged(value.clamp(-1.0, 1.0) as f32),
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
        NumberTarget::GyroStickFilter => {
            return update_motion(
                state,
                MotionMessage::GyroStickFilter(value.clamp(-1.0, 1.0) as f32),
            );
        }
        NumberTarget::GyroStickDeadzone => {
            return update_motion(
                state,
                MotionMessage::GyroStickDeadzone(value.clamp(0.0, 0.3) as f32),
            );
        }
        NumberTarget::GyroStickCurve => {
            return update_motion(
                state,
                MotionMessage::GyroStickCurve(value.clamp(0.3, 3.0) as f32),
            );
        }
        NumberTarget::GyroStickPrecision => {
            return update_motion(
                state,
                MotionMessage::GyroStickPrecision(value.clamp(0.0, 1.0) as f32),
            );
        }
        NumberTarget::GyroGameDeadzone => {
            return update_motion(
                state,
                MotionMessage::GyroGameDeadzone(value.clamp(0.0, 0.5) as f32),
            );
        }
        NumberTarget::GyroGameCurve => {
            return update_motion(
                state,
                MotionMessage::GyroGameCurve(value.clamp(1.0, 3.0) as f32),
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
        NumberTarget::RumblePatternStrength(j) => {
            if let Some(p) = &mut state.rumble_edit {
                if let Some(input_engine::rumble::RumbleStep::Rumble { left, right, .. }) =
                    p.steps.get_mut(j)
                {
                    let v = value.clamp(0.0, 255.0) as u8;
                    *left = v;
                    *right = v;
                }
            }
        }
        NumberTarget::RumblePatternDuration(j) => {
            if let Some(p) = &mut state.rumble_edit {
                if let Some(input_engine::rumble::RumbleStep::Rumble { duration_ms, .. }) =
                    p.steps.get_mut(j)
                {
                    *duration_ms = value.clamp(1.0, 10_000.0) as u64;
                }
            }
        }
        NumberTarget::RumblePatternPause(j) => {
            if let Some(p) = &mut state.rumble_edit {
                if let Some(input_engine::rumble::RumbleStep::Pause { ms }) = p.steps.get_mut(j) {
                    *ms = value.clamp(0.0, 60_000.0) as u64;
                }
            }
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

pub(crate) fn is_xinput(state: &FlyStation) -> bool {
    state
        .status
        .as_ref()
        .is_some_and(|s| s.device_kind == "xinput")
}

pub(crate) fn is_switch_pro(state: &FlyStation) -> bool {
    state
        .status
        .as_ref()
        .is_some_and(|s| s.device_kind == "switch-pro")
}

/// Whether a Sony controller is connected (DS4/DualSense/DualSense Edge).
pub(crate) fn is_sony(state: &FlyStation) -> bool {
    matches!(
        connected_kind(state),
        "dualshock4" | "dualsense" | "dualsense-edge"
    )
}

/// Whether specifically a DualSense Edge is connected (paddles M1–M4).
pub(crate) fn is_sony_edge(state: &FlyStation) -> bool {
    connected_kind(state) == "dualsense-edge"
}

/// Connected gamepad kind from the service status ("" — no device).
pub(crate) fn connected_kind(state: &FlyStation) -> &str {
    state
        .status
        .as_ref()
        .map(|s| s.device_kind.as_str())
        .unwrap_or("")
}

/// DeviceType from the 0xEC response (None — no response yet/not V1).
pub(crate) fn connected_device_type(state: &FlyStation) -> Option<u16> {
    state.device_info.as_ref().map(|i| i.device_type)
}

/// Capabilities of the connected device accounting for the V1 model.
pub(crate) fn capabilities(state: &FlyStation) -> adapter::Capabilities {
    state
        .backend
        .capabilities(connected_kind(state), connected_device_type(state))
}

/// V1 model from device info. None — this is not flydigi-v1 or there is no response yet.
pub(crate) fn connected_v1_model(state: &FlyStation) -> Option<input_engine::V1Model> {
    if connected_kind(state) != "flydigi-v1" {
        return None;
    }
    connected_device_type(state).map(|t| input_engine::V1Model::from_device_type(t as u8))
}

/// The `device` value a profile should carry for the currently connected
/// gamepad: the exact V1 model when known (Vader 2 vs Vader 4 Pro differ
/// in buttons), otherwise the transport kind's default. Shared by profile
/// creation and retargeting (user request 2026-12-20: a profile created
/// in XInput mode must be re-bindable after switching the pad to DInput).
pub(crate) fn device_for_connected(state: &FlyStation) -> String {
    match connected_v1_model(state) {
        Some(model) => input_engine::profile::device_for_v1_model(model).to_string(),
        None => input_engine::profile::default_device_for_connected_kind(connected_kind(state))
            .to_string(),
    }
}

/// How many of the profile's source-button mappings target buttons the
/// connected device does not have (capabilities.hidden_buttons): after a
/// retarget they stay in the profile but never fire. Pure — testable.
pub(crate) fn inactive_mapping_count(
    profile: &input_engine::profile::Profile,
    hidden_buttons: &[&str],
) -> usize {
    profile
        .layers
        .iter()
        .flat_map(|l| l.map.keys())
        .filter(|name| hidden_buttons.contains(&name.as_str()))
        .count()
}

/// Human-readable model of the connected gamepad for captions.
pub(crate) fn connected_model_label(state: &FlyStation) -> &'static str {
    match connected_v1_model(state) {
        Some(model) => model.name(),
        None => input_engine::profile::device_label(connected_kind(state)),
    }
}

/// A copy of the profile with `Layer.rumble` references resolved against the global
/// pattern library (`state.rumble_lib`). The draft stores references by
/// name; before validation and serialization (apply/save/create)
/// we inject missing definitions from the library so a reference is not
/// considered "pattern not found". Definitions embedded in the profile override the library.
pub(crate) fn resolved_profile(
    state: &FlyStation,
    profile: &input_engine::profile::Profile,
) -> input_engine::profile::Profile {
    let mut p = profile.clone();
    p.resolve_rumble_library(&state.rumble_lib);
    p
}

pub(crate) fn diagnostics_text(state: &FlyStation) -> String {
    let daemon = match &state.status {
        Some(s) => format!("сервис: pid {}, версия {}, протокол {}, uptime {} мс\nустройство: {}\nтип: {}\nпуть: {}\nкадры: {} Гц, p50/p95/max: {}/{}/{} мкс", s.pid, s.daemon_version, s.protocol_version, s.uptime_ms, if s.device_connected { "подключено" } else { "нет" }, if s.device_kind.is_empty() { "-" } else if s.device_connected { connected_model_label(state) } else { s.device_kind.as_str() }, s.device_path.as_deref().unwrap_or("-"), s.frames_hz, s.latency_p50_us, s.latency_p95_us, s.latency_max_us),
        None => format!("сервис недоступен: {}", state.error.as_deref().unwrap_or("нет ответа")),
    };
    let draft_info = match &state.draft {
        Some(d) => {
            let p = d.current();
            let resolved = resolved_profile(state, p);
            let validation = match resolved.validate() {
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
