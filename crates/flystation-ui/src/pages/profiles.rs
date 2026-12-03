//! Страница «Профили» (этап 6.2): список профилей из ListProfiles, применение через GetNamedProfile + ApplyProfile, дублирование через SaveProfile, удаление через DeleteProfile, импорт/экспорт файлом.

use iced::widget::{button, column, row, text, text_input};
use iced::Element;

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
    let mut col = column![text("Профили").size(20)].spacing(8);
    if profiles.is_empty() {
        col = col.push(text("профилей нет — создайте новый или импортируйте файл"));
    }
    for name in profiles {
        let label = if Some(name.as_str()) == active {
            format!("{name} (активный)")
        } else {
            name.clone()
        };
        let mut r = row![text(label)].spacing(8);
        if Some(name.as_str()) != active {
            r = r.push(button("Применить").on_press(ProfilesMessage::Apply(name.clone())));
        }
        r = r.push(button("Дублировать").on_press(ProfilesMessage::Duplicate(name.clone())));
        if Some(name.as_str()) == confirm_delete {
            r = r.push(
                button("Подтвердить удаление").on_press(ProfilesMessage::Delete(name.clone())),
            );
            r = r.push(button("Отмена").on_press(ProfilesMessage::CancelDelete));
        } else if Some(name.as_str()) != active {
            r = r.push(button("Удалить").on_press(ProfilesMessage::ConfirmDelete(name.clone())));
        }
        col = col.push(r);
    }
    col = col.push(text("Новый профиль").size(16));
    col = col.push(
        row![
            text_input("имя нового профиля", new_name).on_input(ProfilesMessage::NewNameChanged),
            button("Создать").on_press(ProfilesMessage::CreateNew)
        ]
        .spacing(8),
    );
    col = col.push(text("Экспорт активного профиля").size(16));
    col = col.push(
        row![
            text_input("/path/to/profile.toml", export_path)
                .on_input(ProfilesMessage::ExportPathChanged),
            button("Экспортировать").on_press(ProfilesMessage::Export)
        ]
        .spacing(8),
    );
    col = col.push(text("Импорт профиля").size(16));
    col = col.push(
        row![
            text_input("/path/to/profile.toml", import_path)
                .on_input(ProfilesMessage::ImportPathChanged),
            button("Импортировать").on_press(ProfilesMessage::Import)
        ]
        .spacing(8),
    );
    col = col.push(button("Обновить список").on_press(ProfilesMessage::Refresh));
    col.into()
}
