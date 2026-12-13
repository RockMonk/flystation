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
