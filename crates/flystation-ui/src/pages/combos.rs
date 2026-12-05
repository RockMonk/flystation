//! Панель «Макросы» в маппинге (UI 2.0): запись макросов с геймпада
//! (кнопка «Записать макрос» → «Остановить запись») и редактор
//! комбо/макросов движка поверх `ProfileDraft`. Шаги — press/release
//! кнопки, клавиши и мыши, pause, rumble и break; repeat 0 — бесконечно.
//! Правки применяет app.rs через черновик профиля.

use crate::pages::layout::{options_with_current, short_button_name, MOUSE_BUTTONS};
use crate::theme;
use iced::widget::{button, column, pick_list, row, slider, text, text_input};
use iced::Element;
use input_engine::combos::{Combo, ComboStep};
use input_engine::engine::ALL_BUTTONS;
use input_engine::profile::Profile;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepKindChoice {
    PressButton,
    ReleaseButton,
    PressKey,
    ReleaseKey,
    PressMouse,
    ReleaseMouse,
    Pause,
    Rumble,
    Break,
}

#[derive(Debug, Clone)]
pub enum CombosMessage {
    Select(usize),
    AddCombo,
    StartRecording,
    StopRecording,
    CancelRecording,
    Delete(usize),
    NameChanged(usize, String),
    RepeatChanged(usize, u32),
    AddStep(usize, StepKindChoice),
    DeleteStep(usize, usize),
    MoveStepUp(usize, usize),
    MoveStepDown(usize, usize),
    StepTargetChanged(usize, usize, String),
    StepNumberChanged(usize, usize, u64),
    /// Запись первой нажатой клавиши в шаг PressKey/ReleaseKey.
    CaptureKey(usize, usize),
    KeyCaptured(String),
    CancelKeyCapture,
    /// Ручной ввод числа (повторы/пауза/вибрация): клик по числу
    /// открывает поле, Enter применяет.
    NumberEditStarted(NumberTarget),
    NumberTextChanged(String),
    NumberSubmitted,
}

/// Какое число редактируется вручную.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NumberTarget {
    Repeat(usize),
    Step(usize, usize),
}

/// Буфер ручного ввода числа (пустой до первого символа).
#[derive(Debug, Clone)]
pub struct NumberEdit {
    pub target: NumberTarget,
    pub text: String,
}

pub fn number_input_id(target: &NumberTarget) -> iced::widget::text_input::Id {
    match target {
        NumberTarget::Repeat(i) => iced::widget::text_input::Id::new(format!("combo-repeat-{i}")),
        NumberTarget::Step(i, j) => {
            iced::widget::text_input::Id::new(format!("combo-step-{i}-{j}"))
        }
    }
}

/// Число как кнопка: клик открывает поле ввода (Enter применяет).
fn number_field<'a>(
    target: NumberTarget,
    value: u64,
    edit: Option<&'a NumberEdit>,
) -> Element<'a, CombosMessage> {
    match edit {
        Some(e) if e.target == target => text_input("число", &e.text)
            .id(number_input_id(&target))
            .on_input(CombosMessage::NumberTextChanged)
            .on_submit(CombosMessage::NumberSubmitted)
            .width(iced::Length::Fixed(90.0))
            .into(),
        _ => button(text(value.to_string()).size(13))
            .style(theme::secondary_style)
            .padding([4, 10])
            .on_press(CombosMessage::NumberEditStarted(target))
            .into(),
    }
}

/// Шаг по умолчанию для кнопки «добавить шаг»: значения валидны по
/// `Combo::validate` (кнопка A, KEY_R, BTN_LEFT, пауза 100 мс,
/// rumble 200 мс).
pub fn default_step(kind: StepKindChoice) -> ComboStep {
    match kind {
        StepKindChoice::PressButton => ComboStep::PressButton { code: "A".into() },
        StepKindChoice::ReleaseButton => ComboStep::ReleaseButton { code: "A".into() },
        StepKindChoice::PressKey => ComboStep::PressKey {
            code: "KEY_R".into(),
        },
        StepKindChoice::ReleaseKey => ComboStep::ReleaseKey {
            code: "KEY_R".into(),
        },
        StepKindChoice::PressMouse => ComboStep::PressMouse {
            button: "BTN_LEFT".into(),
        },
        StepKindChoice::ReleaseMouse => ComboStep::ReleaseMouse {
            button: "BTN_LEFT".into(),
        },
        StepKindChoice::Pause => ComboStep::Pause { ms: 100 },
        StepKindChoice::Rumble => ComboStep::Rumble {
            left: 255,
            right: 255,
            left_trigger: 0,
            right_trigger: 0,
            duration_ms: 200,
        },
        StepKindChoice::Break => ComboStep::Break,
    }
}

