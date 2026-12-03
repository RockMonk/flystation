//! Страница «Раскладка» (этап 6.3): схема пада на canvas, слои,
//! инспектор кнопки и активатора, таблица биндов с поиском,
//! предупреждения о конфликтах, пресеты из профилей TOML.
//! Все правки идут через ProfileDraft в app.rs; эта страница
//! только отображает профиль и шлёт LayoutMessage.

use crate::widgets::pad_diagram::{PadDiagram, PadView};
use iced::widget::{button, canvas, column, pick_list, row, slider, text, text_input};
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
            Self::Combo => "Комбо",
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
}

pub fn action_label(action: &Action) -> String {
    match action {
        Action::Button { code } => format!("кнопка {code}"),
        Action::Key { code } => format!("клавиша {code}"),
        Action::MouseButton { button } => format!("мышь {button}"),
        Action::Turbo { code, rate_hz } => format!("turbo {code} {rate_hz} Гц"),
        Action::Toggle { code } => format!("toggle {code}"),
        Action::Shift { layer } => format!("shift на слой {layer}"),
        Action::Combo { name } => format!("комбо {name}"),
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

#[allow(clippy::too_many_arguments)]
pub fn view<'a>(
    profile: &'a Profile,
    selected: Option<&'a str>,
    layer_name: String,
    search: &'a str,
    new_layer_name: &'a str,
    pad_view: PadView,
    pressed: Vec<String>,
    capturing: bool,
) -> Element<'a, LayoutMessage> {
    let layer_name = layer_name.as_str();
    let layer = profile
        .layers
        .iter()
        .find(|l| l.name == layer_name)
        .or(profile.layers.first());
    let mut col = column![text("Раскладка").size(20)].spacing(8);
    col = col.push(
        row![
            button(if pad_view == PadView::Top {
                "Вид сверху (выбран)"
            } else {
                "Вид сверху"
            })
            .on_press(LayoutMessage::SetView(PadView::Top)),
            button(if pad_view == PadView::Back {
                "Вид сзади (M1–M4) (выбран)"
            } else {
                "Вид сзади (M1–M4)"
            })
            .on_press(LayoutMessage::SetView(PadView::Back)),
        ]
        .spacing(8),
    );
    let diagram = PadDiagram {
        pressed,
        selected: selected.map(|s| s.to_string()),
        view: pad_view,
    };
    let diagram_el: Element<String> = canvas::Canvas::new(diagram)
        .width(Length::Fixed(640.0))
        .height(Length::Fixed(360.0))
        .into();
    col = col.push(diagram_el.map(LayoutMessage::SelectButton));
    let mut layers_row = row![text("Слой:")].spacing(8);
    for l in &profile.layers {
        let label = if l.name == layer_name {
            format!("{} (выбран)", l.name)
        } else {
            l.name.clone()
        };
        layers_row = layers_row
            .push(button(text(label)).on_press(LayoutMessage::SelectLayer(l.name.clone())));
    }
    col = col.push(layers_row.wrap());
    col = col.push(
        row![
            text_input("имя нового слоя", new_layer_name)
                .on_input(LayoutMessage::NewLayerNameChanged),
            button("Создать копию слоя").on_press(LayoutMessage::CreateLayer),
        ]
        .spacing(8),
    );
    if let Some(layer) = layer {
        let is_first = profile.layers.first().map(|l| &l.name) == Some(&layer.name);
        if !is_first && profile.layers.len() > 1 {
            col = col.push(button("Удалить этот слой").on_press(LayoutMessage::DeleteLayer));
        }
    }
    if let Some(name) = selected {
        col = col.push(text(format!("Кнопка: {name}")).size(16));
        if let Some(layer) = layer {
            let action = layer.map.get(name);
            let kind = ActionKindChoice::from_action(action);
            let mut kind_row = row![text("Действие:")].spacing(8);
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
                let label = if kind == k {
                    format!("{} (выбрано)", k.label())
                } else {
                    k.label().to_string()
                };
                kind_row =
                    kind_row.push(button(text(label)).on_press(LayoutMessage::SetActionKind(k)));
            }
            col = col.push(kind_row.wrap());
            if let Some(action) = action {
                col = col.push(text(format!("Текущее: {}", action_label(action))));
                let target = action_target(action);
                match action {
                    Action::Button { .. } | Action::Turbo { .. } | Action::Toggle { .. } => {
                        let options = options_with_current(
                            ALL_BUTTONS.iter().map(|(n, _)| n.to_string()).collect(),
                            short_button_name(&target),
                        );
                        col = col.push(
                            row![
                                text("Кнопка пада:"),
                                pick_list(
                                    options,
                                    Some(short_button_name(&target).to_string()),
                                    LayoutMessage::TargetChanged
                                ),
                            ]
                            .spacing(8),
                        );
                    }
                    Action::Key { .. } => {
                        let mut capture_row = row![
                            text(format!("Клавиша: {target}")),
                            button("Записать нажатием").on_press(LayoutMessage::StartKeyCapture),
                        ]
                        .spacing(8);
                        if capturing {
                            capture_row = capture_row
                                .push(text("Нажмите нужную клавишу — Esc отменяет запись"));
                            capture_row = capture_row.push(
                                button("Отменить запись").on_press(LayoutMessage::CancelKeyCapture),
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
                                text("Кнопка мыши:"),
                                pick_list(
                                    options,
                                    Some(target.clone()),
                                    LayoutMessage::TargetChanged
                                ),
                            ]
                            .spacing(8),
                        );
                    }
                    Action::Shift { .. } => {
                        let options = options_with_current(
                            profile.layers.iter().map(|l| l.name.clone()).collect(),
                            &target,
                        );
                        col = col.push(
                            row![
                                text("Слой:"),
                                pick_list(
                                    options,
                                    Some(target.clone()),
                                    LayoutMessage::TargetChanged
                                ),
                            ]
                            .spacing(8),
                        );
                    }
                    Action::Combo { .. } => {
                        let options = options_with_current(
                            profile.combos.iter().map(|c| c.name.clone()).collect(),
                            &target,
                        );
                        col = col.push(
                            row![
                                text("Комбо:"),
                                pick_list(
                                    options,
                                    Some(target.clone()),
                                    LayoutMessage::TargetChanged
                                ),
                            ]
                            .spacing(8),
                        );
                    }
                }
                if let Action::Turbo { rate_hz, .. } = action {
                    col = col.push(
                        row![
                            text(format!("Частота Turbo: {rate_hz} Гц")),
                            slider(1.0..=50.0, *rate_hz as f32, LayoutMessage::TurboRateChanged)
                                .step(1.0_f32),
                        ]
                        .spacing(8),
                    );
                }
                col = col.push(button("Убрать действие").on_press(LayoutMessage::ClearBinding));
            } else {
                col = col.push(text(
                    "Действие не задано — passthrough (кнопка проходит как есть)",
                ));
            }
            let cfg = layer.activators.get(name).copied().unwrap_or_default();
            col = col.push(text("Активатор").size(16));
            let mut act_row = row![].spacing(8);
            for k in [
                ActivatorKind::Start,
                ActivatorKind::Single,
                ActivatorKind::Double,
                ActivatorKind::Triple,
                ActivatorKind::Long,
                ActivatorKind::Release,
            ] {
                let label = if cfg.kind == k {
                    format!("{} (выбран)", activator_label(k))
                } else {
                    activator_label(k).to_string()
                };
                act_row =
                    act_row.push(button(text(label)).on_press(LayoutMessage::ActivatorKind(k)));
            }
            col = col.push(act_row.wrap());
            if cfg.kind == ActivatorKind::Single {
                col = col.push(text(
                    "Single срабатывает после истечения окна: при отпускании + window_ms",
                ));
            }
            if matches!(
                cfg.kind,
                ActivatorKind::Single | ActivatorKind::Double | ActivatorKind::Triple
            ) {
                col = col.push(
                    row![
                        text(format!("Окно: {} мс", cfg.window_ms)),
                        slider(
                            50.0..=5000.0,
                            cfg.window_ms as f32,
                            LayoutMessage::ActivatorWindow
                        )
                        .step(50.0_f32),
                    ]
                    .spacing(8),
                );
            }
            if cfg.kind == ActivatorKind::Long {
                col = col.push(
                    row![
                        text(format!("Порог: {} мс", cfg.long_ms)),
                        slider(
                            100.0..=10000.0,
                            cfg.long_ms as f32,
                            LayoutMessage::ActivatorLong
                        )
                        .step(100.0_f32),
                    ]
                    .spacing(8),
                );
            }
            if layer.activators.contains_key(name) {
                col =
                    col.push(button("Сбросить активатор").on_press(LayoutMessage::ClearActivator));
            }
        }
    } else {
        col = col.push(text("Выберите кнопку на схеме или в таблице ниже"));
    }
    col = col.push(text("Бинды").size(16));
    col = col.push(
        text_input("поиск: кнопка или цель", search)
            .id(iced::widget::text_input::Id::new("layout-search"))
            .on_input(LayoutMessage::SearchChanged),
    );
    let query = search.to_lowercase();
    for (name, _) in ALL_BUTTONS {
        if let Some(layer) = layer {
            let label = layer
                .map
                .get(name)
                .map(action_label)
                .unwrap_or_else(|| "— (passthrough)".to_string());
            if !query.is_empty()
                && !name.to_lowercase().contains(&query)
                && !label.to_lowercase().contains(&query)
            {
                continue;
            }
            let mut r = row![
                button(text(name)).on_press(LayoutMessage::SelectButton(name.to_string())),
                text(label),
            ]
            .spacing(8);
            if let Some(cfg) = layer.activators.get(name) {
                if cfg.kind != ActivatorKind::Start {
                    r = r.push(text(format!("активатор: {}", activator_label(cfg.kind))));
                }
            }
            col = col.push(r);
        }
    }
    if let Some(layer) = layer {
        let warnings = find_conflicts(profile, layer);
        if !warnings.is_empty() {
            col = col.push(text("Предупреждения").size(16));
            for w in warnings {
                col = col.push(text(format!("Предупреждение: {w}")));
            }
        }
    }
    col = col.push(text("Пресеты раскладки (замена map текущего слоя)").size(16));
    let mut presets_row = row![].spacing(8);
    for preset in ["default", "fps", "advanced"] {
        presets_row = presets_row
            .push(button(preset).on_press(LayoutMessage::ApplyPreset(preset.to_string())));
    }
    col = col.push(presets_row.wrap());
    col.into()
}
