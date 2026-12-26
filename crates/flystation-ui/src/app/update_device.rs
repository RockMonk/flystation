use super::*;

pub(crate) fn update_device(state: &mut FlyStation, msg: DeviceMessage) -> Task<Message> {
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
        DeviceMessage::RefreshSleep => {
            state.sleep_minutes = None;
            state.sleep_error = None;
            sleep_task(state, true, true)
        }
        DeviceMessage::SetSleepMinutes(minutes) => {
            if !device::SLEEP_OPTIONS
                .iter()
                .any(|(value, _)| *value == minutes)
            {
                push_toast(state, format!("недопустимый таймер сна: {minutes} мин"));
                return Task::none();
            }
            if state.device_busy {
                return Task::none();
            }
            state.device_busy = true;
            Task::perform(
                state.backend.set_sleep_timeout(minutes),
                Message::SleepWriteDone,
            )
        }
        DeviceMessage::ColorChanged(s) => {
            // HEX and the R/G/B channels stay in sync: a valid HEX updates the channels.
            // An invalid HEX is shown as an error rather than silently keeping
            // the old color (audit stage 4).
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
            // An invalid HEX in the field must not silently write the old color.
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
            // UI scale 0..100 → device loop_time (minimum = the former 50).
            // V2 (Vader 4 Pro): loop_time = 100 - speed round-trips this scale.
            // V1 (Vader 2/2 Pro): the daemon remaps the composite speed onto a
            // slower period range (28..5, owner feedback 2026-12-21).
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
