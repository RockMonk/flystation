//! Маппинг: составные части рабочей области (UI 2.0, этап 6c.3) —
//! полоса слоёв, инспектор кнопки с прогрессивным раскрытием
//! активаторов, список биндов с поиском и пресетами. Схема пада
//! живёт в widgets/pad_diagram и собирается в app.rs. Все правки
//! идут через ProfileDraft; страница только отображает профиль
//! и шлёт LayoutMessage.

use crate::theme;
use crate::widgets::pad_diagram::PadView;
use iced::widget::{button, column, container, pick_list, row, slider, text, text_input};
use iced::{Element, Length};
use input_engine::activators::ActivatorKind;
use input_engine::engine::ALL_BUTTONS;
use input_engine::profile::{Action, Layer, Profile};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionKindChoice {
    None,
    Button,
    Key,
    MouseButton,
    Turbo,
    Toggle,
    Shift,
    Combo,
}

impl ActionKindChoice {
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "Нет",
            Self::Button => "Кнопка",
            Self::Key => "Клавиша",
            Self::MouseButton => "Мышь",
            Self::Turbo => "Turbo",
            Self::Toggle => "Toggle",
            Self::Shift => "Shift",
            Self::Combo => "Макрос (комбо)",
        }
    }

    pub fn from_action(action: Option<&Action>) -> Self {
        match action {
            None => Self::None,
            Some(Action::Button { .. }) => Self::Button,
            Some(Action::Key { .. }) => Self::Key,
            Some(Action::MouseButton { .. }) => Self::MouseButton,
            Some(Action::Turbo { .. }) => Self::Turbo,
            Some(Action::Toggle { .. }) => Self::Toggle,
            Some(Action::Shift { .. }) => Self::Shift,
            Some(Action::Combo { .. }) => Self::Combo,
        }
    }
}

pub fn activator_label(kind: ActivatorKind) -> &'static str {
    match kind {
        ActivatorKind::Start => "при нажатии",
        ActivatorKind::Single => "одиночное",
        ActivatorKind::Double => "двойное",
        ActivatorKind::Triple => "тройное",
        ActivatorKind::Long => "длинное",
        ActivatorKind::Release => "при отпускании",
    }
}

/// Кнопки мыши, которые принимает движок (`platform::parse_mouse_button`).
pub const MOUSE_BUTTONS: [&str; 5] = [
    "BTN_LEFT",
    "BTN_RIGHT",
    "BTN_MIDDLE",
    "BTN_SIDE",
    "BTN_EXTRA",
];

/// evdev-имя кнопки пада → короткое имя для выпадающего списка.
pub fn short_button_name(code: &str) -> &str {
    match code {
        "BTN_SOUTH" => "A",
        "BTN_EAST" => "B",
        "BTN_WEST" => "X",
        "BTN_NORTH" => "Y",
        "BTN_TL" => "LB",
        "BTN_TR" => "RB",
        "BTN_THUMBL" => "LS",
        "BTN_THUMBR" => "RS",
        "BTN_START" => "START",
        "BTN_SELECT" => "BACK",
        "BTN_MODE" => "GUIDE",
        "BTN_TRIGGER_HAPPY1" => "M1",
        "BTN_TRIGGER_HAPPY2" => "M2",
        "BTN_TRIGGER_HAPPY3" => "M3",
        "BTN_TRIGGER_HAPPY4" => "M4",
        "BTN_TRIGGER_HAPPY5" => "C",
        "BTN_TRIGGER_HAPPY6" => "Z",
        "BTN_TL2" | "LT_DIGITAL" => "LT",
        "BTN_TR2" | "RT_DIGITAL" => "RT",
        other => other,
    }
}

/// Варианты списка с текущим значением, даже если оно не входит
/// в стандартный набор (например, незнакомый код из старого профиля).
pub(crate) fn options_with_current(mut options: Vec<String>, current: &str) -> Vec<String> {
    if !options.iter().any(|o| o == current) {
        options.push(current.to_string());
    }
    options
}

