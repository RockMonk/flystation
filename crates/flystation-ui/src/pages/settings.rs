//! "Settings" page (stage 6.6): FlyStation application settings
//! and a diagnostics block. Settings are stored in
//! config_dir/flystation/ui-settings.toml (~/.config on Linux, %APPDATA% on
//! Windows — alongside profiles; audit 2026-12-18 P3-9, with a one-time read
//! fallback from the old home/.config location); file reading/writing is done
//! by app.rs inside a Task, the page is only view and messages.

use crate::i18n::Lang;
use crate::theme;
use iced::widget::{button, checkbox, column, container, pick_list, row, text};
use iced::{Element, Length};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppSettings {
    /// Dark interface theme (false means light).
    pub dark_theme: bool,
    /// Live monitor: poll LiveState at 10 Hz on "Overview", "Layout"
    /// and "Sticks and triggers".
    pub live_monitor: bool,
    /// Shell language (RU/EN, instant, no restart).
    pub lang: Lang,
    /// Reduce motion: disables non-essential animations.
    pub reduce_motion: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            dark_theme: true,
            live_monitor: true,
            lang: Lang::Ru,
            reduce_motion: false,
        }
    }
}

impl AppSettings {
    /// Simple TOML-like `key = value` format, no external
    /// dependencies: the parser is line-based, unknown keys are ignored.
    pub fn to_toml(&self) -> String {
        format!(
            "dark_theme = {}\nlive_monitor = {}\nlanguage = {}\nreduce_motion = {}\n",
            self.dark_theme,
            self.live_monitor,
            self.lang.as_str(),
            self.reduce_motion
        )
    }

    pub fn from_toml(s: &str) -> Self {
        let mut out = Self::default();
        for line in s.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim();
            match key.trim() {
                "dark_theme" => out.dark_theme = value == "true",
                "live_monitor" => out.live_monitor = value == "true",
                "reduce_motion" => out.reduce_motion = value == "true",
                "language" => out.lang = Lang::from_str(value),
                _ => {}
            }
        }
        out
    }
}

#[derive(Debug, Clone)]
pub enum SettingsMessage {
    DarkTheme(bool),
    LiveMonitor(bool),
    Language(Lang),
    ReduceMotion(bool),
    /// Select the host polling rate (0 means auto).
    PollingRate(u16),
    Save,
    RefreshLog,
    ToggleLog,
    InstallService,
    RemoveService,
    StartService,
    StopService,
}

/// Polling rate for the settings card: the rate measured by the daemon,
/// the configured target and the rates available on the device.
pub struct PollingView {
    pub kind_label: String,
    pub measured_hz: u64,
    pub current_hz: u16,
    pub rates: Vec<u16>,
    pub mutable: bool,
}

/// Service state for the management card.
pub struct ServiceView {
    pub installed: bool,
    pub running: bool,
    pub busy: bool,
}

