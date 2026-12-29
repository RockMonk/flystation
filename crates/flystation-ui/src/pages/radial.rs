//! Radial menu editor (Phase 4b) and the wheel overlay.
//! The menu opens while a button with Action::Radial is held, the sector
//! is selected with the right stick, and the sector's action fires
//! as a pulse when the button is released (the input-engine crate).
//! Edits are applied by app.rs through the profile draft.

use crate::pages::layout::{
    button_names_for_kind, mouse_choices, options_with_current, short_button_name,
};
use crate::theme;
use crate::widgets::help_tip::help_tip;
use flystation_ipc::RadialLive;
use iced::alignment::{Horizontal, Vertical};
use iced::widget::canvas::{self, Event, Frame, Geometry, Path, Text};
use iced::widget::{button, column, pick_list, row, text, text_input};
use iced::{mouse, Color, Element, Length, Point, Rectangle, Renderer, Theme};
use input_engine::profile::{
    parse_target, Profile, RadialMenu, RadialSector, MAX_RADIAL_SECTORS, MIN_RADIAL_SECTORS,
};
use std::f32::consts::TAU;

/// Sector target kind: the target is stored as a string with a
/// `key:` / `button:` / `mouse:` / `combo:` prefix (like zone mappings).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SectorTargetKind {
    Key,
    Button,
    Mouse,
    Combo,
}

impl SectorTargetKind {
    fn label(self) -> &'static str {
        match self {
            Self::Key => crate::i18n::tr("Клавиша", "Key"),
            Self::Button => crate::i18n::tr("Кнопка пада", "Pad button"),
            Self::Mouse => crate::i18n::tr("Мышь", "Mouse"),
            Self::Combo => crate::i18n::tr("Макрос", "Macro"),
        }
    }
}

impl std::fmt::Display for SectorTargetKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

#[derive(Debug, Clone)]
pub enum RadialMessage {
    Select(usize),
    AddMenu,
    Delete(usize),
    NameChanged(usize, String),
    AddSector(usize),
    DeleteSector(usize, usize),
    MoveSectorUp(usize, usize),
    MoveSectorDown(usize, usize),
    SectorLabelChanged(usize, usize, String),
    SectorTargetKindChanged(usize, usize, SectorTargetKind),
    SectorTargetValueChanged(usize, usize, String),
}

/// Sector target kind derived from its string.
pub fn sector_target_kind(target: &str) -> SectorTargetKind {
    if target.starts_with("combo:") {
        return SectorTargetKind::Combo;
    }
    match parse_target(target) {
        Some(("button", _)) => SectorTargetKind::Button,
        Some(("mouse", _)) => SectorTargetKind::Mouse,
        _ => SectorTargetKind::Key,
    }
}

/// Sector target value without the prefix (key/button/mouse code
/// or macro name).
pub fn sector_target_value(target: &str) -> &str {
    if let Some(name) = target.strip_prefix("combo:") {
        return name;
    }
    parse_target(target).map(|(_, code)| code).unwrap_or(target)
}

/// Default target when the sector kind changes.
pub fn default_sector_target(kind: SectorTargetKind, profile: &Profile) -> String {
    match kind {
        SectorTargetKind::Key => "key:KEY_A".into(),
        SectorTargetKind::Button => "button:A".into(),
        SectorTargetKind::Mouse => "mouse:BTN_LEFT".into(),
        SectorTargetKind::Combo => format!(
            "combo:{}",
            profile
                .combos
                .first()
                .map(|c| c.name.as_str())
                .unwrap_or("")
        ),
    }
}

/// Default sector for the "Add sector" button.
pub fn default_sector(n: usize) -> RadialSector {
    RadialSector {
        label: crate::tr_format!("Сектор {n}", "Sector {n}"),
        target: "key:KEY_A".into(),
    }
}

/// Sector position label: sector 0 is up, then clockwise
/// (like sector_from_stick in the engine).
pub fn sector_position_label(idx: usize, count: usize) -> String {
    let names8 = [
        crate::i18n::tr("вверх", "up"),
        crate::i18n::tr("вверх-вправо", "up-right"),
        crate::i18n::tr("вправо", "right"),
        crate::i18n::tr("вниз-вправо", "down-right"),
        crate::i18n::tr("вниз", "down"),
        crate::i18n::tr("вниз-влево", "down-left"),
        crate::i18n::tr("влево", "left"),
        crate::i18n::tr("вверх-влево", "up-left"),
    ];
    let names4 = [
        crate::i18n::tr("вверх", "up"),
        crate::i18n::tr("вправо", "right"),
        crate::i18n::tr("вниз", "down"),
        crate::i18n::tr("влево", "left"),
    ];
    match count {
        8 => names8[idx % 8].to_string(),
        4 => names4[idx % 4].to_string(),
        _ if count > 0 => format!("{}°", idx * 360 / count),
        _ => String::new(),
    }
}