#[derive(Debug, Clone)]
pub enum LayoutMessage {
    SelectButton(String),
    SelectLayer(String),
    SearchChanged(String),
    SetView(PadView),
    SetActionKind(ActionKindChoice),
    TargetChanged(String),
    StartKeyCapture,
    CancelKeyCapture,
    KeyCaptured(String),
    TurboRateChanged(f32),
    ActivatorKind(ActivatorKind),
    ActivatorWindow(f32),
    ActivatorLong(f32),
    ClearActivator,
    NewLayerNameChanged(String),
    CreateLayer,
    DeleteLayer,
    ApplyPreset(String),
    ClearBinding,
    ToggleAdvanced,
}

pub fn action_label(action: &Action) -> String {
    match action {
        Action::Button { code } => format!("кнопка {code}"),
        Action::Key { code } => format!("клавиша {code}"),
        Action::MouseButton { button } => format!("мышь {button}"),
        Action::Turbo { code, rate_hz } => format!("turbo {code} {rate_hz} Гц"),
        Action::Toggle { code } => format!("toggle {code}"),
        Action::Shift { layer } => format!("shift на слой {layer}"),
        Action::Combo { name } => format!("макрос {name}"),
    }
}

pub fn action_target(action: &Action) -> String {
    match action {
        Action::Button { code }
        | Action::Key { code }
        | Action::Turbo { code, .. }
        | Action::Toggle { code } => code.clone(),
        Action::MouseButton { button } => button.clone(),
        Action::Shift { layer } => layer.clone(),
        Action::Combo { name } => name.clone(),
    }
}

/// Короткая подпись действия для бейджа на схеме пада.
pub fn action_badge(action: &Action) -> String {
    match action {
        Action::Button { code } => short_button_name(code).to_string(),
        Action::Key { code } => code
            .strip_prefix("KEY_")
            .unwrap_or(code)
            .chars()
            .take(5)
            .collect(),
        Action::MouseButton { button } => match button.as_str() {
            "BTN_LEFT" => "LMB".to_string(),
            "BTN_RIGHT" => "RMB".to_string(),
            "BTN_MIDDLE" => "MMB".to_string(),
            "BTN_SIDE" => "M4".to_string(),
            "BTN_EXTRA" => "M5".to_string(),
            other => other.trim_start_matches("BTN_").chars().take(3).collect(),
        },
        Action::Turbo { code, .. } => format!("T:{}", short_button_name(code)),
        Action::Toggle { code } => format!("Tg:{}", short_button_name(code)),
        Action::Shift { layer } => format!("Sh:{}", layer.chars().take(4).collect::<String>()),
        Action::Combo { name } => format!("Co:{}", name.chars().take(4).collect::<String>()),
    }
}

/// Профиль-пресет из файлов profiles/*.toml. Применяется как замена
/// map текущего слоя, а не хардкод биндов в UI.
pub fn preset_profile(name: &str) -> Option<Profile> {
    let text = match name {
        "default" => include_str!("../../../../profiles/default.toml"),
        "fps" => include_str!("../../../../profiles/fps.toml"),
        "advanced" => include_str!("../../../../profiles/advanced.toml"),
        _ => return None,
    };
    Profile::from_toml(text).ok()
}

pub fn find_conflicts(profile: &Profile, layer: &Layer) -> Vec<String> {
    let mut warnings = Vec::new();
    let mut seen: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (src, action) in &layer.map {
        if let Action::Button { code } = action {
            if code.eq_ignore_ascii_case("none") {
                continue;
            }
        }
        seen.entry(action_target(action))
            .or_default()
            .push(src.clone());
    }
    for (target, srcs) in seen {
        if srcs.len() > 1 {
            warnings.push(format!(
                "цель {target} назначена на несколько кнопок: {}",
                srcs.join(", ")
            ));
        }
    }
    for (src, action) in &layer.map {
        match action {
            Action::Shift { layer: target }
                if !profile.layers.iter().any(|l| &l.name == target) =>
            {
                warnings.push(format!("{src}: Shift на несуществующий слой {target}"));
            }
            Action::Combo { name } if !profile.combos.iter().any(|c| &c.name == name) => {
                warnings.push(format!("{src}: Combo на несуществующее комбо {name}"));
            }
            _ => {}
        }
    }
    for src in layer.activators.keys() {
        if !layer.map.contains_key(src) {
            warnings.push(format!("активатор без действия: {src}"));
        }
    }
    warnings
}

