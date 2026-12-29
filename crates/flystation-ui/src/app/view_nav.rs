use super::*;
use crate::widgets::help_tip::help_tip;

pub(crate) fn section_icon(section: NavSection) -> Icon {
    match section {
        NavSection::Device => Icon::Mapping,
        NavSection::Buttons => Icon::Buttons,
        NavSection::Sticks => Icon::Sticks,
        NavSection::Triggers => Icon::Triggers,
        NavSection::Gyro => Icon::Gyro,
        NavSection::Macros => Icon::Macros,
        NavSection::Radial => Icon::Radial,
        NavSection::Rumble => Icon::Rumble,
        NavSection::RumblePatterns => Icon::RumblePatterns,
        NavSection::Light => Icon::Light,
        NavSection::Profiles => Icon::Profiles,
        NavSection::Tester => Icon::Tester,
        NavSection::Settings => Icon::Settings,
    }
}

pub(crate) fn section_label(lang: Lang, section: NavSection) -> &'static str {
    let key = match section {
        NavSection::Device => "nav_device",
        NavSection::Buttons => "nav_buttons",
        NavSection::Sticks => "nav_sticks",
        NavSection::Triggers => "nav_triggers",
        NavSection::Gyro => "nav_gyro",
        NavSection::Macros => "nav_macros",
        NavSection::Radial => "nav_radial",
        NavSection::Rumble => "nav_rumble",
        NavSection::RumblePatterns => "nav_rumble_patterns",
        NavSection::Light => "nav_light",
        NavSection::Profiles => "nav_profiles",
        NavSection::Tester => "nav_tester",
        NavSection::Settings => "nav_settings",
    };
    i18n::t(lang, key)
}

/// Section badge: "•" unsaved (dirty), "!" mapping conflict,
/// macro counter. Empty — sections without a badge.
pub(crate) fn section_badge(state: &FlyStation, section: NavSection) -> String {
    let dirty = state.draft.as_ref().map(|d| d.is_dirty()).unwrap_or(false);
    match section {
        NavSection::Buttons => {
            if let Some(draft) = &state.draft {
                let profile = draft.current();
                let layer_name = layout_layer_name(state);
                if let Some(layer) = profile
                    .layers
                    .iter()
                    .find(|l| l.name == layer_name)
                    .or(profile.layers.first())
                {
                    if !layout::find_conflicts(profile, layer).is_empty() {
                        return "!".to_string();
                    }
                }
            }
            if dirty {
                "•".to_string()
            } else {
                String::new()
            }
        }
        NavSection::Macros => state
            .draft
            .as_ref()
            .map(|d| d.current().combos.len().to_string())
            .unwrap_or_default(),
        NavSection::Radial => state
            .draft
            .as_ref()
            .map(|d| d.current().radial_menus.len().to_string())
            .unwrap_or_default(),
        NavSection::Rumble | NavSection::Sticks | NavSection::Triggers | NavSection::Gyro => {
            if dirty {
                "•".to_string()
            } else {
                String::new()
            }
        }
        _ => String::new(),
    }
}

