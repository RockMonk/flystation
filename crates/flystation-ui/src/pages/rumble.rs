//! Панель «Виброотклик» в маппинге: настройка силы моторов и
//! проверка вибрации на живом геймпаде через сервис
//! (Request::Rumble → pending_rumble → RumbleMixer в сессии).
//! Общий уровень пишется в профиль (rumble_level) и масштабирует
//! игровую FF и комбо в микшере демона; сила моторов и длительность —
//! только для проверки, тест применяет уровень черновика сразу.

use crate::number_edit::{NumberEdit, NumberTarget};
use crate::theme;
use crate::widgets::number_field::number_field;
use iced::widget::{button, column, row, slider, text};
use iced::{Element, Length};

#[derive(Debug, Clone)]
pub enum RumbleMessage {
    LeftChanged(f32),
    RightChanged(f32),
    LeftTriggerChanged(f32),
    RightTriggerChanged(f32),
    DurationChanged(f32),
    LevelChanged(f32),
    Test,
    Stop,
    /// Ручной ввод числа: клик по числу открывает поле, Enter применяет.
    NumberEditStarted(NumberTarget),
    NumberTextChanged(String),
    NumberSubmitted,
}

/// Состояние панели для `view`: одним параметром вместо семи,
/// чтобы не ловить clippy `too_many_arguments`.
pub struct RumbleViewState<'a> {
    pub left: f32,
    pub right: f32,
    pub left_trigger: f32,
    pub right_trigger: f32,
    pub duration_ms: f32,
    /// Общий уровень вибрации профиля, 0..=100 %.
    pub level: f32,
    pub xinput: bool,
    pub switch_pro: bool,
    /// Есть ли на входной модели отдельные моторы триггеров
    /// (у Apex 4 / Vader 3 Pro их нет — ползунки LT/RT скрываем).
    pub has_trigger_rumble: bool,
    pub number_edit: Option<&'a NumberEdit>,
}

/// Число-кнопка ручного ввода для сообщений этой страницы.
fn nf<'a>(
    target: NumberTarget,
    display: String,
    edit: Option<&'a NumberEdit>,
) -> Element<'a, RumbleMessage> {
    number_field(
        target.clone(),
        display,
        edit,
        RumbleMessage::NumberEditStarted(target),
        RumbleMessage::NumberTextChanged,
        RumbleMessage::NumberSubmitted,
    )
}

fn motor_row<'a>(
    label: &str,
    value: f32,
    target: NumberTarget,
    edit: Option<&'a NumberEdit>,
    on_change: fn(f32) -> RumbleMessage,
) -> Element<'a, RumbleMessage> {
    row![
        text(format!("{label}: {value:.0}"))
            .size(13)
            .width(Length::Fixed(200.0)),
        slider(0.0..=255.0, value, on_change)
            .style(theme::slider_style)
            .step(1.0_f32),
        nf(target, format!("{value:.0}"), edit),
    ]
    .spacing(8)
    .align_y(iced::Alignment::Center)
    .into()
}

pub fn view<'a>(state: RumbleViewState<'a>) -> Element<'a, RumbleMessage> {
    let RumbleViewState {
        left,
        right,
        left_trigger,
        right_trigger,
        duration_ms,
        level,
        xinput,
        switch_pro,
        has_trigger_rumble,
        number_edit,
    } = state;
    let mut col = column![text("Виброотклик").size(15)].spacing(10);
    col = col.push(
        text("Общий уровень сохраняется в профиль и масштабирует всю игровую вибрацию после «Применить». Сила моторов и длительность — только для проверки: тест сразу учитывает положение ползунка уровня.")
            .size(12)
            .style(theme::muted_style),
    );
    col = col.push(
        row![
            text(format!("Общий уровень вибрации: {level:.0} %"))
                .size(13)
                .width(Length::Fixed(200.0)),
            slider(0.0..=100.0, level, RumbleMessage::LevelChanged)
                .style(theme::slider_style)
                .step(1.0_f32),
            nf(
                NumberTarget::RumbleLevel,
                format!("{level:.0}"),
                number_edit
            ),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center),
    );
    col = col.push(motor_row(
        "Левый мотор (сильный)",
        left,
        NumberTarget::RumbleLeft,
        number_edit,
        RumbleMessage::LeftChanged,
    ));
    col = col.push(motor_row(
        "Правый мотор (слабый)",
        right,
        NumberTarget::RumbleRight,
        number_edit,
        RumbleMessage::RightChanged,
    ));
    // В XInput отдельных моторов триггеров нет: LT идёт в левый мотор,
    // RT — в правый, подписываем это прямо на ползунках (P1).
    let lt_label: &str = if xinput || switch_pro {
        "Левый триггер LT → левый мотор"
    } else {
        "Левый триггер LT"
    };
    let rt_label: &str = if xinput || switch_pro {
        "Правый триггер RT → правый мотор"
    } else {
        "Правый триггер RT"
    };
    // В XInput/Switch Pro отдельных моторов триггеров нет, но LT/RT при
    // проверке добавляются к основным моторам — ползунки оставляем.
    // У Apex 4 / Vader 3 Pro каналов триггеров нет вовсе (демон обнуляет
    // их в V1-команде), поэтому ползунки скрываем и поясняем текстом.
    let show_triggers = has_trigger_rumble || xinput || switch_pro;
    if show_triggers {
        col = col.push(motor_row(
            lt_label,
            left_trigger,
            NumberTarget::RumbleLeftTrigger,
            number_edit,
            RumbleMessage::LeftTriggerChanged,
        ));
        col = col.push(motor_row(
            rt_label,
            right_trigger,
            NumberTarget::RumbleRightTrigger,
            number_edit,
            RumbleMessage::RightTriggerChanged,
        ));
    } else {
        col = col.push(
            text("У этой модели нет отдельных моторов вибрации триггеров: проверка LT/RT недоступна, доступна только вибрация ручек геймпада.")
                .size(12)
                .style(theme::muted_style),
        );
    }
    if xinput {
        col = col.push(
            text("У XInput-геймпадов отдельных моторов триггеров нет: LT добавляется к левому мотору, RT — к правому, поэтому проверка триггеров ощущается в ручках геймпада.")
                .size(12)
                .style(theme::muted_style),
        );
    }
    if switch_pro {
        col = col.push(
            text("У Switch Pro Controller HD-вибрация идёт на два актуатора в ручках: LT добавляется к левому, RT — к правому, отдельных моторов триггеров нет.")
                .size(12)
                .style(theme::muted_style),
        );
    }
    col = col.push(
        row![
            text(format!("Длительность: {duration_ms:.0} мс"))
                .size(13)
                .width(Length::Fixed(200.0)),
            slider(100.0..=5000.0, duration_ms, RumbleMessage::DurationChanged)
                .style(theme::slider_style)
                .step(50.0_f32),
            nf(
                NumberTarget::RumbleDuration,
                format!("{duration_ms:.0}"),
                number_edit,
            ),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center),
    );
    col = col.push(
        row![
            button(text("Проверить вибрацию").size(13))
                .style(theme::primary_style)
                .padding([6, 14])
                .on_press(RumbleMessage::Test),
            button(text("Стоп").size(13))
                .style(theme::secondary_style)
                .padding([6, 14])
                .on_press(RumbleMessage::Stop),
        ]
        .spacing(8)
        .wrap(),
    );
    col.into()
}
