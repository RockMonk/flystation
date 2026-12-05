//! Раздел «Обзор» (UI 2.0): живой просмотр геймпада (схема как в
//! маппинге, но только чтение) и библиотека профилей — отдельная
//! вкладка «Профили» упразднена. Состояние сервиса и устройства —
//! компактной карточкой сверху.

use crate::app::Message;
use crate::theme;
use flystation_ipc::{DaemonStatus, DeviceInfo};
use iced::widget::{button, column, container, row, text};
use iced::{Element, Length};

pub fn view<'a>(
    status: Option<&'a DaemonStatus>,
    error: Option<&'a str>,
    profile_name: Option<&'a str>,
    device_info: Option<&'a DeviceInfo>,
    pad: Element<'a, Message>,
    profiles: Element<'a, Message>,
) -> Element<'a, Message> {
    let status_line = match status {
        Some(s) => format!(
            "сервис работает · pid {} · uptime {} с · {}",
            s.pid,
            s.uptime_ms / 1000,
            if s.device_connected {
                "устройство подключено"
            } else {
                "устройство не подключено"
            }
        ),
        None => format!(
            "сервис недоступен: {}",
            error.unwrap_or("нет ответа — запустите сервис кнопкой внизу сайдбара")
        ),
    };
    let device_line = match device_info {
        Some(i) => format!(
            "Vader 4 Pro · прошивка 0x{:04X} · батарея: код {}",
            i.firmware, i.battery
        ),
        None => "информация об устройстве недоступна".to_string(),
    };
    let status_card = container(
        column![
            text("Сервис и устройство").size(15),
            text(status_line).size(13),
            text(device_line).size(13).style(theme::muted_style),
            text(format!(
                "активный профиль: {}",
                profile_name.unwrap_or("не применён (passthrough)")
            ))
            .size(13),
            button(text("Обновить").size(13))
                .style(theme::secondary_style)
                .padding([5, 12])
                .on_press(Message::Refresh),
        ]
        .spacing(6),
    )
    .style(theme::card_style)
    .padding(16)
    .width(Length::Fill);

    let pad_card = container(
        column![
            text("Геймпад — живой просмотр").size(15),
            text("Нажатия подсвечиваются, назначения видны на бейджах. Редактирование — в разделе «Маппинг».")
                .size(12)
                .style(theme::muted_style),
            pad,
        ]
        .spacing(10)
        .align_x(iced::Alignment::Center),
    )
    .style(theme::card_style)
    .padding(14)
    .width(Length::FillPortion(5));

    let profiles_card = container(
        column![text("Профили").size(15), profiles]
            .spacing(10)
            .width(Length::Fill),
    )
    .style(theme::card_style)
    .padding(14)
    .width(Length::FillPortion(4));

    column![
        status_card,
        row![pad_card, profiles_card]
            .spacing(12)
            .width(Length::Fill),
    ]
    .spacing(12)
    .into()
}