pub fn view<'a>(
    settings: &'a AppSettings,
    diagnostics: String,
    service: &ServiceView,
    polling: &PollingView,
    log_open: bool,
    log_tail: Option<&'a str>,
    log_error: Option<&'a str>,
) -> Element<'a, SettingsMessage> {
    // Service card: install/remove the unit and start/stop it. On non-Linux
    // there is no systemd unit: only daemon start/stop (graceful Shutdown
    // over IPC, audit 2026-12-18, P2-7); autostart is the installer's job.
    let linux_service = cfg!(target_os = "linux");
    let mut install_btn = button(
        text(if service.installed {
            "Удалить сервис"
        } else {
            "Установить сервис"
        })
        .size(13),
    )
    .style(if service.installed {
        theme::danger_style_button
    } else {
        theme::secondary_style
    })
    .padding([5, 12]);
    let mut run_btn = button(
        text(match (service.running, linux_service) {
            (true, true) => "Остановить сервис",
            (false, true) => "Запустить сервис",
            (true, false) => "Остановить демон",
            (false, false) => "Запустить демон",
        })
        .size(13),
    )
    .style(if service.running {
        theme::danger_style_button
    } else {
        theme::primary_style
    })
    .padding([5, 12]);
    if !service.busy {
        install_btn = install_btn.on_press(if service.installed {
            SettingsMessage::RemoveService
        } else {
            SettingsMessage::InstallService
        });
        run_btn = run_btn.on_press(if service.running {
            SettingsMessage::StopService
        } else {
            SettingsMessage::StartService
        });
    }
    let buttons = if linux_service {
        row![install_btn, run_btn].spacing(8).wrap()
    } else {
        row![run_btn].spacing(8).wrap()
    };
    let mut service_col = column![
        text(if linux_service {
            "Сервис"
        } else {
            "Демон"
        })
        .size(15),
        buttons,
    ]
    .spacing(8);
    if service.busy {
        service_col = service_col.push(
            text("выполняется операция…")
                .size(12)
                .style(theme::muted_style),
        );
    }
    service_col = service_col.push(
        text(if linux_service {
            "Установка добавляет сервис в автозапуск при входе в систему \
             (systemd user unit) и сразу запускает его; удаление останавливает \
             сервис и убирает из автозапуска."
        } else {
            "Остановка — graceful shutdown по IPC: сессия завершается, \
             видимость HidHide восстанавливается, виртуальные пады убираются. \
             Автозапуск при входе в систему задаёт инсталлятор."
        })
        .size(12)
        .style(theme::muted_style),
    );

    // The log is collapsed by default: "Open log" expands the text,
    // a "Refresh" button appears next to it; "Close log" collapses it back.
    let mut log_buttons = row![button(
        text(if log_open {
            "Закрыть лог"
        } else {
            "Открыть лог"
        })
        .size(13)
    )
    .style(theme::secondary_style)
    .padding([5, 12])
    .on_press(SettingsMessage::ToggleLog)]
    .spacing(8);
    if log_open {
        log_buttons = log_buttons.push(
            button(text("Обновить").size(13))
                .style(theme::secondary_style)
                .padding([5, 12])
                .on_press(SettingsMessage::RefreshLog),
        );
    }
    let mut log_col = column![text("Лог сервиса").size(15), log_buttons].spacing(8);
    if log_open {
        match log_tail {
            Some(log) => log_col = log_col.push(text(log.to_string()).size(11)),
            None => {
                if let Some(e) = log_error {
                    log_col = log_col.push(text(format!("лог недоступен: {e}")).size(12));
                } else {
                    log_col = log_col.push(text("лог загружается…").size(12));
                }
            }
        }
    }
    log_col = log_col.push(
        text("Подробные логи: journalctl --user -u flystationd. При проблемах с устройством проверьте раздел «Подсветка» и CLI flystation-cli device-config show.")
            .size(12)
            .style(theme::muted_style),
    );

    // Polling rate: the segment is available only if the device
    // supports changing it (a backend capability); otherwise show the measured
    // value and a note that the rate is set by the connection.
    let mut rates_row = row![].spacing(6).align_y(iced::Alignment::Center);
    let rate_btn = |hz: u16, label: String| {
        let mut b = button(text(label).size(12).font(theme::MONO))
            .style(theme::chip_style(polling.current_hz == hz))
            .padding([5, 12]);
        if polling.mutable {
            b = b.on_press(SettingsMessage::PollingRate(hz));
        }
        b
    };
    rates_row = rates_row.push(rate_btn(0, "Авто".to_string()));
    for hz in &polling.rates {
        rates_row = rates_row.push(rate_btn(*hz, format!("{hz} Гц")));
    }
    let polling_col = column![
        text("Частота опроса геймпада").size(15),
        text(format!(
            "{}: измерено демоном {} Гц{}",
            polling.kind_label,
            polling.measured_hz,
            if polling.current_hz > 0 {
                format!(" · цель {} Гц", polling.current_hz)
            } else {
                String::new()
            }
        ))
        .size(12)
        .font(theme::MONO)
        .style(theme::muted_style),
        rates_row.wrap(),
        text(if polling.mutable {
            "Демон будет опрашивать устройство с выбранной частотой и обрабатывать последний репорт периода. Выше нативной частоты потока (донгл ~1000 Гц, провод ~500 Гц) эффект ограничен потоком устройства."
        } else {
            "Программной смены частоты у этого подключения нет: поток задаёт сам геймпад/драйвер (Switch Pro — HID-стрим с фиксированной частотой)."
        })
        .size(12)
        .style(theme::muted_style),
    ]
    .spacing(8);

    column![
        container(
            column![
                text("Приложение").size(15),
                checkbox("Тёмная тема", settings.dark_theme).on_toggle(SettingsMessage::DarkTheme),
                checkbox(
                    "Живой монитор (опрос состояния ~30 Гц)",
                    settings.live_monitor
                )
                .on_toggle(SettingsMessage::LiveMonitor),
                row![
                    text("Язык интерфейса").size(13),
                    pick_list(
                        [Lang::Ru, Lang::En],
                        Some(settings.lang),
                        SettingsMessage::Language
                    )
                    .padding([4, 10]),
                ]
                .spacing(10)
                .align_y(iced::Alignment::Center),
                checkbox(
                    "Уменьшить движение (отключить анимации)",
                    settings.reduce_motion
                )
                .on_toggle(SettingsMessage::ReduceMotion),
                button(text("Сохранить настройки").size(13))
                    .style(theme::primary_style)
                    .padding([5, 12])
                    .on_press(SettingsMessage::Save),
            ]
            .spacing(8),
        )
        .style(theme::card_style)
        .padding(16)
        .width(Length::Fill),
        container(polling_col)
            .style(theme::card_style)
            .padding(16)
            .width(Length::Fill),
        container(service_col)
            .style(theme::card_style)
            .padding(16)
            .width(Length::Fill),
        container(column![text("Диагностика").size(15), text(diagnostics).size(13)].spacing(8),)
            .style(theme::card_style)
            .padding(16)
            .width(Length::Fill),
        container(log_col)
            .style(theme::card_style)
            .padding(16)
            .width(Length::Fill),
    ]
    .spacing(12)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_roundtrip() {
        let s = AppSettings {
            dark_theme: false,
            live_monitor: true,
            lang: Lang::En,
            reduce_motion: true,
        };
        assert_eq!(AppSettings::from_toml(&s.to_toml()), s);
    }

    #[test]
    fn settings_unknown_keys_ignored_and_defaults_kept() {
        let s = AppSettings::from_toml("unknown = true\ndark_theme = false\n");
        assert!(!s.dark_theme);
        assert!(s.live_monitor);
    }
}