/// Короткое описание шага для списка.
pub fn step_summary(step: &ComboStep) -> String {
    match step {
        ComboStep::PressButton { code } => format!("нажать кнопку {code}"),
        ComboStep::ReleaseButton { code } => format!("отпустить кнопку {code}"),
        ComboStep::PressKey { code } => format!("нажать клавишу {code}"),
        ComboStep::ReleaseKey { code } => format!("отпустить клавишу {code}"),
        ComboStep::PressMouse { button } => format!("нажать мышь {button}"),
        ComboStep::ReleaseMouse { button } => format!("отпустить мышь {button}"),
        ComboStep::Pause { ms } => format!("пауза {ms} мс"),
        ComboStep::Rumble {
            left,
            right,
            left_trigger,
            right_trigger,
            duration_ms,
        } => format!(
            "вибрация L={left} R={right} LT={left_trigger} RT={right_trigger}, {duration_ms} мс"
        ),
        ComboStep::Break => "стоп (break)".to_string(),
    }
}

/// Редактируемая строка шага: код кнопки/клавиши/кнопки мыши.
pub fn step_target(step: &ComboStep) -> Option<&str> {
    match step {
        ComboStep::PressButton { code } | ComboStep::ReleaseButton { code } => Some(code),
        ComboStep::PressKey { code } | ComboStep::ReleaseKey { code } => Some(code),
        ComboStep::PressMouse { button } | ComboStep::ReleaseMouse { button } => Some(button),
        ComboStep::Pause { .. } | ComboStep::Rumble { .. } | ComboStep::Break => None,
    }
}

/// Редактируемое число шага: пауза или длительность rumble (мс).
/// Диапазоны по валидации движка применяет app.rs: pause ≤ 60000,
/// rumble ≤ 10000.
pub fn step_number(step: &ComboStep) -> Option<u64> {
    match step {
        ComboStep::Pause { ms } => Some(*ms),
        ComboStep::Rumble { duration_ms, .. } => Some(*duration_ms),
        _ => None,
    }
}

/// Состояние записи макроса для панели (строится в app.rs из
/// MacroRecording; view не читает часы сам).
pub struct RecordingView {
    pub finishing: bool,
    pub elapsed_ms: u64,
    pub event_count: usize,
    pub recent: Vec<String>,
}

/// Блок рекордера: «Записать макрос» → «Остановить запись» + Отмена,
/// счётчик событий и последние нажатия. Все фрагменты — owned/static,
/// поэтому элемент не заимствует состояние записи ('static).
fn recorder_block(recording: Option<&RecordingView>) -> Element<'static, CombosMessage> {
    match recording {
        None => button(text("Записать макрос").size(13))
            .style(theme::primary_style)
            .padding([6, 14])
            .on_press(CombosMessage::StartRecording)
            .into(),
        Some(rec) if rec.finishing => text("завершение записи…")
            .size(13)
            .style(theme::muted_style)
            .into(),
        Some(rec) => {
            let mut col = column![
                row![
                    button(text("Остановить запись").size(13))
                        .style(theme::danger_style_button)
                        .padding([6, 14])
                        .on_press(CombosMessage::StopRecording),
                    button(text("Отмена").size(13))
                        .style(theme::secondary_style)
                        .padding([6, 12])
                        .on_press(CombosMessage::CancelRecording),
                ]
                .spacing(8),
                text(format!(
                    "запись… {:.1} с · событий: {}",
                    rec.elapsed_ms as f64 / 1000.0,
                    rec.event_count
                ))
                .size(13),
                text(
                    "Нажимайте кнопки геймпада — вывод в систему временно \
                     заглушён. Остановите запись, чтобы получить макрос."
                )
                .size(12)
                .style(theme::muted_style),
            ]
            .spacing(6);
            for line in &rec.recent {
                col = col.push(text(line.clone()).size(12).style(theme::muted_style));
            }
            col.into()
        }
    }
}