/// Radial menu wheel on canvas: wedge sectors, the selected one
/// in the accent color, the menu name or the selected sector's label
/// in the center. Used both as a preview in the editor and as an overlay
/// driven by live state from the daemon.
#[derive(Debug, Clone)]
pub struct RadialWheel {
    pub name: String,
    pub labels: Vec<String>,
    pub selected: Option<usize>,
}

impl RadialWheel {
    pub fn from_menu(menu: &RadialMenu) -> Self {
        Self {
            name: menu.name.clone(),
            labels: menu.sectors.iter().map(|s| s.label.clone()).collect(),
            selected: None,
        }
    }

    pub fn from_live(live: &RadialLive) -> Self {
        Self {
            name: live.name.clone(),
            labels: live.labels.clone(),
            selected: live.selected,
        }
    }
}

fn wedge_path(center: Point, radius: f32, start: f32, width: f32) -> Path {
    Path::new(|b| {
        b.move_to(center);
        let segments = 16;
        for k in 0..=segments {
            let a = start + width * k as f32 / segments as f32;
            b.line_to(Point::new(
                center.x + radius * a.sin(),
                center.y - radius * a.cos(),
            ));
        }
        b.line_to(center);
    })
}

impl canvas::Program<RadialMessage> for RadialWheel {
    type State = ();

    fn update(
        &self,
        _state: &mut Self::State,
        _event: Event,
        _bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> (canvas::event::Status, Option<RadialMessage>) {
        (canvas::event::Status::Ignored, None)
    }

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let palette = theme.palette();
        let center = Point::new(bounds.width / 2.0, bounds.height / 2.0);
        let radius = (bounds.width.min(bounds.height) / 2.0 - 6.0).max(10.0);
        let count = self.labels.len();
        if count > 0 {
            let width = TAU / count as f32;
            for (i, label) in self.labels.iter().enumerate() {
                let start = i as f32 * width - width / 2.0;
                let wedge = wedge_path(center, radius, start, width);
                let is_selected = self.selected == Some(i);
                let fill = if is_selected {
                    palette.primary
                } else if i % 2 == 0 {
                    Color {
                        a: 0.10,
                        ..palette.text
                    }
                } else {
                    Color {
                        a: 0.17,
                        ..palette.text
                    }
                };
                frame.fill(&wedge, fill);
                frame.stroke(
                    &wedge,
                    canvas::Stroke::default()
                        .with_color(Color {
                            a: 0.4,
                            ..palette.text
                        })
                        .with_width(1.0),
                );
                let mid = i as f32 * width;
                let label_pos = Point::new(
                    center.x + radius * 0.68 * mid.sin(),
                    center.y - radius * 0.68 * mid.cos(),
                );
                frame.fill_text(Text {
                    content: label.clone(),
                    position: label_pos,
                    color: if is_selected {
                        palette.background
                    } else {
                        palette.text
                    },
                    size: 13.0.into(),
                    font: iced::Font::default(),
                    horizontal_alignment: Horizontal::Center,
                    vertical_alignment: Vertical::Center,
                    line_height: iced::widget::text::LineHeight::Relative(1.0),
                    shaping: iced::widget::text::Shaping::Basic,
                });
            }
        }
        let inner = Path::circle(center, radius * 0.34);
        frame.fill(
            &inner,
            Color {
                a: 0.92,
                ..palette.background
            },
        );
        frame.stroke(
            &inner,
            canvas::Stroke::default()
                .with_color(if self.selected.is_some() {
                    palette.primary
                } else {
                    Color {
                        a: 0.4,
                        ..palette.text
                    }
                })
                .with_width(1.5),
        );
        let center_label = self
            .selected
            .and_then(|i| self.labels.get(i).cloned())
            .unwrap_or_else(|| self.name.clone());
        frame.fill_text(Text {
            content: center_label,
            position: center,
            color: palette.text,
            size: 12.0.into(),
            font: iced::Font::default(),
            horizontal_alignment: Horizontal::Center,
            vertical_alignment: Vertical::Center,
            line_height: iced::widget::text::LineHeight::Relative(1.0),
            shaping: iced::widget::text::Shaping::Basic,
        });
        vec![frame.into_geometry()]
    }
}

