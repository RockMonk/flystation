//! "Profiles" section (UI 2.0): profile library as cards,
//! applying via GetNamedProfile + ApplyProfile, duplication
//! via SaveProfile, deletion with confirmation, import/export.
//!
//! A profile applies only to its own gamepad type: the list shows
//! the device label, foreign profiles can be viewed
//! (the "View" button switches the pad diagram to that profile,
//! "Apply" is hidden) or re-bound to the connected device
//! ("Привязать к подключённому" in the preview, 2026-12-20).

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
    /// Load the previewed foreign profile into the draft re-bound to the
    /// connected device (user request 2026-12-20).
    RetargetPreview,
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
    /// Active profile file stem (unambiguous). When present, the active row is
    /// matched by stem only — profile names can collide between files.
    pub active_stem: Option<&'a str>,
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
        active_stem,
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
            text(crate::i18n::tr(
                "Профилей нет — создайте новый или импортируйте файл",
                "No profiles — create a new one or import a file",
            ))
            .size(13)
            .style(theme::muted_style),
        );
    }
    for summary in profiles {
        let stem = summary.stem.clone();
        // Match the active row by file stem when the daemon reports it (names
        // can collide); fall back to name only for an old daemon without stem.
        let is_active = match active_stem {
            Some(as_) => summary.stem == as_,
            None => Some(summary.name.as_str()) == active,
        };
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
            title_row = title_row.push(
                text(crate::i18n::tr("активный", "active"))
                    .size(11)
                    .style(theme::accent_style),
            );
        }
        if is_preview {
            title_row = title_row.push(
                text(crate::i18n::tr("просмотр", "preview"))
                    .size(11)
                    .style(theme::accent_style),
            );
        }
        if !compatible {
            title_row = title_row.push(
                text(crate::i18n::tr("только просмотр", "preview only"))
                    .size(11)
                    .style(theme::muted_style),
            );
        }
        let mut actions = row![].spacing(6);
        if !is_active && compatible {
            actions = actions.push(
                button(text(crate::i18n::tr("Применить", "Apply")).size(13))
                    .style(theme::primary_style)
                    .padding([4, 12])
                    .on_press(ProfilesMessage::Apply(stem.clone())),
            );
        }
        if is_preview {
            actions = actions.push(
                button(text(crate::i18n::tr("Назад", "Back")).size(13))
                    .style(theme::secondary_style)
                    .padding([4, 12])
                    .on_press(ProfilesMessage::ClosePreview),
            );
        } else {
            actions = actions.push(
                button(text(crate::i18n::tr("Просмотреть", "Preview")).size(13))
                    .style(theme::secondary_style)
                    .padding([4, 12])
                    .on_press(ProfilesMessage::View(stem.clone())),
            );
        }
        actions = actions.push(
            button(text(crate::i18n::tr("Дублировать", "Duplicate")).size(13))
                .style(theme::secondary_style)
                .padding([4, 12])
                .on_press(ProfilesMessage::Duplicate(stem.clone())),
        );
        if Some(stem.as_str()) == confirm_delete {
            actions = actions.push(
                button(text(crate::i18n::tr("Подтвердить удаление", "Confirm deletion")).size(13))
                    .style(theme::danger_style_button)
                    .padding([4, 12])
                    .on_press(ProfilesMessage::Delete(stem.clone())),
            );
            actions = actions.push(
                button(text(crate::i18n::tr("Отмена", "Cancel")).size(13))
                    .style(theme::secondary_style)
                    .padding([4, 12])
                    .on_press(ProfilesMessage::CancelDelete),
            );
        } else if !is_active {
            actions = actions.push(
                button(text(crate::i18n::tr("Удалить", "Delete")).size(13))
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
        button(text(crate::i18n::tr("Обновить список", "Refresh list")).size(13))
            .style(theme::secondary_style)
            .padding([5, 12])
            .on_press(ProfilesMessage::Refresh),
    );

    let io_card = container(
        column![
            text(crate::i18n::tr("Новый профиль", "New profile")).size(14),
            row![
                text_input(
                    crate::i18n::tr("имя нового профиля", "new profile name"),
                    new_name
                )
                .style(theme::text_input_style)
                .on_input(ProfilesMessage::NewNameChanged),
                button(text(crate::i18n::tr("Создать", "Create")).size(13))
                    .style(theme::primary_style)
                    .padding([5, 12])
                    .on_press(ProfilesMessage::CreateNew),
            ]
            .spacing(8),
            text(crate::i18n::tr(
                "Экспорт активного профиля",
                "Export active profile"
            ))
            .size(14),
            row![
                text_input("/path/to/profile.toml", export_path)
                    .style(theme::text_input_style)
                    .on_input(ProfilesMessage::ExportPathChanged),
                button(text(crate::i18n::tr("Экспортировать", "Export")).size(13))
                    .style(theme::secondary_style)
                    .padding([5, 12])
                    .on_press(ProfilesMessage::Export),
            ]
            .spacing(8),
            text(crate::i18n::tr("Импорт профиля", "Import profile")).size(14),
            row![
                text_input("/path/to/profile.toml", import_path)
                    .style(theme::text_input_style)
                    .on_input(ProfilesMessage::ImportPathChanged),
                button(text(crate::i18n::tr("Импортировать", "Import")).size(13))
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
