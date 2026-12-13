use super::*;

pub(crate) fn update_settings(state: &mut FlyStation, msg: SettingsMessage) -> Task<Message> {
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
