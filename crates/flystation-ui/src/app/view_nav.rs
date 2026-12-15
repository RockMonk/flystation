use super::*;

pub(crate) fn section_icon(section: NavSection) -> Icon {
    match section {
        NavSection::Device => Icon::Mapping,
        NavSection::Buttons => Icon::Buttons,
        NavSection::Sticks => Icon::Sticks,
        NavSection::Triggers => Icon::Triggers,
        NavSection::Gyro => Icon::Gyro,
        NavSection::Macros => Icon::Macros,
        NavSection::Rumble => Icon::Rumble,
        NavSection::RumblePatterns => Icon::Rumble,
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
        NavSection::Rumble => "nav_rumble",
        NavSection::RumblePatterns => "nav_rumble_patterns",
        NavSection::Light => "nav_light",
        NavSection::Profiles => "nav_profiles",
        NavSection::Tester => "nav_tester",
        NavSection::Settings => "nav_settings",
    };
    i18n::t(lang, key)
}

/// Бейдж секции: «•» несохранённое (dirty), «!» конфликт маппинга,
/// счётчик макросов. Пусто — секции без бейджа.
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

/// Кнопка секции сайдбара: одинаковая ширина, векторный значок,
/// фокус-кольцо 2px при геймпад-фокусе, бейдж справа.
pub(crate) fn section_button(
    state: &FlyStation,
    section: NavSection,
    rail: bool,
) -> Element<'static, Message> {
    let lang = state.app_settings.lang;
    let active = section_is_active(state, section);
    let sections = nav_sections(state);
    let focused = sections.get(state.nav_focus) == Some(&section);
    let badge = section_badge(state, section);
    let mut content = row![icon::icon(
        section_icon(section),
        16.0,
        if active { Tone::Accent } else { Tone::Muted },
    ),]
    .spacing(8)
    .align_y(Alignment::Center);
    if !rail {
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
    }
    button(content)
        .width(Length::Fill)
        .padding(if rail { [8, 0] } else { [8, 12] })
        .style(theme::nav_style_focused(active, focused))
        .on_press(Message::ActivateSection(section))
        .into()
}

pub(crate) fn app_chip(label: String, active: bool, msg: Message) -> Element<'static, Message> {
    button(text(label).size(13))
        .style(theme::chip_style(active))
        .padding([5, 12])
        .on_press(msg)
        .into()
}

/// Чип прогрессивного раскрытия с векторным шевроном (глифы ▾/▸
/// шрифт iced не содержит — рисовались пустыми квадратами).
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
