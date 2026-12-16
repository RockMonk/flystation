//! Панель «Паттерны вибрации»: глобальная библиотека паттернов (демон)
//! и конструктор шагов «вибрация (сила + длительность) / пауза» с
//! зацикливанием. Паттерн редактируется локально и сохраняется в
//! библиотеку кнопкой «Сохранить»; назначается на кнопку в инспекторе
//! раскладки (блок «Вибрация при нажатии»). Сила — один ползунок
//! (оба мотора), расширенный режим — per-motor.

use crate::number_edit::{NumberEdit, NumberTarget};
use crate::theme;
use crate::widgets::number_field::number_field;
use iced::widget::{button, checkbox, column, container, row, slider, text, text_input};
use iced::{Element, Length};
use input_engine::rumble::{RumblePattern, RumbleStep};

#[derive(Debug, Clone)]
pub enum RumblePatternsMessage {
    Select(usize),
    Add,
    Delete(usize),
    Save,
    /// Превью: проиграть редактируемый паттерн на устройстве (цикл до Стоп).
    Preview,
    StopPreview,
    NameChanged(String),
    AddRumbleStep,
    AddPauseStep,
    DeleteStep(usize),
    MoveStepUp(usize),
    MoveStepDown(usize),
    /// Общая сила шага (оба мотора одинаково).
    StrengthChanged(usize, f32),
    DurationChanged(usize, f32),
    PauseChanged(usize, f32),
    LoopChanged(bool),
    ToggleAdvanced,
    /// Per-motor: индекс мотора 0=left, 1=right, 2=left_trigger, 3=right_trigger.
    MotorChanged(usize, u8, f32),
    NumberEditStarted(NumberTarget),
    NumberTextChanged(String),
    NumberSubmitted,
}

/// Состояние панели одним параметром (без clippy too_many_arguments).
pub struct RumblePatternsViewState<'a> {
    pub library: &'a [RumblePattern],
    pub selected: Option<usize>,
    pub edit: Option<&'a RumblePattern>,
    pub advanced: bool,
    pub error: Option<&'a str>,
    pub has_trigger_rumble: bool,
    pub number_edit: Option<&'a NumberEdit>,
}

fn nf<'a>(
    target: NumberTarget,
    display: String,
    edit: Option<&'a NumberEdit>,
) -> Element<'a, RumblePatternsMessage> {
    number_field(
        target.clone(),
        display,
        edit,
        RumblePatternsMessage::NumberEditStarted(target),
        RumblePatternsMessage::NumberTextChanged,
        RumblePatternsMessage::NumberSubmitted,
    )
}

fn step_summary(step: &RumbleStep) -> String {
    match step {
        RumbleStep::Rumble {
            left,
            right,
            left_trigger,
            right_trigger,
            duration_ms,
        } => format!(
            "вибрация L={left} R={right} LT={left_trigger} RT={right_trigger}, {duration_ms} мс"
        ),
        RumbleStep::Pause { ms } => format!("пауза {ms} мс"),
    }
}

/// Компактное превью последовательности шагов для просмотра библиотеки
/// (без открытия редактора): «▮ 230 60мс → · 45мс → …».
pub fn pattern_preview(p: &RumblePattern) -> String {
    const MAX_SHOWN: usize = 6;
    let mut parts: Vec<String> = Vec::new();
    for step in p.steps.iter().take(MAX_SHOWN) {
        parts.push(match step {
            RumbleStep::Rumble {
                left,
                right,
                duration_ms,
                ..
            } => format!("▮ {} {duration_ms}мс", left.max(right)),
            RumbleStep::Pause { ms } => format!("· {ms}мс"),
        });
    }
    if p.steps.len() > MAX_SHOWN {
        parts.push(format!("… ещё {}", p.steps.len() - MAX_SHOWN));
    }
    if parts.is_empty() {
        "нет шагов".to_string()
    } else {
        parts.join(" → ")
    }
}