fn chip<'a>(label: String, active: bool, msg: LayoutMessage) -> Element<'a, LayoutMessage> {
    button(text(label).size(13))
        .style(theme::chip_style(active))
        .padding([5, 12])
        .on_press(msg)
        .into()
}

/// Полоса слоёв: Base + Shift-слои, создание копии слоя, удаление.
pub fn layer_strip<'a>(
    profile: &'a Profile,
    layer_name: &str,
    new_layer_name: &'a str,
) -> Element<'a, LayoutMessage> {
    let mut layers_row = row![text("Слой").size(13).style(theme::muted_style)]
        .spacing(6)
        .align_y(iced::Alignment::Center);
    for l in &profile.layers {
        layers_row = layers_row.push(chip(
            l.name.clone(),
            l.name == layer_name,
            LayoutMessage::SelectLayer(l.name.clone()),
        ));
    }
    let is_first = profile.layers.first().map(|l| l.name.as_str()) == Some(layer_name);
    let mut strip = column![layers_row.wrap()].spacing(6);
    let mut manage = row![
        text_input("имя нового слоя", new_layer_name)
            .on_input(LayoutMessage::NewLayerNameChanged)
            .width(Length::Fixed(160.0)),
        button(text("Создать слой").size(13))
            .style(theme::secondary_style)
            .padding([5, 12])
            .on_press(LayoutMessage::CreateLayer),
    ]
    .spacing(6)
    .align_y(iced::Alignment::Center);
    if !is_first && profile.layers.len() > 1 {
        manage = manage.push(
            button(text("Удалить слой").size(13))
                .style(theme::danger_style_button)
                .padding([5, 12])
                .on_press(LayoutMessage::DeleteLayer),
        );
    }
    strip = strip.push(manage.wrap());
    strip.into()
}