pub(crate) fn section_help(lang: Lang, section: NavSection) -> &'static str {
    let en = lang == Lang::En;
    match section {
        NavSection::Device => {
            if en {
                "Device state, connection and live input."
            } else {
                "Состояние устройства, подключение и живой ввод."
            }
        }
        NavSection::Buttons => {
            if en {
                "Assign actions to gamepad buttons and profile layers. Select a button on the pad diagram or in the binding list."
            } else {
                "Назначение действий кнопкам геймпада и слоям профиля. Кнопку можно выбрать на схеме геймпада или в списке биндов."
            }
        }
        NavSection::Sticks => {
            if en {
                "Stick deadzones, response curves, zones and related processing."
            } else {
                "Мёртвые зоны стиков, кривые отклика, зоны и связанная обработка."
            }
        }
        NavSection::Triggers => {
            if en {
                "Trigger deadzones, response curves, zones and related processing."
            } else {
                "Мёртвые зоны триггеров, кривые отклика, зоны и связанная обработка."
            }
        }
        NavSection::Gyro => {
            if en {
                "Gyroscope aiming, flick stick and stick-to-mouse settings."
            } else {
                "Прицеливание гироскопом, flick stick и настройки stick-to-mouse."
            }
        }
        NavSection::Macros => {
            if en {
                "Macros and combos built from timed steps."
            } else {
                "Макросы и комбо, собранные из шагов с таймингом."
            }
        }
        NavSection::Radial => {
            if en {
                "Radial menus: choose a sector with the right stick and assign an action to each sector."
            } else {
                "Radial-меню: сектор выбирается правым стиком, каждому сектору назначается действие."
            }
        }
        NavSection::Rumble => {
            if en {
                "Rumble level and motor test."
            } else {
                "Уровень вибрации и тест моторов."
            }
        }
        NavSection::RumblePatterns => {
            if en {
                "Library of rumble patterns and the step builder for new patterns."
            } else {
                "Библиотека паттернов вибрации и конструктор шагов для новых паттернов."
            }
        }
        NavSection::Light => {
            if en {
                "Device lighting and device configuration available for the connected pad."
            } else {
                "Подсветка устройства и доступная для подключённого геймпада конфигурация."
            }
        }
        NavSection::Profiles => {
            if en {
                "Profile library, layer preview and profile management."
            } else {
                "Библиотека профилей, предпросмотр слоёв и управление профилями."
            }
        }
        NavSection::Tester => {
            if en {
                "Live input: buttons, axes, gyroscope, polling rate and latency."
            } else {
                "Живой ввод: кнопки, оси, гироскоп, частота опроса и задержка."
            }
        }
        NavSection::Settings => {
            if en {
                "Application settings, service controls and diagnostics."
            } else {
                "Настройки приложения, управление сервисом и диагностика."
            }
        }
    }
}

/// Sidebar section button with a help mark. Labels disappear in the
/// compact sidebar; the icon, badge and help mark remain.
pub(crate) fn section_button(
    state: &FlyStation,
    section: NavSection,
    show_label: bool,
) -> Element<'static, Message> {
    let lang = state.app_settings.lang;
    let active = section_is_active(state, section);
    let sections = nav_sections(state);
    let focused = sections.get(state.nav_focus) == Some(&section);
    let badge = section_badge(state, section);
    let mut content = row![].spacing(6).align_y(Alignment::Center);
    if !show_label {
        content = content.push(iced::widget::horizontal_space().width(Length::Fill));
    }
    content = content.push(icon::icon(
        section_icon(section),
        16.0,
        if active { Tone::Accent } else { Tone::Muted },
    ));
    if show_label {
        content = content.push(text(section_label(lang, section)).size(13));
        if !badge.is_empty() {
            content = content
                .push(iced::widget::horizontal_space().width(Length::Fill))
                .push(
                    text(badge.clone())
                        .size(11)
                        .font(theme::MONO)
                        .style(if badge == "!" {
                            theme::danger_style
                        } else {
                            theme::accent_style
                        }),
                );
        }
    } else if !badge.is_empty() {
        content = content.push(text(badge.clone()).size(10).font(theme::MONO).style(
            if badge == "!" {
                theme::danger_style
            } else {
                theme::accent_style
            },
        ));
    }
    if !show_label {
        content = content.push(iced::widget::horizontal_space().width(Length::Fill));
    }
    let section_button = button(content)
        .width(Length::Fill)
        .padding(if show_label { [8, 10] } else { [8, 0] })
        .style(theme::nav_style_focused(active, focused))
        .on_press(Message::ActivateSection(section));
    row![section_button, help_tip(section_help(lang, section))]
        .spacing(4)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .into()
}

pub(crate) fn app_chip(label: String, active: bool, msg: Message) -> Element<'static, Message> {
    button(text(label).size(13))
        .style(theme::chip_style(active))
        .padding([5, 12])
        .on_press(msg)
        .into()
}

/// Progressive disclosure chip with a vector chevron (the ▾/▸ glyphs
/// are not in the iced font — they rendered as empty squares).
pub(crate) fn disclosure_chip(
    label: &'static str,
    open: bool,
    msg: Message,
) -> Element<'static, Message> {
    button(
        row![
            text(label).size(13),
            icon::icon(
                if open {
                    Icon::ChevronDown
                } else {
                    Icon::ChevronRight
                },
                12.0,
                if open { Tone::Accent } else { Tone::Text },
            ),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .style(theme::chip_style(open))
    .padding([5, 12])
    .on_press(msg)
    .into()
}
