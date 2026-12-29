//! "Settings" page (stage 6.6): FlyStation application settings
//! and a diagnostics block. Settings are stored in
//! config_dir/flystation/ui-settings.toml (~/.config on Linux, %APPDATA% on
//! Windows — alongside profiles; audit 2026-12-18 P3-9, with a one-time read
//! fallback from the old home/.config location); file reading/writing is done
//! by app.rs inside a Task, the page is only view and messages.

use crate::i18n::Lang;
use crate::theme;
use crate::widgets::help_tip::help_tip;
use iced::widget::{button, checkbox, column, container, pick_list, row, slider, text};
use iced::{Element, Length};

/// Maximum of the Vader 4 Pro auto-sleep timer slider (minutes; 0 = never).
/// Every integer in 0..=30 was confirmed by write + read-back on the pad.
pub const SLEEP_SLIDER_MAX: u8 = 30;

fn minutes_word(n: u8) -> &'static str {
    if crate::i18n::current() == Lang::En {
        return if n == 1 { "minute" } else { "minutes" };
    }
    if (11..=14).contains(&(n % 100)) {
        "минут"
    } else {
        match n % 10 {
            1 => "минута",
            2..=4 => "минуты",
            _ => "минут",
        }
    }
}

/// Human-readable auto-sleep timeout label (minutes; 0 = never).
pub fn sleep_label(minutes: u8) -> String {
    match minutes {
        0 => crate::i18n::tr("никогда", "never").to_string(),
        60 => crate::i18n::tr("1 час", "1 hour").to_string(),
        180 => crate::i18n::tr("3 часа", "3 hours").to_string(),
        n => format!("{n} {}", minutes_word(n)),
    }
}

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
    /// Left navigation panel width in px (76..=232, user-resizable).
    pub sidebar_width_px: u16,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            dark_theme: true,
            live_monitor: true,
            lang: Lang::Ru,
            reduce_motion: false,
            sidebar_width_px: 232,
        }
    }
}

