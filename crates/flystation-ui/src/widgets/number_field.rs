//! Число-кнопка рядом со слайдером: клик открывает поле ввода,
//! Enter применяет. Общий виджет для всех страниц; сообщения
//! NumberEditStarted/NumberTextChanged/NumberSubmitted есть в enum
//! каждой страницы и маршрутизируются в app.rs к общему состоянию.

use crate::number_edit::{self, NumberEdit, NumberTarget};
use crate::theme;
use iced::widget::{button, text, text_input};
use iced::{Element, Length};

pub fn number_field<'a, M: Clone + 'a>(
    target: NumberTarget,
    display: String,
    edit: Option<&'a NumberEdit>,
    start: M,
    change: fn(String) -> M,
    submit: M,
) -> Element<'a, M> {
    match edit {
        Some(e) if e.target == target => text_input("число", &e.text)
            .style(theme::text_input_style)
            .id(number_edit::input_id(&target))
            .on_input(change)
            .on_submit(submit)
            .width(Length::Fixed(90.0))
            .into(),
        _ => button(text(display).size(13))
            .style(theme::secondary_style)
            .padding([4, 10])
            .on_press(start)
            .into(),
    }
}
