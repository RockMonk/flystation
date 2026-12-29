//! "Rumble patterns" panel: global pattern library (daemon)
//! and a step constructor of "rumble (strength + duration) / pause"
//! with looping. A pattern is edited locally and saved to the
//! library with the "Save" button; it is assigned to a button in the
//! layout inspector (the "Rumble on press" block). Strength is one slider
//! (both motors), the advanced mode is per-motor.

use crate::number_edit::{NumberEdit, NumberTarget};
use crate::theme;
use crate::widgets::help_tip::help_tip;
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
    /// Preview: play the pattern being edited on the device (loops until Stop).
    Preview,
    StopPreview,
    NameChanged(String),
    /// Optional short description shown in the library list (2026-12-19).
    DescriptionChanged(String),
    AddRumbleStep,
    AddPauseStep,
    DeleteStep(usize),
    MoveStepUp(usize),
    MoveStepDown(usize),
    /// Overall step strength (both motors equally).
    StrengthChanged(usize, f32),
    DurationChanged(usize, f32),
    PauseChanged(usize, f32),
    LoopChanged(bool),
    ToggleAdvanced,
    /// Per-motor: motor index 0=left, 1=right, 2=left_trigger, 3=right_trigger.
    MotorChanged(usize, u8, f32),
    NumberEditStarted(NumberTarget),
    NumberTextChanged(String),
    NumberSubmitted,
}

/// Panel state as a single parameter (avoids clippy too_many_arguments).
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
        } => crate::tr_format!(
            "вибрация L={left} R={right} LT={left_trigger} RT={right_trigger}, {duration_ms} мс",
            "rumble L={left} R={right} LT={left_trigger} RT={right_trigger}, {duration_ms} ms"
        ),
        RumbleStep::Pause { ms } => crate::tr_format!("пауза {ms} мс", "pause {ms} ms"),
    }
}

/// Compact preview of the step sequence for browsing the library
/// (without opening the editor): «▮ 230 60ms → · 45ms → …».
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
            } => crate::tr_format!(
                "▮ {} {duration_ms}мс",
                "▮ {} {duration_ms}ms",
                left.max(right)
            ),
            RumbleStep::Pause { ms } => crate::tr_format!("· {ms}мс", "· {ms}ms"),
        });
    }
    if p.steps.len() > MAX_SHOWN {
        parts.push(crate::tr_format!(
            "… ещё {}",
            "… {} more",
            p.steps.len() - MAX_SHOWN
        ));
    }
    if parts.is_empty() {
        crate::i18n::tr("нет шагов", "no steps").to_string()
    } else {
        parts.join(" → ")
    }
}

