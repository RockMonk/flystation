//! Раздел «Профили» (бывший «Обзор»): живой просмотр геймпада (схема
//! как в маппинге, но только чтение) и библиотека профилей. Состояние
//! сервиса и устройства убрано отсюда — ему место в «Настройках»
//! (диагностика). Фиксированный viewport как в маппинге: список
//! профилей скроллится внутри карточки, пад масштабируется под окно.

use crate::app::Message;
use crate::theme;
use iced::widget::{column, container, row, scrollable, text};
use iced::{Element, Length};

pub fn view<'a>(pad: Element<'a, Message>, profiles: Element<'a, Message>) -> Element<'a, Message> {
    let pad_card = container(
        column![
            text("Геймпад — живой просмотр").size(15),
            text("Нажатия подсвечиваются, назначения видны на бейджах. Редактирование — в разделе «Маппинг».")
                .size(12)
                .style(theme::muted_style),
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
            text("Профили").size(15),
            scrollable(profiles)
                .style(theme::scrollable_style)
                .height(Length::Fill),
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
