//! "Profiles" section (formerly "Overview"): live gamepad view (the
//! diagram as in mapping, but read-only) and the profile library. Service
//! and device status was moved out of here — it belongs in "Settings"
//! (diagnostics). Fixed viewport as in mapping: the profile list
//! scrolls inside its card, the pad scales to fit the window.

use crate::app::Message;
use crate::theme;
use crate::widgets::help_tip::help_tip;
use iced::widget::{column, container, row, text};
use iced::{Element, Length};

pub fn view<'a>(pad: Element<'a, Message>, profiles: Element<'a, Message>) -> Element<'a, Message> {
    let pad_card = container(
        column![
            row![
                iced::widget::horizontal_space().width(Length::Fill),
                help_tip(crate::i18n::tr("Нажатия подсвечиваются, назначения видны на бейджах. Редактирование — в разделе «Кнопки».", "Presses light up, and assignments are shown on badges. Editing is in the “Buttons” section.")),
            ]
            .width(Length::Fill),
            pad,
        ]
        .spacing(10)
        .align_x(iced::Alignment::Center)
        .height(Length::Fill),
    )
    .style(theme::card_style)
    .padding(14)
    .width(Length::FillPortion(9))
    .height(Length::Fill);

    let profiles_card = container(
        column![
            text(crate::i18n::tr("Профили", "Profiles")).size(15),
            theme::thin_scrollable(profiles).height(Length::Fill),
        ]
        .spacing(10)
        .height(Length::Fill),
    )
    .style(theme::card_style)
    .padding(14)
    .width(Length::FillPortion(10))
    .height(Length::Fill);

    row![pad_card, profiles_card]
        .spacing(12)
        .height(Length::Fill)
        .into()
}