pub fn view<'a>(
    profile: &'a Profile,
    selected: Option<usize>,
    recording: Option<&RecordingView>,
    key_capture: Option<(usize, usize)>,
    number_edit: Option<&'a NumberEdit>,
) -> Element<'a, CombosMessage> {
    let mut col = column![
        text("Макросы").size(16),
        recorder_block(recording),
        text(
            "Макрос (комбо движка) запускается кнопкой геймпада: запишите его \
             с геймпада или соберите вручную, затем на схеме выберите кнопку → \
             действие «Макрос (комбо)» → «Применить» в шапке. Шаги идут сверху \
             вниз; нажатие и отпускание добавляйте парой. Клавиши в шагах \
             записываются кнопкой «Записать клавишу». Числа (повторы, паузы) \
             можно вбить вручную: кликните по числу, введите и нажмите Enter. \
             Повторов 0 — бесконечно, break прерывает повтор."
        )
        .size(12)
        .style(theme::muted_style),
        button(text("Добавить вручную").size(13))
            .style(theme::secondary_style)
            .padding([5, 12])
            .on_press(CombosMessage::AddCombo),
    ]
    .spacing(8);
    if profile.combos.is_empty() {
        col = col.push(
            text("В профиле пока нет макросов — запишите с геймпада или создайте вручную")
                .size(13)
                .style(theme::muted_style),
        );
    }
    for (i, combo) in profile.combos.iter().enumerate() {
        let title = if combo.name.trim().is_empty() {
            format!("комбо {}", i + 1)
        } else {
            combo.name.clone()
        };
        col = col.push(
            row![
                button(text(title).size(13))
                    .style(theme::chip_style(selected == Some(i)))
                    .padding([4, 12])
                    .on_press(CombosMessage::Select(i)),
                button(text("Удалить").size(12))
                    .style(theme::danger_style_button)
                    .padding([4, 10])
                    .on_press(CombosMessage::Delete(i)),
                text(format!(
                    "шагов: {} · повторов: {}",
                    combo.steps.len(),
                    combo.repeat
                ))
                .size(12)
                .style(theme::muted_style),
            ]
            .spacing(8)
            .align_y(iced::Alignment::Center)
            .wrap(),
        );
        if selected == Some(i) {
            col = col.push(combo_editor(i, combo, key_capture, number_edit));
            let status = match combo.validate() {
                Ok(()) => "комбо валидно".to_string(),
                Err(e) => format!("ошибка комбо: {e}"),
            };
            col = col.push(text(status));
        }
    }
    col.into()
}

/// Редактор цели шага: кнопки пада и мыши выбираются списком,
/// клавиши — кодом (`KEY_*`) или кнопкой «Записать клавишу»
/// (перехват первой нажатой физической клавиши).
fn step_target_picker<'a>(
    idx: usize,
    j: usize,
    step: &'a ComboStep,
    key_capture: Option<(usize, usize)>,
) -> Option<Element<'a, CombosMessage>> {
    let target = step_target(step)?;
    match step {
        ComboStep::PressButton { .. } | ComboStep::ReleaseButton { .. } => {
            let current = short_button_name(target);
            let options = options_with_current(
                ALL_BUTTONS.iter().map(|(n, _)| n.to_string()).collect(),
                current,
            );
            Some(
                pick_list(options, Some(current.to_string()), move |v| {
                    CombosMessage::StepTargetChanged(idx, j, v)
                })
                .into(),
            )
        }
        ComboStep::PressKey { .. } | ComboStep::ReleaseKey { .. } => {
            let capturing = key_capture == Some((idx, j));
            Some(
                row![
                    text_input("KEY_A", target)
                        .on_input(move |s| CombosMessage::StepTargetChanged(idx, j, s))
                        .width(iced::Length::Fixed(110.0)),
                    button(
                        text(if capturing {
                            "Нажмите клавишу…"
                        } else {
                            "Записать клавишу"
                        })
                        .size(12),
                    )
                    .style(if capturing {
                        theme::danger_style_button
                    } else {
                        theme::secondary_style
                    })
                    .padding([4, 8])
                    .on_press(if capturing {
                        CombosMessage::CancelKeyCapture
                    } else {
                        CombosMessage::CaptureKey(idx, j)
                    }),
                ]
                .spacing(6)
                .align_y(iced::Alignment::Center)
                .into(),
            )
        }
        ComboStep::PressMouse { .. } | ComboStep::ReleaseMouse { .. } => {
            let options = options_with_current(
                MOUSE_BUTTONS.iter().map(|s| s.to_string()).collect(),
                target,
            );
            Some(
                pick_list(options, Some(target.to_string()), move |v| {
                    CombosMessage::StepTargetChanged(idx, j, v)
                })
                .into(),
            )
        }
        ComboStep::Pause { .. } | ComboStep::Rumble { .. } | ComboStep::Break => None,
    }
}