/// Overlay of an open menu driven by the daemon's live state.
pub fn overlay_view(live: &RadialLive) -> Element<'_, RadialMessage> {
    column![
        text(format!("Radial: {}", live.name)).size(14),
        canvas::Canvas::new(RadialWheel::from_live(live))
            .width(Length::Fixed(320.0))
            .height(Length::Fixed(320.0)),
    ]
    .spacing(6)
    .align_x(iced::Alignment::Center)
    .into()
}

fn sector_value_picker<'a>(
    idx: usize,
    j: usize,
    sector: &'a RadialSector,
    profile: &'a Profile,
    device_kind: &str,
) -> Element<'a, RadialMessage> {
    let value = sector_target_value(&sector.target);
    match sector_target_kind(&sector.target) {
        SectorTargetKind::Key => text_input("KEY_A", value)
            .style(theme::text_input_style)
            .on_input(move |s| RadialMessage::SectorTargetValueChanged(idx, j, s))
            .width(Length::Fixed(110.0))
            .into(),
        SectorTargetKind::Button => pick_list(
            options_with_current(button_names_for_kind(device_kind), short_button_name(value)),
            Some(short_button_name(value).to_string()),
            move |v| RadialMessage::SectorTargetValueChanged(idx, j, v),
        )
        .into(),
        SectorTargetKind::Mouse => {
            let choices = mouse_choices(value);
            let current = choices.iter().find(|c| c.value == value).cloned();
            pick_list(choices, current, move |c| {
                RadialMessage::SectorTargetValueChanged(idx, j, c.value)
            })
            .into()
        }
        SectorTargetKind::Combo => pick_list(
            options_with_current(
                profile.combos.iter().map(|c| c.name.clone()).collect(),
                value,
            ),
            Some(value.to_string()),
            move |v| RadialMessage::SectorTargetValueChanged(idx, j, v),
        )
        .into(),
    }
}

fn menu_editor<'a>(
    idx: usize,
    menu: &'a RadialMenu,
    profile: &'a Profile,
    device_kind: &str,
) -> Element<'a, RadialMessage> {
    let mut col = column![
        row![
            text(crate::i18n::tr("Имя:", "Name:")),
            text_input("radial-name", &menu.name)
                .style(theme::text_input_style)
                .on_input(move |s| RadialMessage::NameChanged(idx, s)),
        ]
        .spacing(8),
        canvas::Canvas::new(RadialWheel::from_menu(menu))
            .width(Length::Fixed(260.0))
            .height(Length::Fixed(260.0)),
    ]
    .spacing(8);
    let count = menu.sectors.len();
    for (j, sector) in menu.sectors.iter().enumerate() {
        let kind = sector_target_kind(&sector.target);
        let r = row![
            text(format!("{}. {}", j + 1, sector_position_label(j, count))).size(12),
            text_input(crate::i18n::tr("подпись", "label"), &sector.label)
                .style(theme::text_input_style)
                .on_input(move |s| RadialMessage::SectorLabelChanged(idx, j, s))
                .width(Length::Fixed(120.0)),
            pick_list(
                vec![
                    SectorTargetKind::Key,
                    SectorTargetKind::Button,
                    SectorTargetKind::Mouse,
                    SectorTargetKind::Combo,
                ],
                Some(kind),
                move |k| RadialMessage::SectorTargetKindChanged(idx, j, k),
            ),
            sector_value_picker(idx, j, sector, profile, device_kind),
            button(crate::i18n::tr("Вверх", "Up")).on_press(RadialMessage::MoveSectorUp(idx, j)),
            button(crate::i18n::tr("Вниз", "Down")).on_press(RadialMessage::MoveSectorDown(idx, j)),
            button(crate::i18n::tr("Удалить", "Delete"))
                .on_press(RadialMessage::DeleteSector(idx, j)),
        ]
        .spacing(6)
        .align_y(iced::Alignment::Center);
        col = col.push(r.wrap());
    }
    if count < MAX_RADIAL_SECTORS {
        col = col.push(
            button(text(crate::i18n::tr("Добавить сектор", "Add sector")).size(13))
                .style(theme::secondary_style)
                .padding([5, 12])
                .on_press(RadialMessage::AddSector(idx)),
        );
    } else {
        col = col.push(
            text(crate::tr_format!(
                "Секторов максимум: {MAX_RADIAL_SECTORS}",
                "Maximum sectors: {MAX_RADIAL_SECTORS}"
            ))
            .size(12)
            .style(theme::muted_style),
        );
    }
    if count <= MIN_RADIAL_SECTORS {
        col = col.push(
            text(crate::tr_format!(
                "Секторов минимум: {MIN_RADIAL_SECTORS}",
                "Minimum sectors: {MIN_RADIAL_SECTORS}"
            ))
            .size(12)
            .style(theme::muted_style),
        );
    }
    col.into()
}