impl AppSettings {
    /// Simple TOML-like `key = value` format, no external
    /// dependencies: the parser is line-based, unknown keys are ignored.
    pub fn to_toml(&self) -> String {
        format!(
            "dark_theme = {}\nlive_monitor = {}\nlanguage = {}\nreduce_motion = {}\nsidebar_width_px = {}\n",
            self.dark_theme,
            self.live_monitor,
            self.lang.as_str(),
            self.reduce_motion,
            self.sidebar_width_px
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
                "sidebar_width_px" => {
                    if let Ok(v) = value.parse::<u16>() {
                        out.sidebar_width_px = v.clamp(76, 232);
                    }
                }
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
    /// Re-read the Vader 4 Pro idle-sleep timer from the device.
    RefreshSleep,
    /// Slider dragged (draft only, no device write yet).
    SleepDraftChanged(u8),
    /// Slider released: write the draft to the device via the safety model.
    SleepCommit,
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

/// Effectiveness hint for the host-polling card (user report 2026-12-19:
/// "changing the polling rate on Vader 2 does nothing"). The setting is
/// host-side decimation only — a target above the device's native stream
/// rate cannot speed anything up (Flydigi has no report-rate setter).
/// None when auto, when there is no measurement yet, when the target is
/// at/below the measured stream, or when the rate is not mutable.
pub fn polling_rate_hint(p: &PollingView) -> Option<String> {
    if !p.mutable || p.current_hz == 0 || p.measured_hz == 0 {
        return None;
    }
    if p.measured_hz >= u64::from(p.current_hz) {
        return None;
    }
    Some(crate::tr_format!(
        "Поток устройства ~{} Гц: цель {} Гц выше нативной частоты — демон \
         уже обрабатывает каждый репорт. Ускорить сам геймпад нельзя: у \
         Flydigi нет команды смены частоты репортов.", "Device stream ~{} Hz: the {} Hz target is above the native rate — the daemon already processes every report. The gamepad itself cannot be sped up: Flydigi has no command to change the report rate.",
        p.measured_hz, p.current_hz
    ))
}

/// Vader 4 Pro auto-sleep timer state for the settings card.
pub struct SleepView<'a> {
    pub supported: bool,
    /// Last value confirmed by the device (read or read-back).
    pub minutes: Option<u8>,
    /// Slider position (may differ from `minutes` while dragging).
    pub draft: Option<u8>,
    pub error: Option<&'a str>,
    /// A hardware read is in flight.
    pub loading: bool,
    /// A device write is in flight.
    pub busy: bool,
}

/// All data needed by the Settings page (keeps `view` under clippy's
/// argument limit as the page grows).
pub struct SettingsViewState<'a> {
    pub settings: &'a AppSettings,
    pub diagnostics: String,
    pub service: ServiceView,
    pub polling: PollingView,
    pub sleep: SleepView<'a>,
    pub log_open: bool,
    pub log_tail: Option<&'a str>,
    pub log_error: Option<&'a str>,
}

/// Service state for the management card.
pub struct ServiceView {
    pub installed: bool,
    pub running: bool,
    pub busy: bool,
}

pub fn view<'a>(state: SettingsViewState<'a>) -> Element<'a, SettingsMessage> {
    let SettingsViewState {
        settings,
        diagnostics,
        service,
        polling,
        sleep,
        log_open,
        log_tail,
        log_error,
    } = state;
    // Service card: install/remove the unit and start/stop it. On non-Linux
    // there is no systemd unit: only daemon start/stop (graceful Shutdown
    // over IPC, audit 2026-12-18, P2-7); autostart is the installer's job.
    let linux_service = cfg!(target_os = "linux");
    let mut install_btn = button(
        text(if service.installed {
            crate::i18n::tr("Удалить сервис", "Remove service")
        } else {
            crate::i18n::tr("Установить сервис", "Install service")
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
            (true, true) => crate::i18n::tr("Остановить сервис", "Stop service"),
            (false, true) => crate::i18n::tr("Запустить сервис", "Start service"),
            (true, false) => crate::i18n::tr("Остановить демон", "Stop daemon"),
            (false, false) => crate::i18n::tr("Запустить демон", "Start daemon"),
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
            crate::i18n::tr("Сервис", "Service")
        } else {
            crate::i18n::tr("Демон", "Daemon")
        })
        .size(15),
        row![
            buttons,
            help_tip(if linux_service {
                crate::i18n::tr("Установка добавляет сервис в автозапуск при входе в систему (systemd user unit) и сразу запускает его; удаление останавливает сервис и убирает из автозапуска.", "Installing adds the service to autostart at login (a systemd user unit) and starts it immediately; removing it stops the service and removes autostart.")
            } else {
                crate::i18n::tr("Остановка — graceful shutdown по IPC: сессия завершается, видимость HidHide восстанавливается, виртуальные пады убираются. Автозапуск при входе в систему задаёт инсталлятор.", "Stopping is a graceful shutdown over IPC: the session ends, HidHide visibility is restored, and virtual pads are removed. Autostart at login is set by the installer.")
            }),
        ]
        .spacing(6)
        .align_y(iced::Alignment::Center),
    ]
    .spacing(8);
    if service.busy {
        service_col = service_col.push(
            text(crate::i18n::tr(
                "выполняется операция…",
                "operation in progress…",
            ))
            .size(12)
            .style(theme::muted_style),
        );
    }
    // The log is collapsed by default: "Open log" expands the text,
    // a "Refresh" button appears next to it; "Close log" collapses it back.
    let mut log_buttons = row![button(
        text(if log_open {
            crate::i18n::tr("Закрыть лог", "Close log")
        } else {
            crate::i18n::tr("Открыть лог", "Open log")
        })
        .size(13)
    )
    .style(theme::secondary_style)
    .padding([5, 12])
    .on_press(SettingsMessage::ToggleLog)]
    .spacing(8);
    if log_open {
        log_buttons = log_buttons.push(
            button(text(crate::i18n::tr("Обновить", "Refresh")).size(13))
                .style(theme::secondary_style)
                .padding([5, 12])
                .on_press(SettingsMessage::RefreshLog),
        );
    }
    log_buttons = log_buttons.push(help_tip(crate::i18n::tr("Подробные логи: journalctl --user -u flystationd. При проблемах с устройством проверьте раздел «Подсветка» и CLI flystation-cli device-config show.", "Detailed logs: journalctl --user -u flystationd. If there are device problems, check the “Lighting” section and the flystation-cli device-config show command.")));
    let mut log_col = column![
        text(crate::i18n::tr("Лог сервиса", "Service log")).size(15),
        log_buttons
    ]
    .spacing(8);
    if log_open {
        match log_tail {
            Some(log) => log_col = log_col.push(text(log.to_string()).size(11)),
            None => {
                if let Some(e) = log_error {
                    log_col = log_col.push(
                        text(crate::tr_format!(
                            "лог недоступен: {e}",
                            "log unavailable: {e}"
                        ))
                        .size(12),
                    );
                } else {
                    log_col = log_col
                        .push(text(crate::i18n::tr("лог загружается…", "loading log…")).size(12));
                }
            }
        }
    }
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
    rates_row = rates_row.push(rate_btn(0, crate::i18n::tr("Авто", "Auto").to_string()));
    for hz in &polling.rates {
        rates_row = rates_row.push(rate_btn(*hz, crate::tr_format!("{hz} Гц", "{hz} Hz")));
    }
    rates_row = rates_row.push(help_tip(if polling.mutable {
        crate::i18n::tr("Это частота обработки демоном, а не настройка геймпада: демон читает поток устройства и обрабатывает последний репорт периода (децимация). Ниже нативной частоты поток прореживается (меньше нагрузка, больше задержка); выше — эффекта нет. Частоту репортов задаёт прошивка и подключение (Vader 2: DInput ~100 Гц, XInput ~200 Гц; Vader 4 Pro: донгл ~1000 Гц, провод ~500 Гц) — команды смены частоты у Flydigi нет.", "This is the daemon processing rate, not a gamepad setting: the daemon reads the device stream and processes the latest report in each period (decimation). Below the native rate, the stream is thinned out (lower load, higher latency); above it, there is no effect. The report rate is set by the firmware and connection (Vader 2: DInput ~100 Hz, XInput ~200 Hz; Vader 4 Pro: dongle ~1000 Hz, wired ~500 Hz) — Flydigi has no command to change the rate.")
    } else {
        crate::i18n::tr("Программной смены частоты у этого подключения нет: поток задаёт сам геймпад/драйвер (Switch Pro — HID-стрим с фиксированной частотой).", "This connection has no software rate change: the stream is set by the gamepad/driver itself (Switch Pro uses a fixed-rate HID stream).")
    }));
    let mut polling_col = column![
        text(crate::i18n::tr(
            "Частота обработки демоном (хост-опрос)",
            "Daemon processing rate (host polling)"
        ))
        .size(15),
        text(if polling.current_hz == 0 {
            crate::tr_format!(
                "{}: нативный поток ~{} Гц (измерено демоном)",
                "{}: native stream ~{} Hz (measured by the daemon)",
                polling.kind_label,
                polling.measured_hz
            )
        } else {
            crate::tr_format!(
                "{}: измерено {} Гц · цель {} Гц",
                "{}: measured {} Hz · target {} Hz",
                polling.kind_label,
                polling.measured_hz,
                polling.current_hz
            )
        })
        .size(12)
        .font(theme::MONO)
        .style(theme::muted_style),
        rates_row.wrap(),
    ]
    .spacing(8);
    if let Some(hint) = polling_rate_hint(&polling) {
        polling_col = polling_col.push(text(hint).size(12).style(theme::warning_style));
    }

    // Auto-sleep timer card (Vader 4 Pro DInput): slider 0..=30 minutes,
    // 0 means never. Dragging only updates the draft; releasing the slider
    // commits the value through the daemon's backup/journal/read-back model.
    let sleep_card: Option<Element<'a, SettingsMessage>> = if sleep.supported {
        let mut col = column![text(crate::i18n::tr(
            "Таймер сна геймпада",
            "Gamepad sleep timer"
        ))
        .size(15)]
        .spacing(8);
        let value = sleep.draft.or(sleep.minutes);
        match (value, sleep.error) {
            (Some(minutes), _) => {
                col = col.push(
                    text(crate::tr_format!(
                        "Отключение геймпада при бездействии: {}",
                        "Gamepad disconnect when idle: {}",
                        sleep_label(minutes)
                    ))
                    .size(13),
                );
            }
            (None, Some(e)) => {
                col = col.push(
                    text(crate::tr_format!("Таймер сна: {e}", "Sleep timer: {e}"))
                        .size(13)
                        .style(theme::muted_style),
                );
            }
            (None, None) => {
                col = col.push(
                    text(if sleep.loading {
                        crate::i18n::tr(
                            "Таймер сна читается с устройства…",
                            "Reading the sleep timer from the device…",
                        )
                    } else {
                        crate::i18n::tr(
                            "Таймер сна ещё не прочитан",
                            "Sleep timer has not been read yet",
                        )
                    })
                    .size(13)
                    .style(theme::muted_style),
                );
            }
        }
        let enabled = value.is_some() && !sleep.busy && !sleep.loading;
        let slider_value = value
            .filter(|m| *m <= SLEEP_SLIDER_MAX)
            .unwrap_or(SLEEP_SLIDER_MAX) as f32;
        let mut sl = slider(0.0..=SLEEP_SLIDER_MAX as f32, slider_value, |v| {
            SettingsMessage::SleepDraftChanged(v.round().clamp(0.0, SLEEP_SLIDER_MAX as f32) as u8)
        })
        .style(theme::slider_style)
        .step(1.0_f32);
        if enabled {
            sl = sl.on_release(SettingsMessage::SleepCommit);
        }
        col = col.push(
            row![
                text(crate::i18n::tr("0 — никогда", "0 — never"))
                    .size(12)
                    .style(theme::muted_style),
                sl,
                text(crate::tr_format!(
                    "{SLEEP_SLIDER_MAX} мин",
                    "{SLEEP_SLIDER_MAX} min"
                ))
                .size(12)
                .style(theme::muted_style),
            ]
            .spacing(10)
            .align_y(iced::Alignment::Center),
        );
        if let Some(v) = value.filter(|v| *v > SLEEP_SLIDER_MAX) {
            col = col.push(
                text(crate::tr_format!(
                    "Текущее значение {} выше шкалы 0–30 (задано официальным приложением); перемещение ползунка заменит его значением 0–30.", "Current value {} is above the 0–30 scale (set by the official app); moving the slider will replace it with a value from 0–30.",
                    sleep_label(v)
                ))
                .size(12)
                .style(theme::warning_style),
            );
        }
        let mut refresh = button(
            text(crate::i18n::tr(
                "Прочитать с устройства",
                "Read from device",
            ))
            .size(13),
        )
        .style(theme::secondary_style)
        .padding([5, 12]);
        if !sleep.busy && !sleep.loading {
            refresh = refresh.on_press(SettingsMessage::RefreshSleep);
        }
        col = col.push(
            row![
                refresh,
                help_tip(crate::i18n::tr("0 — никогда: геймпад не отключается при бездействии. Перетащите ползунок и отпустите, чтобы записать значение в геймпад. Запись безопасна: сервис сохраняет старое значение, проверяет read-back и откатывает при несовпадении. Доступно для Vader 4 Pro в DInput.", "0 — never: the gamepad does not disconnect when idle. Drag the slider and release it to write the value to the gamepad. The write is safe: the service saves the old value, verifies read-back, and rolls back on mismatch. Available for Vader 4 Pro in DInput.")),
            ]
            .spacing(6)
            .align_y(iced::Alignment::Center),
        );
        if sleep.busy {
            col = col.push(
                text(crate::i18n::tr(
                    "Запись на устройство: бэкап → запись → read-back… ввод не прерывается",
                    "Writing to the device: backup → write → read-back… input is not interrupted",
                ))
                .size(13)
                .style(theme::accent_style),
            );
        }
        Some(
            container(col)
                .style(theme::card_style)
                .padding(16)
                .width(Length::Fill)
                .into(),
        )
    } else {
        None
    };

    let mut cards = column![
        container(
            column![
                text(crate::i18n::tr("Приложение", "Application")).size(15),
                checkbox(
                    crate::i18n::tr("Тёмная тема", "Dark theme"),
                    settings.dark_theme
                )
                .on_toggle(SettingsMessage::DarkTheme),
                checkbox(
                    crate::i18n::tr(
                        "Живой монитор (опрос состояния ~30 Гц)",
                        "Live monitor (state polling ~30 Hz)"
                    ),
                    settings.live_monitor
                )
                .on_toggle(SettingsMessage::LiveMonitor),
                row![
                    text(crate::i18n::tr("Язык интерфейса", "Interface language")).size(13),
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
                    crate::i18n::tr(
                        "Уменьшить движение (отключить анимации)",
                        "Reduce motion (disable animations)"
                    ),
                    settings.reduce_motion
                )
                .on_toggle(SettingsMessage::ReduceMotion),
                button(text(crate::i18n::tr("Сохранить настройки", "Save settings")).size(13))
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
    ];
    if let Some(card) = sleep_card {
        cards = cards.push(card);
    }
    cards = cards.push(
        container(service_col)
            .style(theme::card_style)
            .padding(16)
            .width(Length::Fill),
    );
    cards = cards.push(
        container(
            column![
                text(crate::i18n::tr("Диагностика", "Diagnostics")).size(15),
                text(diagnostics).size(13)
            ]
            .spacing(8),
        )
        .style(theme::card_style)
        .padding(16)
        .width(Length::Fill),
    );
    cards = cards.push(
        container(log_col)
            .style(theme::card_style)
            .padding(16)
            .width(Length::Fill),
    );
    cards.spacing(12).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sleep_slider_covers_zero_to_thirty_and_labels_never() {
        assert_eq!(SLEEP_SLIDER_MAX, 30);
        assert_eq!(sleep_label(0), "никогда");
        assert_eq!(sleep_label(1), "1 минута");
        assert_eq!(sleep_label(2), "2 минуты");
        assert_eq!(sleep_label(5), "5 минут");
        assert_eq!(sleep_label(11), "11 минут");
        assert_eq!(sleep_label(21), "21 минута");
        assert_eq!(sleep_label(30), "30 минут");
        assert_eq!(sleep_label(60), "1 час");
        assert_eq!(sleep_label(180), "3 часа");
        crate::i18n::set_current(crate::i18n::Lang::En);
        assert_eq!(sleep_label(1), "1 minute");
        assert_eq!(sleep_label(21), "21 minutes");
        crate::i18n::set_current(crate::i18n::Lang::Ru);
    }

    #[test]
    fn settings_roundtrip() {
        let s = AppSettings {
            dark_theme: false,
            live_monitor: true,
            lang: Lang::En,
            reduce_motion: true,
            sidebar_width_px: 180,
        };
        assert_eq!(AppSettings::from_toml(&s.to_toml()), s);
    }

    #[test]
    fn settings_unknown_keys_ignored_and_defaults_kept() {
        let s = AppSettings::from_toml("unknown = true\ndark_theme = false\n");
        assert!(!s.dark_theme);
        assert!(s.live_monitor);
        assert_eq!(s.sidebar_width_px, 232);
        assert_eq!(
            AppSettings::from_toml("sidebar_width_px = 40\n").sidebar_width_px,
            76
        );
        assert_eq!(
            AppSettings::from_toml("sidebar_width_px = 900\n").sidebar_width_px,
            232
        );
    }

    fn polling_view(current_hz: u16, measured_hz: u64) -> PollingView {
        PollingView {
            kind_label: "Vader 2".into(),
            measured_hz,
            current_hz,
            rates: vec![125, 250, 500, 1000],
            mutable: true,
        }
    }

    #[test]
    fn polling_hint_only_when_target_above_measured_stream() {
        // Auto: the measured rate IS the native stream — no hint.
        assert!(polling_rate_hint(&polling_view(0, 100)).is_none());
        // No measurement yet — no hint.
        assert!(polling_rate_hint(&polling_view(500, 0)).is_none());
        // Decimation active (200 Hz stream thinned to 125) — no hint.
        assert!(polling_rate_hint(&polling_view(125, 125)).is_none());
        // Target below the native stream — decimation works, no hint.
        assert!(polling_rate_hint(&polling_view(125, 200)).is_none());
        // Vader 2 DInput: every offered rate is above the 100 Hz stream.
        let hint = polling_rate_hint(&polling_view(500, 100)).unwrap();
        assert!(hint.contains("100"), "{hint}");
        assert!(hint.contains("500"), "{hint}");
        // Not mutable (Switch Pro): the card already explains it — no hint.
        let mut p = polling_view(500, 100);
        p.mutable = false;
        assert!(polling_rate_hint(&p).is_none());
    }
}