pub fn view<'a>(state: RumblePatternsViewState<'a>) -> Element<'a, RumblePatternsMessage> {
    let mut col = column![
        row![
            button(text(crate::i18n::tr("Добавить паттерн", "Add pattern")).size(13))
                .style(theme::secondary_style)
                .padding([5, 12])
                .on_press(RumblePatternsMessage::Add),
            help_tip(crate::i18n::tr("Паттерн — последовательность импульсов вибрации и пауз. Назначается поверх любого маппинга кнопки (инспектор раскладки → «Вибрация при нажатии»): например, правый триггер → ЛКМ + отдача. «Зациклить» — повторять пока кнопка зажата (автоматная стрельба). Сила: один ползунок (оба мотора) или расширенно per-motor. Паттерны хранятся в общей библиотеке для всех профилей; «Сохранить» записывает изменения в библиотеку.", "A pattern is a sequence of rumble pulses and pauses. It is assigned on top of any button mapping (layout inspector → “Rumble on press”): for example, right trigger → left mouse button + recoil. “Loop” repeats while the button is held (automatic fire). Strength: one slider for both motors, or advanced per-motor control. Patterns are stored in a shared library for all profiles; “Save” writes changes to the library.")),
        ]
        .spacing(6)
        .align_y(iced::Alignment::Center),
    ]
    .spacing(8);

    if let Some(err) = state.error {
        col = col.push(
            text(crate::tr_format!("библиотека: {err}", "library: {err}"))
                .size(12)
                .style(theme::muted_style),
        );
    }
    col = col.push(
        text(crate::tr_format!(
            "Библиотека паттернов ({})",
            "Pattern library ({})",
            state.library.len()
        ))
        .size(14)
        .style(theme::accent_style),
    );
    if state.library.is_empty() {
        col = col.push(
            text(crate::i18n::tr(
                "В библиотеке пока нет паттернов — создайте первый",
                "No patterns in the library yet — create the first one",
            ))
            .size(13)
            .style(theme::muted_style),
        );
    }
    for (i, p) in state.library.iter().enumerate() {
        let title = if p.name.trim().is_empty() {
            crate::tr_format!("паттерн {}", "pattern {}", i + 1)
        } else {
            p.name.clone()
        };
        col = col.push(
            row![
                button(text(title).size(13))
                    .style(theme::chip_style(state.selected == Some(i)))
                    .padding([4, 12])
                    .on_press(RumblePatternsMessage::Select(i)),
                button(text(crate::i18n::tr("Удалить", "Delete")).size(12))
                    .style(theme::danger_style_button)
                    .padding([4, 10])
                    .on_press(RumblePatternsMessage::Delete(i)),
                text(crate::tr_format!(
                    "шагов: {} · {}",
                    "steps: {} · {}",
                    p.steps.len(),
                    if p.looped {
                        crate::i18n::tr("цикл", "loop")
                    } else {
                        crate::i18n::tr("один раз", "once")
                    }
                ))
                .size(12)
                .style(theme::muted_style),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center)
            .wrap(),
        );
        // Short description (bundled patterns explain what they feel like).
        if let Some(desc) = p.description.as_deref().filter(|d| !d.trim().is_empty()) {
            col = col.push(text(desc.to_string()).size(12).style(theme::muted_style));
        }
        // Sequence preview — view the contents without opening the editor.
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
            Ok(()) => crate::i18n::tr(
                "паттерн валиден — не забудьте «Сохранить»",
                "pattern is valid — remember to click “Save”",
            )
            .to_string(),
            Err(e) => crate::tr_format!("ошибка паттерна: {e}", "pattern error: {e}"),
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
            text(crate::i18n::tr("Имя:", "Name:")).size(13),
            text_input(crate::i18n::tr("имя паттерна", "pattern name"), &p.name)
                .on_input(RumblePatternsMessage::NameChanged)
                .padding(6)
                .size(13),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center),
        row![
            text(crate::i18n::tr("Описание:", "Description:")).size(13),
            text_input(
                crate::i18n::tr(
                    "короткое описание (необязательно)",
                    "short description (optional)"
                ),
                p.description.as_deref().unwrap_or(""),
            )
            .on_input(RumblePatternsMessage::DescriptionChanged)
            .padding(6)
            .size(13),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center),
        checkbox(
            crate::i18n::tr(
                "Зациклить (повторять пока кнопка зажата)",
                "Loop (repeat while the button is held)"
            ),
            p.looped
        )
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
                        text(crate::tr_format!(
                            "сила: {strength:.0}",
                            "strength: {strength:.0}"
                        ))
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
                        text(crate::tr_format!(
                            "длительность: {duration_ms} мс",
                            "duration: {duration_ms} ms"
                        ))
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
                        (crate::i18n::tr("левый", "left"), *left),
                        (crate::i18n::tr("правый", "right"), *right),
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
                        text(crate::tr_format!("пауза: {ms} мс", "pause: {ms} ms"))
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
                button(text(crate::i18n::tr("Вверх", "Up")).size(11))
                    .style(theme::secondary_style)
                    .padding([3, 8])
                    .on_press(RumblePatternsMessage::MoveStepUp(j)),
                button(text(crate::i18n::tr("Вниз", "Down")).size(11))
                    .style(theme::secondary_style)
                    .padding([3, 8])
                    .on_press(RumblePatternsMessage::MoveStepDown(j)),
                button(text(crate::i18n::tr("Удалить", "Delete")).size(11))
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
            button(text(crate::i18n::tr("Добавить вибрацию", "Add rumble")).size(12))
                .style(theme::secondary_style)
                .padding([4, 10])
                .on_press(RumblePatternsMessage::AddRumbleStep),
            button(text(crate::i18n::tr("Добавить паузу", "Add pause")).size(12))
                .style(theme::secondary_style)
                .padding([4, 10])
                .on_press(RumblePatternsMessage::AddPauseStep),
            button(
                text(if advanced {
                    crate::i18n::tr("Скрыть per-motor", "Hide per-motor")
                } else {
                    crate::i18n::tr("Расширенно: per-motor", "Advanced: per-motor")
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
            button(text(crate::i18n::tr("Сохранить в библиотеку", "Save to library")).size(13))
                .style(theme::primary_style)
                .padding([5, 14])
                .on_press(RumblePatternsMessage::Save),
            button(text(crate::i18n::tr("Прослушать", "Preview")).size(13))
                .style(theme::secondary_style)
                .padding([5, 14])
                .on_press(RumblePatternsMessage::Preview),
            button(text(crate::i18n::tr("Стоп", "Stop")).size(13))
                .style(theme::secondary_style)
                .padding([5, 14])
                .on_press(RumblePatternsMessage::StopPreview),
        ]
        .spacing(6)
        .wrap(),
    );
    col.into()
}
