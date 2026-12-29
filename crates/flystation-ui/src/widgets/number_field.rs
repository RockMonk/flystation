//! Number button next to a slider: clicking opens an input field,
//! Enter applies. Shared widget for all pages; the messages
//! NumberEditStarted/NumberTextChanged/NumberSubmitted exist in each
//! page's enum and are routed in app.rs to the shared state.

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
        Some(e) if e.target == target => text_input(crate::i18n::tr("число", "number"), &e.text)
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