/// Инспектор кнопки: действие и цель по умолчанию, активаторы —
/// под «Дополнительно» (прогрессивное раскрытие).
pub fn button_inspector<'a>(
    profile: &'a Profile,
    selected: Option<&'a str>,
    layer_name: &str,
    capturing: bool,
    advanced_open: bool,
) -> Element<'a, LayoutMessage> {
    let Some(name) = selected else {
        return column![
            text("Кнопка не выбрана").size(15),
            text("Кликните кнопку на схеме пада — или нажмите её на геймпаде: живая подсветка покажет, какая именно.")
                .size(13)
                .style(theme::muted_style),
        ]
        .spacing(8)
        .into();
    };
    let layer = profile
        .layers
        .iter()
        .find(|l| l.name == layer_name)
        .or(profile.layers.first());
    let mut col = column![text(format!("Кнопка {name}")).size(16)].spacing(10);
    let Some(layer) = layer else {
        return col.into();
    };
    let action = layer.map.get(name);
    let kind = ActionKindChoice::from_action(action);
    let mut kind_row = row![text("Действие").size(13).style(theme::muted_style)]
        .spacing(6)
        .align_y(iced::Alignment::Center);
    for k in [
        ActionKindChoice::None,
        ActionKindChoice::Button,
        ActionKindChoice::Key,
        ActionKindChoice::MouseButton,
        ActionKindChoice::Turbo,
        ActionKindChoice::Toggle,
        ActionKindChoice::Shift,
        ActionKindChoice::Combo,
    ] {
        kind_row = kind_row.push(chip(
            k.label().to_string(),
            kind == k,
            LayoutMessage::SetActionKind(k),
        ));
    }
    col = col.push(kind_row.wrap());
    if let Some(action) = action {
        col = col.push(
            text(format!("Текущее: {}", action_label(action)))
                .size(13)
                .style(theme::muted_style),
        );
        let target = action_target(action);
        match action {
            Action::Button { .. } | Action::Turbo { .. } | Action::Toggle { .. } => {
                let options = options_with_current(
                    ALL_BUTTONS.iter().map(|(n, _)| n.to_string()).collect(),
                    short_button_name(&target),
                );
                col = col.push(
                    row![
                        text("Кнопка пада").size(13),
                        pick_list(
                            options,
                            Some(short_button_name(&target).to_string()),
                            LayoutMessage::TargetChanged
                        ),
                    ]
                    .spacing(8)
                    .align_y(iced::Alignment::Center),
                );
            }
            Action::Key { .. } => {
                let mut capture_row = row![
                    text(format!("Клавиша: {target}")).size(13),
                    button(text("Записать нажатием").size(13))
                        .style(theme::chip_style(capturing))
                        .padding([5, 12])
                        .on_press(LayoutMessage::StartKeyCapture),
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center);
                if capturing {
                    capture_row = capture_row.push(
                        text("Нажмите нужную клавишу — Esc отменяет")
                            .size(12)
                            .style(theme::accent_style),
                    );
                    capture_row = capture_row.push(
                        button(text("Отменить").size(13))
                            .style(theme::secondary_style)
                            .padding([5, 12])
                            .on_press(LayoutMessage::CancelKeyCapture),
                    );
                }
                col = col.push(capture_row.wrap());
            }
            Action::MouseButton { .. } => {
                let options = options_with_current(
                    MOUSE_BUTTONS.iter().map(|s| s.to_string()).collect(),
                    &target,
                );
                col = col.push(
                    row![
                        text("Кнопка мыши").size(13),
                        pick_list(options, Some(target.clone()), LayoutMessage::TargetChanged),
                    ]
                    .spacing(8)
                    .align_y(iced::Alignment::Center),
                );
            }
            Action::Shift { .. } => {
                let options = options_with_current(
                    profile.layers.iter().map(|l| l.name.clone()).collect(),
                    &target,
                );
                col = col.push(
                    row![
                        text("Слой").size(13),
                        pick_list(options, Some(target.clone()), LayoutMessage::TargetChanged),
                    ]
                    .spacing(8)
                    .align_y(iced::Alignment::Center),
                );
            }
            Action::Combo { .. } => {
                let options = options_with_current(
                    profile.combos.iter().map(|c| c.name.clone()).collect(),
                    &target,
                );
                col = col.push(
                    row![
                        text("Макрос").size(13),
                        pick_list(options, Some(target.clone()), LayoutMessage::TargetChanged),
                    ]
                    .spacing(8)
                    .align_y(iced::Alignment::Center),
                );
            }
        }
        if let Action::Turbo { rate_hz, .. } = action {
            col = col.push(
                row![
                    text(format!("Частота: {rate_hz} Гц")).size(13),
                    slider(1.0..=50.0, *rate_hz as f32, LayoutMessage::TurboRateChanged)
                        .step(1.0_f32),
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center),
            );
        }
        col = col.push(
            button(text("Убрать действие").size(13))
                .style(theme::danger_style_button)
                .padding([5, 12])
                .on_press(LayoutMessage::ClearBinding),
        );
    } else {
        col = col.push(
            text("Действие не задано — кнопка проходит как есть (passthrough)")
                .size(13)
                .style(theme::muted_style),
        );
    }

    // Прогрессивное раскрытие: активаторы скрыты, пока не нужны.
    col = col.push(
        button(
            text(if advanced_open {
                "Дополнительно: активаторы ▾"
            } else {
                "Дополнительно: активаторы ▸"
            })
            .size(13),
        )
        .style(theme::chip_style(advanced_open))
        .padding([5, 12])
        .on_press(LayoutMessage::ToggleAdvanced),
    );
    if advanced_open {
        let cfg = layer.activators.get(name).copied().unwrap_or_default();
        let mut act_row = row![].spacing(6);
        for k in [
            ActivatorKind::Start,
            ActivatorKind::Single,
            ActivatorKind::Double,
            ActivatorKind::Triple,
            ActivatorKind::Long,
            ActivatorKind::Release,
        ] {
            act_row = act_row.push(chip(
                activator_label(k).to_string(),
                cfg.kind == k,
                LayoutMessage::ActivatorKind(k),
            ));
        }
        let mut adv = column![act_row.wrap()].spacing(8);
        if cfg.kind == ActivatorKind::Single {
            adv = adv.push(
                text("Single срабатывает после истечения окна: при отпускании + window_ms")
                    .size(12)
                    .style(theme::muted_style),
            );
        }
        if matches!(
            cfg.kind,
            ActivatorKind::Single | ActivatorKind::Double | ActivatorKind::Triple
        ) {
            adv = adv.push(
                row![
                    text(format!("Окно: {} мс", cfg.window_ms)).size(13),
                    slider(
                        50.0..=5000.0,
                        cfg.window_ms as f32,
                        LayoutMessage::ActivatorWindow
                    )
                    .step(50.0_f32),
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center),
            );
        }
        if cfg.kind == ActivatorKind::Long {
            adv = adv.push(
                row![
                    text(format!("Порог: {} мс", cfg.long_ms)).size(13),
                    slider(
                        100.0..=10000.0,
                        cfg.long_ms as f32,
                        LayoutMessage::ActivatorLong
                    )
                    .step(100.0_f32),
                ]
                .spacing(8)
                .align_y(iced::Alignment::Center),
            );
        }
        if layer.activators.contains_key(name) {
            adv = adv.push(
                button(text("Сбросить активатор").size(13))
                    .style(theme::secondary_style)
                    .padding([5, 12])
                    .on_press(LayoutMessage::ClearActivator),
            );
        }
        col = col.push(
            container(adv)
                .style(theme::card_style)
                .padding(10)
                .width(Length::Fill),
        );
    }
    col.into()
}

