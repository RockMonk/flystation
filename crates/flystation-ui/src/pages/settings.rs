//! Страница «Настройки» (этап 6.6): настройки приложения FlyStation
//! и блок диагностики. Настройки хранятся в
//! ~/.config/flystation/ui-settings.toml; чтение/запись файла делает
//! app.rs внутри Task, страница — только view и сообщения.

use crate::theme;
use iced::widget::{button, checkbox, column, container, row, text};
use iced::{Element, Length};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppSettings {
    /// Тёмная тема интерфейса (false — светлая).
    pub dark_theme: bool,
    /// Живой монитор: опрос LiveState 10 Гц на «Обзоре», «Раскладке»
    /// и «Стиках и триггерах».
    pub live_monitor: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            dark_theme: true,
            live_monitor: true,
        }
    }
}

impl AppSettings {
    /// Простой TOML-подобный формат `ключ = значение`, без внешних
    /// зависимостей: настроек две, парсер — построчный.
    pub fn to_toml(&self) -> String {
        format!(
            "dark_theme = {}\nlive_monitor = {}\n",
            self.dark_theme, self.live_monitor
        )
    }

    pub fn from_toml(s: &str) -> Self {
        let mut out = Self::default();
        for line in s.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim() == "true";
            match key.trim() {
                "dark_theme" => out.dark_theme = value,
                "live_monitor" => out.live_monitor = value,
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
    Save,
    RefreshLog,
    ToggleLog,
    InstallService,
    RemoveService,
    StartService,
    StopService,
}

/// Состояние сервиса для карточки управления.
pub struct ServiceView {
    pub installed: bool,
    pub running: bool,
    pub busy: bool,
}

pub fn view<'a>(
    settings: &'a AppSettings,
    diagnostics: String,
    service: &ServiceView,
    log_open: bool,
    log_tail: Option<&'a str>,
    log_error: Option<&'a str>,
) -> Element<'a, SettingsMessage> {
    // Карточка сервиса: установка/удаление unit и запуск/остановка.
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
        text(if service.running {
            "Остановить сервис"
        } else {
            "Запустить сервис"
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
    let mut service_col = column![
        text("Сервис").size(15),
        row![install_btn, run_btn].spacing(8).wrap(),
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
        text(
            "Установка добавляет сервис в автозапуск при входе в систему \
             (systemd user unit) и сразу запускает его; удаление останавливает \
             сервис и убирает из автозапуска.",
        )
        .size(12)
        .style(theme::muted_style),
    );

    // Лог свёрнут по умолчанию: «Открыть лог» разворачивает текст,
    // рядом появляется «Обновить»; «Закрыть лог» сворачивает обратно.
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