pub fn view<'a>(
    profile: &'a Profile,
    selected: Option<usize>,
    device_kind: &str,
) -> Element<'a, RadialMessage> {
    let mut col = column![
        row![
            button(text(crate::i18n::tr("Добавить меню", "Add menu")).size(13))
                .style(theme::secondary_style)
                .padding([5, 12])
                .on_press(RadialMessage::AddMenu),
            help_tip(crate::i18n::tr("Меню открывается, пока зажата кнопка с действием «Radial»: сектор выбирается правым стиком, при отпускании кнопки действие сектора срабатывает импульсом. Создайте меню здесь, затем на схеме выберите кнопку → действие «Radial» → «Применить». Сектор 1 — вверх, далее по часовой стрелке.", "The menu opens while a button with the “Radial” action is held: choose a sector with the right stick, and releasing the button fires the sector action as a pulse. Create a menu here, then select a button on the diagram → “Radial” action → “Apply”. Sector 1 is up, then clockwise.")),
        ]
        .spacing(6)
        .align_y(iced::Alignment::Center),
    ]
    .spacing(8);
    if profile.radial_menus.is_empty() {
        col = col.push(
            text(crate::i18n::tr(
                "В профиле пока нет radial-меню",
                "No radial menus in the profile yet",
            ))
            .size(13)
            .style(theme::muted_style),
        );
    }
    for (i, menu) in profile.radial_menus.iter().enumerate() {
        let title = if menu.name.trim().is_empty() {
            crate::tr_format!("меню {}", "menu {}", i + 1)
        } else {
            menu.name.clone()
        };
        col = col.push(
            row![
                button(text(title).size(13))
                    .style(theme::chip_style(selected == Some(i)))
                    .padding([4, 12])
                    .on_press(RadialMessage::Select(i)),
                button(text(crate::i18n::tr("Удалить", "Delete")).size(12))
                    .style(theme::danger_style_button)
                    .padding([4, 10])
                    .on_press(RadialMessage::Delete(i)),
                text(crate::tr_format!(
                    "секторов: {}",
                    "sectors: {}",
                    menu.sectors.len()
                ))
                .size(12)
                .style(theme::muted_style),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center)
            .wrap(),
        );
        if selected == Some(i) {
            col = col.push(menu_editor(i, menu, profile, device_kind));
            let status = match menu.validate(&profile.combos) {
                Ok(()) => crate::i18n::tr("меню валидно", "menu is valid").to_string(),
                Err(e) => crate::tr_format!("ошибка меню: {e}", "menu error: {e}"),
            };
            col = col.push(text(status));
        }
    }
    col.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use input_engine::profile::chord_target_valid;

    #[test]
    fn sector_target_kind_and_value() {
        assert_eq!(sector_target_kind("key:KEY_A"), SectorTargetKind::Key);
        assert_eq!(sector_target_kind("button:B"), SectorTargetKind::Button);
        assert_eq!(
            sector_target_kind("mouse:BTN_LEFT"),
            SectorTargetKind::Mouse
        );
        assert_eq!(sector_target_kind("combo:heal"), SectorTargetKind::Combo);
        assert_eq!(sector_target_value("key:KEY_A"), "KEY_A");
        assert_eq!(sector_target_value("combo:heal"), "heal");
    }

    #[test]
    fn default_targets_are_valid() {
        let mut profile = Profile::default();
        for kind in [
            SectorTargetKind::Key,
            SectorTargetKind::Button,
            SectorTargetKind::Mouse,
        ] {
            assert!(chord_target_valid(&default_sector_target(kind, &profile)));
        }
        profile.combos.push(input_engine::combos::Combo {
            name: "heal".into(),
            steps: vec![],
            repeat: 1,
        });
        assert_eq!(
            default_sector_target(SectorTargetKind::Combo, &profile),
            "combo:heal"
        );
        assert!(chord_target_valid(&default_sector(1).target));
    }

    #[test]
    fn position_labels_follow_clockwise_order() {
        assert_eq!(sector_position_label(0, 8), "вверх");
        assert_eq!(sector_position_label(2, 8), "вправо");
        assert_eq!(sector_position_label(2, 4), "вниз");
        assert_eq!(sector_position_label(1, 3), "120°");
    }
}