pub fn view<'a>(state: RumblePatternsViewState<'a>) -> Element<'a, RumblePatternsMessage> {
    let mut col = column![
        text("Паттерны вибрации").size(16),
        text(
            "Паттерн — последовательность импульсов вибрации и пауз. Назначается \
             поверх любого маппинга кнопки (инспектор раскладки → «Вибрация при \
             нажатии»): например, правый триггер → ЛКМ + отдача. «Зациклить» — \
             повторять пока кнопка зажата (автоматная стрельба). Сила: один ползунок \
             (оба мотора) или расширенно per-motor. Паттерны хранятся в общей библиотеке \
             для всех профилей; «Сохранить» записывает изменения в библиотеку."
        )
        .size(12)
        .style(theme::muted_style),
        button(text("Добавить паттерн").size(13))
            .style(theme::secondary_style)
            .padding([5, 12])
            .on_press(RumblePatternsMessage::Add),
    ]
    .spacing(8);

    if let Some(err) = state.error {
        col = col.push(
            text(format!("библиотека: {err}"))
                .size(12)
                .style(theme::muted_style),
        );
    }
    col = col.push(
        text(format!("Библиотека паттернов ({})", state.library.len()))
            .size(14)
            .style(theme::accent_style),
    );
    if state.library.is_empty() {
        col = col.push(
            text("В библиотеке пока нет паттернов — создайте первый")
                .size(13)
                .style(theme::muted_style),
        );
    }
    for (i, p) in state.library.iter().enumerate() {
        let title = if p.name.trim().is_empty() {
            format!("паттерн {}", i + 1)
        } else {
            p.name.clone()
        };
        col = col.push(
            row![
                button(text(title).size(13))
                    .style(theme::chip_style(state.selected == Some(i)))
                    .padding([4, 12])
                    .on_press(RumblePatternsMessage::Select(i)),
                button(text("Удалить").size(12))
                    .style(theme::danger_style_button)
                    .padding([4, 10])
                    .on_press(RumblePatternsMessage::Delete(i)),
                text(format!(
                    "шагов: {} · {}",
                    p.steps.len(),
                    if p.looped {
                        "цикл"
                    } else {
                        "один раз"
                    }
                ))
                .size(12)
                .style(theme::muted_style),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center)
            .wrap(),
        );
        // Превью последовательности — просмотр содержимого без открытия редактора.
        col = col.push(
            text(pattern_preview(p))
                .size(11)
                .font(theme::MONO)
                .style(theme::muted_style),
        );
    }

    if let Some(p) = state.edit {
        col = col.push(editor(
            p,
            state.advanced,
            state.has_trigger_rumble,
            state.number_edit,
        ));
        let status = match p.validate() {
            Ok(()) => "паттерн валиден — не забудьте «Сохранить»".to_string(),
            Err(e) => format!("ошибка паттерна: {e}"),
        };
        col = col.push(text(status).size(12));
    }
    col.into()
}

