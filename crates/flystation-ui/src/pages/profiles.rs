//! Раздел «Профили» (UI 2.0): библиотека профилей карточками,
//! применение через GetNamedProfile + ApplyProfile, дублирование
//! через SaveProfile, удаление с подтверждением, импорт/экспорт.
//!
//! Профиль применяется только к своему типу геймпада: в списке
//! показана подпись устройства, чужие профили можно только
//! просмотреть (кнопка «Просмотреть» — схема пада переключается
//! на этот профиль, «Применить» скрыта).

use crate::theme;
use flystation_ipc::ProfileSummary;
use iced::widget::{button, column, container, row, text, text_input};
use iced::{Element, Length};
use input_engine::profile::{device_label, profile_matches_connected};

#[derive(Debug, Clone)]
pub enum ProfilesMessage {
    Apply(String),
    View(String),
    ClosePreview,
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

pub struct ProfilesView<'a> {
    pub profiles: &'a [ProfileSummary],
    pub active: Option<&'a str>,
    pub connected_kind: &'a str,
    pub preview_stem: Option<&'a str>,
    pub new_name: &'a str,
    pub confirm_delete: Option<&'a str>,
    pub export_path: &'a str,
    pub import_path: &'a str,
}

pub fn view<'a>(params: ProfilesView<'a>) -> Element<'a, ProfilesMessage> {
    let ProfilesView {
        profiles,
        active,
        connected_kind,
        preview_stem,
        new_name,
        confirm_delete,
        export_path,
        import_path,
    } = params;
    let mut col = column![].spacing(10);
    if profiles.is_empty() {
        col = col.push(
            text("Профилей нет — создайте новый или импортируйте файл")
                .size(13)
                .style(theme::muted_style),
        );
    }
    for summary in profiles {
        let stem = summary.stem.clone();
        let is_active =
            Some(summary.stem.as_str()) == active || Some(summary.name.as_str()) == active;
        let is_preview = Some(summary.stem.as_str()) == preview_stem;
        let compatible = profile_matches_connected(&summary.device, connected_kind);
        let mut title_row = row![
            text(summary.name.clone()).size(14),
            text(device_label(&summary.device))
                .size(11)
                .style(theme::muted_style),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center);
        if is_active {
            title_row = title_row.push(text("активный").size(11).style(theme::accent_style));
        }
        if is_preview {
            title_row = title_row.push(text("просмотр").size(11).style(theme::accent_style));
        }
        if !compatible {
            title_row = title_row.push(text("только просмотр").size(11).style(theme::muted_style));
        }
        let mut actions = row![].spacing(6);
        if !is_active && compatible {
            actions = actions.push(
                button(text("Применить").size(13))
                    .style(theme::primary_style)
                    .padding([4, 12])
                    .on_press(ProfilesMessage::Apply(stem.clone())),
            );
        }
        if is_preview {
            actions = actions.push(
                button(text("Назад").size(13))
                    .style(theme::secondary_style)
                    .padding([4, 12])
                    .on_press(ProfilesMessage::ClosePreview),
            );
        } else {
            actions = actions.push(
                button(text("Просмотреть").size(13))
                    .style(theme::secondary_style)
                    .padding([4, 12])
                    .on_press(ProfilesMessage::View(stem.clone())),
            );
        }
        actions = actions.push(
            button(text("Дублировать").size(13))
                .style(theme::secondary_style)
                .padding([4, 12])
                .on_press(ProfilesMessage::Duplicate(stem.clone())),
        );
        if Some(stem.as_str()) == confirm_delete {
            actions = actions.push(
                button(text("Подтвердить удаление").size(13))
                    .style(theme::danger_style_button)
                    .padding([4, 12])
                    .on_press(ProfilesMessage::Delete(stem.clone())),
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
                    .on_press(ProfilesMessage::ConfirmDelete(stem.clone())),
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
                    .style(theme::text_input_style)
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
                    .style(theme::text_input_style)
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
                    .style(theme::text_input_style)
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
