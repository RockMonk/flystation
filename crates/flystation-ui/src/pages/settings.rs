//! Страница «Настройки» (этап 6.6): настройки приложения FlyStation
//! и блок диагностики. Настройки хранятся в
//! ~/.config/flystation/ui-settings.toml; чтение/запись файла делает
//! app.rs внутри Task, страница — только view и сообщения.

use crate::theme;
use iced::widget::{button, checkbox, column, container, text};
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
}

pub fn view<'a>(
    settings: &'a AppSettings,
    diagnostics: String,
    log_tail: Option<&'a str>,
    log_error: Option<&'a str>,
) -> Element<'a, SettingsMessage> {
    let mut log_block: Vec<Element<'a, SettingsMessage>> = Vec::new();
    log_block.push(
        button("Обновить лог")
            .on_press(SettingsMessage::RefreshLog)
            .into(),
    );
    match log_tail {
        Some(log) => log_block.push(text(log.to_string()).into()),
        None => {
            if let Some(e) = log_error {
                log_block.push(text(format!("лог недоступен: {e}")).into());
            } else {
                log_block.push(text("лог загружается…").into());
            }
        }
    }
    column![
        container(
            column![
                text("Приложение").size(15),
                checkbox("Тёмная тема", settings.dark_theme)
                    .on_toggle(SettingsMessage::DarkTheme),
                checkbox("Живой монитор (опрос состояния ~30 Гц)", settings.live_monitor)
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
        container(
            column![text("Диагностика").size(15), text(diagnostics).size(13)]
                .spacing(8),
        )
        .style(theme::card_style)
        .padding(16)
        .width(Length::Fill),
        container(
            column![text("Лог демона").size(15)]
                .spacing(8)
                .push(iced::widget::column(log_block).spacing(8))
                .push(
                    text("Подробные логи: journalctl --user -u flystationd. При проблемах с устройством проверьте раздел «Устройство» и CLI flystation-cli device-config show.")
                        .size(12)
                        .style(theme::muted_style),
                ),
        )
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