fn editor<'a>(
    p: &'a RumblePattern,
    advanced: bool,
    has_trigger_rumble: bool,
    number_edit: Option<&'a NumberEdit>,
) -> Element<'a, RumblePatternsMessage> {
    let mut col = column![
        row![
            text("Имя:").size(13),
            text_input("имя паттерна", &p.name)
                .on_input(RumblePatternsMessage::NameChanged)
                .padding(6)
                .size(13),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center),
        checkbox("Зациклить (повторять пока кнопка зажата)", p.looped)
            .on_toggle(RumblePatternsMessage::LoopChanged)
            .size(13),
    ]
    .spacing(8);

    for (j, step) in p.steps.iter().enumerate() {
        let mut step_col =
            column![text(format!("{}. {}", j + 1, step_summary(step))).size(12)].spacing(4);
        match step {
            RumbleStep::Rumble {
                left,
                right,
                left_trigger,
                right_trigger,
                duration_ms,
            } => {
                let strength = *left.max(right) as f32;
                step_col = step_col.push(
                    row![
                        text(format!("сила: {strength:.0}"))
                            .size(13)
                            .width(Length::Fixed(110.0)),
                        slider(0.0..=255.0, strength, move |v| {
                            RumblePatternsMessage::StrengthChanged(j, v)
                        })
                        .style(theme::slider_style)
                        .step(1.0_f32),
                        nf(
                            NumberTarget::RumblePatternStrength(j),
                            format!("{strength:.0}"),
                            number_edit,
                        ),
                    ]
                    .spacing(8)
                    .align_y(iced::Alignment::Center),
                );
                step_col = step_col.push(
                    row![
                        text(format!("длительность: {duration_ms} мс"))
                            .size(13)
                            .width(Length::Fixed(110.0)),
                        slider(1.0..=1000.0, *duration_ms as f32, move |v| {
                            RumblePatternsMessage::DurationChanged(j, v)
                        })
                        .style(theme::slider_style)
                        .step(10.0_f32),
                        nf(
                            NumberTarget::RumblePatternDuration(j),
                            format!("{duration_ms}"),
                            number_edit,
                        ),
                    ]
                    .spacing(8)
                    .align_y(iced::Alignment::Center),
                );
                if advanced {
                    for (mi, (label, val)) in [
                        ("левый", *left),
                        ("правый", *right),
                        ("LT", *left_trigger),
                        ("RT", *right_trigger),
                    ]
                    .iter()
                    .enumerate()
                    {
                        if mi >= 2 && !has_trigger_rumble {
                            continue;
                        }
                        let mi = mi as u8;
                        step_col = step_col.push(
                            row![
                                text(format!("{label}: {val}"))
                                    .size(12)
                                    .width(Length::Fixed(110.0)),
                                slider(0.0..=255.0, *val as f32, move |v| {
                                    RumblePatternsMessage::MotorChanged(j, mi, v)
                                })
                                .style(theme::slider_style)
                                .step(1.0_f32),
                            ]
                            .spacing(8)
                            .align_y(iced::Alignment::Center),
                        );
                    }
                }
            }
            RumbleStep::Pause { ms } => {
                step_col = step_col.push(
                    row![
                        text(format!("пауза: {ms} мс"))
                            .size(13)
                            .width(Length::Fixed(110.0)),
                        slider(0.0..=1000.0, *ms as f32, move |v| {
                            RumblePatternsMessage::PauseChanged(j, v)
                        })
                        .style(theme::slider_style)
                        .step(10.0_f32),
                        nf(
                            NumberTarget::RumblePatternPause(j),
                            format!("{ms}"),
                            number_edit
                        ),
                    ]
                    .spacing(8)
                    .align_y(iced::Alignment::Center),
                );
            }
        }
        step_col = step_col.push(
            row![
                button(text("Вверх").size(11))
                    .style(theme::secondary_style)
                    .padding([3, 8])
                    .on_press(RumblePatternsMessage::MoveStepUp(j)),
                button(text("Вниз").size(11))
                    .style(theme::secondary_style)
                    .padding([3, 8])
                    .on_press(RumblePatternsMessage::MoveStepDown(j)),
                button(text("Удалить").size(11))
                    .style(theme::danger_style_button)
                    .padding([3, 8])
                    .on_press(RumblePatternsMessage::DeleteStep(j)),
            ]
            .spacing(6),
        );
        col = col.push(container(step_col).padding(8).style(theme::card_style));
    }

    col = col.push(
        row![
            button(text("Добавить вибрацию").size(12))
                .style(theme::secondary_style)
                .padding([4, 10])
                .on_press(RumblePatternsMessage::AddRumbleStep),
            button(text("Добавить паузу").size(12))
                .style(theme::secondary_style)
                .padding([4, 10])
                .on_press(RumblePatternsMessage::AddPauseStep),
            button(
                text(if advanced {
                    "Скрыть per-motor"
                } else {
                    "Расширенно: per-motor"
                })
                .size(12)
            )
            .style(theme::secondary_style)
            .padding([4, 10])
            .on_press(RumblePatternsMessage::ToggleAdvanced),
        ]
        .spacing(6)
        .wrap(),
    );
    col = col.push(
        row![
            button(text("Сохранить в библиотеку").size(13))
                .style(theme::primary_style)
                .padding([5, 14])
                .on_press(RumblePatternsMessage::Save),
            button(text("Прослушать").size(13))
                .style(theme::secondary_style)
                .padding([5, 14])
                .on_press(RumblePatternsMessage::Preview),
            button(text("Стоп").size(13))
                .style(theme::secondary_style)
                .padding([5, 14])
                .on_press(RumblePatternsMessage::StopPreview),
        ]
        .spacing(6)
        .wrap(),
    );
    col.into()
}
