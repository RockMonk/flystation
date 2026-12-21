use super::*;

pub(crate) fn update_motion(state: &mut FlyStation, msg: MotionMessage) -> Task<Message> {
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
            // Sliders and text fields come in series: transient, committed
            // on slider release or the next discrete edit.
            let transient = matches!(
                msg_for_draft,
                MotionMessage::GyroSensitivityX(_)
                    | MotionMessage::GyroSensitivityY(_)
                    | MotionMessage::GyroDeadzone(_)
                    | MotionMessage::GyroSmoothing(_)
                    | MotionMessage::GyroStickFilter(_)
                    | MotionMessage::GyroStickDeadzone(_)
                    | MotionMessage::GyroStickCurve(_)
                    | MotionMessage::GyroStickPrecision(_)
                    | MotionMessage::GyroGameDeadzone(_)
                    | MotionMessage::GyroGameCurve(_)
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

/// Apply a motion page message to MotionSettings without
/// text input fields (for the profile draft).
pub(crate) fn apply_motion_to_settings(m: &mut MotionSettings, msg: MotionMessage) {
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
        MotionMessage::GyroStickSide(v) => m.gyro.stick_side = v,
        MotionMessage::GyroStickMerge(v) => m.gyro.stick_merge = v,
        MotionMessage::GyroStickFilter(v) => m.gyro.stick_filter = v.clamp(-1.0, 1.0),
        MotionMessage::GyroStickDeadzone(v) => m.gyro.stick_deadzone = v.clamp(0.0, 0.3),
        MotionMessage::GyroStickCurve(v) => m.gyro.stick_curve = v.clamp(0.3, 3.0),
        MotionMessage::GyroStickPrecision(v) => m.gyro.stick_precision = v.clamp(0.0, 1.0),
        MotionMessage::GyroGameDeadzone(v) => m.gyro.game_deadzone = v.clamp(0.0, 0.5),
        MotionMessage::GyroGameCurve(v) => m.gyro.game_curve = v.clamp(1.0, 3.0),
        MotionMessage::GyroGamePreset(dz, p) => {
            m.gyro.game_deadzone = dz.clamp(0.0, 0.5);
            m.gyro.game_curve = p.clamp(1.0, 3.0);
        }
        MotionMessage::MouseStickEnabled(v) => m.mouse_to_stick.enabled = v,
        MotionMessage::MouseStickInvertX(v) => m.mouse_to_stick.invert_x = v,
        MotionMessage::MouseStickInvertY(v) => m.mouse_to_stick.invert_y = v,
        MotionMessage::MouseStickSensitivity(s) => {
            // Numeric field: finite only, clamped to the engine's limits
            // (mouse_to_stick::is_valid), nan/inf/-5 do not pass.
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
        // Manual number entry is handled in update_motion before these
        // helpers; it never reaches here.
        MotionMessage::NumberEditStarted(_)
        | MotionMessage::NumberTextChanged(_)
        | MotionMessage::NumberSubmitted => {}
    }
}

pub(crate) fn apply_motion_message(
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
        MotionMessage::GyroStickSide(v) => m.gyro.stick_side = v,
        MotionMessage::GyroStickMerge(v) => m.gyro.stick_merge = v,
        MotionMessage::GyroStickFilter(v) => m.gyro.stick_filter = v.clamp(-1.0, 1.0),
        MotionMessage::GyroStickDeadzone(v) => m.gyro.stick_deadzone = v.clamp(0.0, 0.3),
        MotionMessage::GyroStickCurve(v) => m.gyro.stick_curve = v.clamp(0.3, 3.0),
        MotionMessage::GyroStickPrecision(v) => m.gyro.stick_precision = v.clamp(0.0, 1.0),
        MotionMessage::GyroGameDeadzone(v) => m.gyro.game_deadzone = v.clamp(0.0, 0.5),
        MotionMessage::GyroGameCurve(v) => m.gyro.game_curve = v.clamp(1.0, 3.0),
        MotionMessage::GyroGamePreset(dz, p) => {
            m.gyro.game_deadzone = dz.clamp(0.0, 0.5);
            m.gyro.game_curve = p.clamp(1.0, 3.0);
        }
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
        // Manual number entry is handled in update_motion before these
        // helpers; it never reaches here.
        MotionMessage::NumberEditStarted(_)
        | MotionMessage::NumberTextChanged(_)
        | MotionMessage::NumberSubmitted => {}
    }
}
