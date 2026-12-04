//! Раздел «Профили» (UI 2.0): библиотека профилей карточками,
//! применение через GetNamedProfile + ApplyProfile, дублирование
//! через SaveProfile, удаление с подтверждением, импорт/экспорт.

use crate::theme;
use iced::widget::{button, column, container, row, text, text_input};
use iced::{Element, Length};

#[derive(Debug, Clone)]
pub enum ProfilesMessage {
    Apply(String),
    Duplicate(String),
    Delete(String),
    ConfirmDelete(String),
    CancelDelete,
    NewNameChanged(String),
    CreateNew,
    ExportPathChanged(String),
    Export,
    ImportPathChanged(String),
    Import,
    Refresh,
}

pub fn view<'a>(
    profiles: &'a [String],
    active: Option<&'a str>,
    new_name: &'a str,
    confirm_delete: Option<&'a str>,
    export_path: &'a str,
    import_path: &'a str,
) -> Element<'a, ProfilesMessage> {
    let mut col = column![].spacing(10);
    if profiles.is_empty() {
        col = col.push(
            text("Профилей нет — создайте новый или импортируйте файл")
                .size(13)
                .style(theme::muted_style),
        );
    }
    for name in profiles {
        let is_active = Some(name.as_str()) == active;
        let mut title_row = row![text(name.clone()).size(14)]
            .spacing(8)
            .align_y(iced::Alignment::Center);
        if is_active {
            title_row = title_row.push(text("активный").size(11).style(theme::accent_style));
        }
        let mut actions = row![].spacing(6);
        if !is_active {
            actions = actions.push(
                button(text("Применить").size(13))
                    .style(theme::primary_style)
                    .padding([4, 12])
                    .on_press(ProfilesMessage::Apply(name.clone())),
            );
        }
        actions = actions.push(
            button(text("Дублировать").size(13))
                .style(theme::secondary_style)
                .padding([4, 12])
                .on_press(ProfilesMessage::Duplicate(name.clone())),
        );
        if Some(name.as_str()) == confirm_delete {
            actions = actions.push(
                button(text("Подтвердить удаление").size(13))
                    .style(theme::danger_style_button)
                    .padding([4, 12])
                    .on_press(ProfilesMessage::Delete(name.clone())),
            );
            actions = actions.push(
                button(text("Отмена").size(13))
                    .style(theme::secondary_style)
                    .padding([4, 12])
                    .on_press(ProfilesMessage::CancelDelete),
            );
        } else if !is_active {
            actions = actions.push(
                button(text("Удалить").size(13))
                    .style(theme::danger_style_button)
                    .padding([4, 12])
                    .on_press(ProfilesMessage::ConfirmDelete(name.clone())),
            );
        }
        col = col.push(
            container(
                column![title_row, actions.wrap()]
                    .spacing(8)
                    .width(Length::Fill),
            )
            .style(theme::card_style)
            .padding(12)
            .width(Length::Fill),
        );
    }
    col = col.push(
        button(text("Обновить список").size(13))
            .style(theme::secondary_style)
            .padding([5, 12])
            .on_press(ProfilesMessage::Refresh),
    );

    let io_card = container(
        column![
            text("Новый профиль").size(14),
            row![
                text_input("имя нового профиля", new_name)
                    .on_input(ProfilesMessage::NewNameChanged),
                button(text("Создать").size(13))
                    .style(theme::primary_style)
                    .padding([5, 12])
                    .on_press(ProfilesMessage::CreateNew),
            ]
            .spacing(8),
            text("Экспорт активного профиля").size(14),
            row![
                text_input("/path/to/profile.toml", export_path)
                    .on_input(ProfilesMessage::ExportPathChanged),
                button(text("Экспортировать").size(13))
                    .style(theme::secondary_style)
                    .padding([5, 12])
                    .on_press(ProfilesMessage::Export),
            ]
            .spacing(8),
            text("Импорт профиля").size(14),
            row![
                text_input("/path/to/profile.toml", import_path)
                    .on_input(ProfilesMessage::ImportPathChanged),
                button(text("Импортировать").size(13))
                    .style(theme::secondary_style)
                    .padding([5, 12])
                    .on_press(ProfilesMessage::Import),
            ]
            .spacing(8),
        ]
        .spacing(8),
    )
    .style(theme::card_style)
    .padding(16)
    .width(Length::Fill);
    col = col.push(io_card);
    col.into()
}