fn combo_editor<'a>(
    idx: usize,
    combo: &'a Combo,
    key_capture: Option<(usize, usize)>,
    number_edit: Option<&'a NumberEdit>,
) -> Element<'a, CombosMessage> {
    let mut col = column![
        row![
            text("Имя:"),
            text_input("combo-name", &combo.name)
                .on_input(move |s| CombosMessage::NameChanged(idx, s)),
        ]
        .spacing(8),
        row![
            text(format!("Повторов: {} (0 — бесконечно)", combo.repeat)),
            slider(0.0..=100.0, (combo.repeat as f32).min(100.0), move |v| {
                CombosMessage::RepeatChanged(idx, v as u32)
            })
            .step(1.0_f32),
            number_field(NumberTarget::Repeat(idx), combo.repeat as u64, number_edit),
        ]
        .spacing(8)
        .wrap(),
    ]
    .spacing(8);
    for (j, step) in combo.steps.iter().enumerate() {
        let mut r = row![text(format!("{}. {}", j + 1, step_summary(step)))].spacing(8);
        if let Some(picker) = step_target_picker(idx, j, step, key_capture) {
            r = r.push(picker);
        }
        if let Some(num) = step_number(step) {
            r = r.push(
                slider(0.0..=10000.0, (num as f32).min(10000.0), move |v| {
                    CombosMessage::StepNumberChanged(idx, j, v as u64)
                })
                .step(50.0_f32),
            );
            r = r.push(number_field(NumberTarget::Step(idx, j), num, number_edit));
        }
        r = r.push(button("Вверх").on_press(CombosMessage::MoveStepUp(idx, j)));
        r = r.push(button("Вниз").on_press(CombosMessage::MoveStepDown(idx, j)));
        r = r.push(button("Удалить").on_press(CombosMessage::DeleteStep(idx, j)));
        col = col.push(r.wrap());
    }
    col = col.push(text("Добавить шаг:"));
    col = col.push(
        row![
            button("Нажать кнопку")
                .on_press(CombosMessage::AddStep(idx, StepKindChoice::PressButton)),
            button("Отпустить кнопку")
                .on_press(CombosMessage::AddStep(idx, StepKindChoice::ReleaseButton)),
            button("Нажать клавишу")
                .on_press(CombosMessage::AddStep(idx, StepKindChoice::PressKey)),
            button("Отпустить клавишу")
                .on_press(CombosMessage::AddStep(idx, StepKindChoice::ReleaseKey)),
            button("Нажать мышь").on_press(CombosMessage::AddStep(idx, StepKindChoice::PressMouse)),
            button("Отпустить мышь")
                .on_press(CombosMessage::AddStep(idx, StepKindChoice::ReleaseMouse)),
        ]
        .spacing(8)
        .wrap(),
    );
    col = col.push(
        row![
            button("пауза").on_press(CombosMessage::AddStep(idx, StepKindChoice::Pause)),
            button("вибрация").on_press(CombosMessage::AddStep(idx, StepKindChoice::Rumble)),
            button("break").on_press(CombosMessage::AddStep(idx, StepKindChoice::Break)),
        ]
        .spacing(8)
        .wrap(),
    );
    col.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_steps_form_valid_combo() {
        let combo = Combo {
            name: "test".into(),
            steps: vec![
                default_step(StepKindChoice::PressKey),
                default_step(StepKindChoice::Pause),
                default_step(StepKindChoice::ReleaseKey),
                default_step(StepKindChoice::Rumble),
                default_step(StepKindChoice::Break),
            ],
            repeat: 1,
        };
        assert!(combo.validate().is_ok());
    }

    #[test]
    fn target_and_number_hit_right_steps() {
        assert_eq!(
            step_target(&ComboStep::PressButton { code: "B".into() }),
            Some("B")
        );
        assert_eq!(step_target(&ComboStep::Break), None);
        assert_eq!(step_number(&ComboStep::Pause { ms: 250 }), Some(250));
        assert_eq!(
            step_number(&ComboStep::PressMouse {
                button: "BTN_LEFT".into()
            }),
            None
        );
    }
}