/// Список биндов слоя с поиском, предупреждениями и пресетами.
pub fn bindings_list<'a>(
    profile: &'a Profile,
    layer_name: &str,
    search: &'a str,
) -> Element<'a, LayoutMessage> {
    let layer = profile
        .layers
        .iter()
        .find(|l| l.name == layer_name)
        .or(profile.layers.first());
    let mut col = column![text_input("поиск: кнопка или цель (Ctrl+K)", search)
        .id(iced::widget::text_input::Id::new("layout-search"))
        .on_input(LayoutMessage::SearchChanged),]
    .spacing(8);
    let query = search.to_lowercase();
    if let Some(layer) = layer {
        for (name, _) in ALL_BUTTONS {
            let label = layer
                .map
                .get(name)
                .map(action_label)
                .unwrap_or_else(|| "— passthrough".to_string());
            if !query.is_empty()
                && !name.to_lowercase().contains(&query)
                && !label.to_lowercase().contains(&query)
            {
                continue;
            }
            let mut r = row![
                button(text(name).size(13))
                    .style(theme::chip_style(false))
                    .padding([4, 10])
                    .on_press(LayoutMessage::SelectButton(name.to_string())),
                text(label).size(13),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center);
            if let Some(cfg) = layer.activators.get(name) {
                if cfg.kind != ActivatorKind::Start {
                    r = r.push(
                        text(format!("активатор: {}", activator_label(cfg.kind)))
                            .size(12)
                            .style(theme::muted_style),
                    );
                }
            }
            col = col.push(r);
        }
        let warnings = find_conflicts(profile, layer);
        if !warnings.is_empty() {
            let mut warn_col = column![text("Предупреждения").size(14)].spacing(4);
            for w in warnings {
                warn_col = warn_col.push(text(w).size(12).style(theme::danger_style));
            }
            col = col.push(
                container(warn_col)
                    .style(theme::card_style)
                    .padding(10)
                    .width(Length::Fill),
            );
        }
    }
    col = col.push(
        text("Пресеты раскладки (замена map текущего слоя)")
            .size(13)
            .style(theme::muted_style),
    );
    let mut presets_row = row![].spacing(6);
    for preset in ["default", "fps", "advanced"] {
        presets_row = presets_row.push(chip(
            preset.to_string(),
            false,
            LayoutMessage::ApplyPreset(preset.to_string()),
        ));
    }
    col = col.push(presets_row.wrap());
    col.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn badges_are_short_and_kind_specific() {
        assert_eq!(
            action_badge(&Action::Key {
                code: "KEY_SPACE".into()
            }),
            "SPACE"
        );
        assert_eq!(
            action_badge(&Action::MouseButton {
                button: "BTN_LEFT".into()
            }),
            "LMB"
        );
        assert_eq!(
            action_badge(&Action::Button {
                code: "BTN_SOUTH".into()
            }),
            "A"
        );
        assert_eq!(
            action_badge(&Action::Shift {
                layer: "aiming".into()
            }),
            "Sh:aimi"
        );
        assert_eq!(
            action_badge(&Action::Combo {
                name: "reload".into()
            }),
            "Co:relo"
        );
    }
}
