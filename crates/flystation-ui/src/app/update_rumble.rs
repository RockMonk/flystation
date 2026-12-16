use super::*;

pub(crate) fn update_rumble(state: &mut FlyStation, msg: RumbleMessage) -> Task<Message> {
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
            // The test immediately accounts for the draft level so the slider
            // is audible before "Apply"; in-game FF is scaled
            // by the daemon's mixer according to the applied profile's level.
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
