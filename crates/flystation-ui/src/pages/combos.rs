//! "Macros" panel in mapping (UI 2.0): recording macros from the gamepad
//! ("Record macro" button → "Stop recording") and an editor for the
//! engine's combos/macros on top of `ProfileDraft`. Steps are press/release
//! of buttons, keys and mouse, pause, rumble and break; repeat 0 means infinite.
//! Edits are applied by app.rs through the profile draft.

use crate::number_edit::{NumberEdit, NumberTarget};
use crate::pages::layout::{mouse_choices, options_with_current, short_button_name};
use crate::theme;
use crate::widgets::help_tip::help_tip;
use crate::widgets::icon;
use crate::widgets::number_field::number_field;
use iced::widget::{button, column, pick_list, row, slider, text, text_input};
use iced::Element;
use input_engine::combos::{Combo, ComboStep, Side};
use input_engine::profile::Profile;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepKindChoice {
    PressButton,
    ReleaseButton,
    PressKey,
    ReleaseKey,
    PressMouse,
    ReleaseMouse,
    LeftStick,
    RightStick,
    LeftTrigger,
    RightTrigger,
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
    /// Capture the first pressed key into a PressKey/ReleaseKey step.
    CaptureKey(usize, usize),
    KeyCaptured(String),
    CancelKeyCapture,
    /// Capture the first pressed gamepad button into a PressButton/ReleaseButton step.
    CaptureButton(usize, usize),
    CancelButtonCapture,
    /// Manual number entry (repeats/pause/rumble): clicking the number
    /// opens a field, Enter applies.
    /// Slider release: commit the transient series as one undo step.
    SliderReleased,
    NumberEditStarted(NumberTarget),
    NumberTextChanged(String),
    NumberSubmitted,
}

/// Manual-entry number button for this page's messages.
fn nf<'a>(
    target: NumberTarget,
    display: String,
    edit: Option<&'a NumberEdit>,
) -> Element<'a, CombosMessage> {
    number_field(
        target.clone(),
        display,
        edit,
        CombosMessage::NumberEditStarted(target),
        CombosMessage::NumberTextChanged,
        CombosMessage::NumberSubmitted,
    )
}

/// Default step for the "add step" button: values are valid per
/// `Combo::validate` (button A, KEY_R, BTN_LEFT, 100 ms pause,
/// 200 ms rumble).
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
        StepKindChoice::LeftStick => ComboStep::Stick {
            side: Side::Left,
            x: 0,
            y: 0,
        },
        StepKindChoice::RightStick => ComboStep::Stick {
            side: Side::Right,
            x: 0,
            y: 0,
        },
        StepKindChoice::LeftTrigger => ComboStep::Trigger {
            side: Side::Left,
            value: 0,
        },
        StepKindChoice::RightTrigger => ComboStep::Trigger {
            side: Side::Right,
            value: 0,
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

/// Short step description for the list.
pub fn step_summary(step: &ComboStep) -> String {
    match step {
        ComboStep::PressButton { code } => {
            crate::tr_format!("нажать кнопку {code}", "press button {code}")
        }
        ComboStep::ReleaseButton { code } => {
            crate::tr_format!("отпустить кнопку {code}", "release button {code}")
        }
        ComboStep::PressKey { code } => {
            crate::tr_format!("нажать клавишу {code}", "press key {code}")
        }
        ComboStep::ReleaseKey { code } => {
            crate::tr_format!("отпустить клавишу {code}", "release key {code}")
        }
        ComboStep::PressMouse { button } => {
            crate::tr_format!(
                "нажать мышь: {}",
                "press mouse: {}",
                crate::pages::layout::mouse_button_label(button)
            )
        }
        ComboStep::ReleaseMouse { button } => {
            crate::tr_format!(
                "отпустить мышь: {}",
                "release mouse: {}",
                crate::pages::layout::mouse_button_label(button)
            )
        }
        ComboStep::Pause { ms } => crate::tr_format!("пауза {ms} мс", "pause {ms} ms"),
        ComboStep::Stick { side, x, y } => crate::tr_format!(
            "стик {}: ({x}, {y})",
            "stick {}: ({x}, {y})",
            if *side == Side::Left { "L" } else { "R" }
        ),
        ComboStep::Trigger { side, value } => crate::tr_format!(
            "триггер {}: {value}",
            "trigger {}: {value}",
            if *side == Side::Left { "L" } else { "R" }
        ),
        ComboStep::Rumble {
            left,
            right,
            left_trigger,
            right_trigger,
            duration_ms,
        } => crate::tr_format!(
            "вибрация L={left} R={right} LT={left_trigger} RT={right_trigger}, {duration_ms} мс",
            "rumble L={left} R={right} LT={left_trigger} RT={right_trigger}, {duration_ms} ms"
        ),
        ComboStep::Break => crate::i18n::tr("стоп (break)", "stop (break)").to_string(),
    }
}

/// Editable step target: button/key/mouse-button code.
pub fn step_target(step: &ComboStep) -> Option<&str> {
    match step {
        ComboStep::PressButton { code } | ComboStep::ReleaseButton { code } => Some(code),
        ComboStep::PressKey { code } | ComboStep::ReleaseKey { code } => Some(code),
        ComboStep::PressMouse { button } | ComboStep::ReleaseMouse { button } => Some(button),
        ComboStep::Pause { .. }
        | ComboStep::Rumble { .. }
        | ComboStep::Stick { .. }
        | ComboStep::Trigger { .. }
        | ComboStep::Break => None,
    }
}

/// Editable step number: pause or rumble duration (ms).
/// The engine-validation ranges are applied by app.rs: pause ≤ 60000,
/// rumble ≤ 10000.
pub fn step_number(step: &ComboStep) -> Option<u64> {
    match step {
        ComboStep::Pause { ms } => Some(*ms),
        ComboStep::Rumble { duration_ms, .. } => Some(*duration_ms),
        _ => None,
    }
}

/// Macro recording state for the panel (built in app.rs from
/// MacroRecording; the view does not read the clock itself).
pub struct RecordingView {
    pub finishing: bool,
    pub elapsed_ms: u64,
    pub event_count: usize,
    pub recent: Vec<String>,
}

/// Recorder block: "Record macro" → "Stop recording" + Cancel,
/// event counter and recent presses. All fragments are owned/static,
/// so the element does not borrow the recording state ('static).
fn recorder_block(recording: Option<&RecordingView>) -> Element<'static, CombosMessage> {
    match recording {
        None => button(text(crate::i18n::tr("Записать макрос", "Record macro")).size(13))
            .style(theme::primary_style)
            .padding([6, 14])
            .on_press(CombosMessage::StartRecording)
            .into(),
        Some(rec) if rec.finishing => text(crate::i18n::tr(
            "завершение записи…",
            "finishing recording…",
        ))
        .size(13)
        .style(theme::muted_style)
        .into(),
        Some(rec) => {
            let mut col = column![
                row![
                    button(text(crate::i18n::tr("Остановить запись", "Stop recording")).size(13))
                        .style(theme::danger_style_button)
                        .padding([6, 14])
                        .on_press(CombosMessage::StopRecording),
                    button(text(crate::i18n::tr("Отмена", "Cancel")).size(13))
                        .style(theme::secondary_style)
                        .padding([6, 12])
                        .on_press(CombosMessage::CancelRecording),
                ]
                .spacing(8),
                text(crate::tr_format!(
                    "запись… {:.1} с · событий: {}", "recording… {:.1} s · events: {}",
                    rec.elapsed_ms as f64 / 1000.0,
                    rec.event_count
                ))
                .size(13),
                text(
                    crate::i18n::tr("Нажимайте кнопки геймпада — вывод в систему временно \
                     заглушён. Остановите запись, чтобы получить макрос.", "Press gamepad buttons — system output is temporarily muted. Stop recording to get the macro.")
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
    button_capture: Option<(usize, usize)>,
    number_edit: Option<&'a NumberEdit>,
    kind: &str,
) -> Element<'a, CombosMessage> {
    let mut col = column![
        recorder_block(recording),
        row![
            button(text(crate::i18n::tr("Добавить вручную", "Add manually")).size(13))
                .style(theme::secondary_style)
                .padding([5, 12])
                .on_press(CombosMessage::AddCombo),
            help_tip(crate::i18n::tr("Макрос — последовательность шагов, запускается кнопкой геймпада: запишите его с геймпада («Записать макрос») или соберите вручную, затем на схеме выберите кнопку → действие «Макрос» → «Применить». Шаги идут сверху вниз; нажатие и отпускание добавляйте парой. Клавиши записываются кнопкой «Записать клавишу», кнопки геймпада — «Записать кнопку». Числа (повторы, паузы) можно вбить вручную: кликните по числу, введите и нажмите Enter. Повторов 0 — бесконечно, break прерывает повтор.", "A macro is a sequence of steps launched by a gamepad button: record it from the gamepad (“Record macro”) or build it manually, then select a button on the diagram → “Macro” action → “Apply”. Steps run top to bottom; add press and release as a pair. Keys are recorded with “Record key”, gamepad buttons with “Record button”. Numbers (repeats, pauses) can be entered manually: click the number, type, and press Enter. Repeats 0 means infinite; break stops the repeat.")),
        ]
        .spacing(6)
        .align_y(iced::Alignment::Center),
    ]
    .spacing(8);
    if profile.combos.is_empty() {
        col = col.push(
            text(crate::i18n::tr(
                "В профиле пока нет макросов — запишите с геймпада или создайте вручную",
                "No macros in the profile yet — record one from the gamepad or create one manually",
            ))
            .size(13)
            .style(theme::muted_style),
        );
    }
    for (i, combo) in profile.combos.iter().enumerate() {
        let title = if combo.name.trim().is_empty() {
            crate::tr_format!("комбо {}", "combo {}", i + 1)
        } else {
            combo.name.clone()
        };
        col = col.push(
            row![
                button(text(title).size(13))
                    .style(theme::chip_style(selected == Some(i)))
                    .padding([4, 12])
                    .on_press(CombosMessage::Select(i)),
                button(text(crate::i18n::tr("Удалить", "Delete")).size(12))
                    .style(theme::danger_style_button)
                    .padding([4, 10])
                    .on_press(CombosMessage::Delete(i)),
                text(crate::tr_format!(
                    "шагов: {} · повторов: {}",
                    "steps: {} · repeats: {}",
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
            col = col.push(combo_editor(
                i,
                combo,
                key_capture,
                button_capture,
                number_edit,
                kind,
            ));
            let status = match combo.validate() {
                Ok(()) => crate::i18n::tr("комбо валидно", "combo is valid").to_string(),
                Err(e) => crate::tr_format!("ошибка комбо: {e}", "combo error: {e}"),
            };
            col = col.push(text(status));
        }
    }
    col.into()
}

/// Step target editor: pad buttons and mouse are picked from a list,
/// keys by code (`KEY_*`) or the "Record key" button,
/// gamepad buttons from a list or "Record button" (captures
/// the first press from the pad).
fn step_target_picker<'a>(
    idx: usize,
    j: usize,
    step: &'a ComboStep,
    key_capture: Option<(usize, usize)>,
    button_capture: Option<(usize, usize)>,
    kind: &str,
) -> Option<Element<'a, CombosMessage>> {
    let target = step_target(step)?;
    match step {
        ComboStep::PressButton { .. } | ComboStep::ReleaseButton { .. } => {
            let current = short_button_name(target);
            let options =
                options_with_current(crate::pages::layout::button_names_for_kind(kind), current);
            let capturing = button_capture == Some((idx, j));
            Some(
                row![
                    pick_list(options, Some(current.to_string()), move |v| {
                        CombosMessage::StepTargetChanged(idx, j, v)
                    }),
                    button(
                        text(if capturing {
                            crate::i18n::tr("Нажмите кнопку…", "Press a button…")
                        } else {
                            crate::i18n::tr("Записать кнопку", "Record button")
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
                        CombosMessage::CancelButtonCapture
                    } else {
                        CombosMessage::CaptureButton(idx, j)
                    }),
                ]
                .spacing(6)
                .align_y(iced::Alignment::Center)
                .into(),
            )
        }
        ComboStep::PressKey { .. } | ComboStep::ReleaseKey { .. } => {
            let capturing = key_capture == Some((idx, j));
            Some(
                row![
                    text_input("KEY_A", target)
                        .style(theme::text_input_style)
                        .on_input(move |s| CombosMessage::StepTargetChanged(idx, j, s))
                        .width(iced::Length::Fixed(110.0)),
                    button(
                        text(if capturing {
                            crate::i18n::tr("Нажмите клавишу…", "Press a key…")
                        } else {
                            crate::i18n::tr("Записать клавишу", "Record key")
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
            let choices = mouse_choices(target);
            let current = choices.iter().find(|c| c.value == target).cloned();
            Some(
                row![
                    icon::mouse(icon::MousePart::from_code(target), 26.0),
                    pick_list(choices, current, move |c| {
                        CombosMessage::StepTargetChanged(idx, j, c.value)
                    }),
                ]
                .spacing(6)
                .align_y(iced::Alignment::Center)
                .into(),
            )
        }
        ComboStep::Pause { .. }
        | ComboStep::Rumble { .. }
        | ComboStep::Stick { .. }
        | ComboStep::Trigger { .. }
        | ComboStep::Break => None,
    }
}

fn combo_editor<'a>(
    idx: usize,
    combo: &'a Combo,
    key_capture: Option<(usize, usize)>,
    button_capture: Option<(usize, usize)>,
    number_edit: Option<&'a NumberEdit>,
    kind: &str,
) -> Element<'a, CombosMessage> {
    let mut col = column![
        row![
            text(crate::i18n::tr("Имя:", "Name:")),
            text_input("combo-name", &combo.name)
                .style(theme::text_input_style)
                .on_input(move |s| CombosMessage::NameChanged(idx, s)),
        ]
        .spacing(8),
        row![
            text(crate::tr_format!(
                "Повторов: {} (0 — бесконечно)",
                "Repeats: {} (0 — infinite)",
                combo.repeat
            )),
            slider(0.0..=100.0, (combo.repeat as f32).min(100.0), move |v| {
                CombosMessage::RepeatChanged(idx, v as u32)
            })
            .style(theme::slider_style)
            .step(1.0_f32)
            .on_release(CombosMessage::SliderReleased),
            nf(
                NumberTarget::ComboRepeat(idx),
                combo.repeat.to_string(),
                number_edit,
            ),
        ]
        .spacing(8)
        .wrap(),
    ]
    .spacing(8);
    for (j, step) in combo.steps.iter().enumerate() {
        let mut r = row![text(format!("{}. {}", j + 1, step_summary(step)))].spacing(8);
        if let Some(picker) = step_target_picker(idx, j, step, key_capture, button_capture, kind) {
            r = r.push(picker);
        }
        if let Some(num) = step_number(step) {
            r = r.push(
                slider(0.0..=10000.0, (num as f32).min(10000.0), move |v| {
                    CombosMessage::StepNumberChanged(idx, j, v as u64)
                })
                .style(theme::slider_style)
                .step(50.0_f32)
                .on_release(CombosMessage::SliderReleased),
            );
            r = r.push(nf(
                NumberTarget::ComboStep(idx, j),
                num.to_string(),
                number_edit,
            ));
        }
        // Analog steps: manual entry of stick coordinates / trigger value.
        match step {
            ComboStep::Stick { x, y, .. } => {
                r = r.push(text("x:").size(12));
                r = r.push(nf(
                    NumberTarget::ComboStickX(idx, j),
                    x.to_string(),
                    number_edit,
                ));
                r = r.push(text("y:").size(12));
                r = r.push(nf(
                    NumberTarget::ComboStickY(idx, j),
                    y.to_string(),
                    number_edit,
                ));
            }
            ComboStep::Trigger { value, .. } => {
                r = r.push(nf(
                    NumberTarget::ComboTriggerValue(idx, j),
                    value.to_string(),
                    number_edit,
                ));
            }
            _ => {}
        }
        r = r.push(
            button(crate::i18n::tr("Вверх", "Up")).on_press(CombosMessage::MoveStepUp(idx, j)),
        );
        r = r.push(
            button(crate::i18n::tr("Вниз", "Down")).on_press(CombosMessage::MoveStepDown(idx, j)),
        );
        r = r.push(
            button(crate::i18n::tr("Удалить", "Delete"))
                .on_press(CombosMessage::DeleteStep(idx, j)),
        );
        col = col.push(r.wrap());
    }
    col = col.push(text(crate::i18n::tr("Добавить шаг:", "Add step:")));
    col = col.push(
        row![
            button(crate::i18n::tr("Нажать кнопку", "Press button"))
                .on_press(CombosMessage::AddStep(idx, StepKindChoice::PressButton)),
            button(crate::i18n::tr("Отпустить кнопку", "Release button"))
                .on_press(CombosMessage::AddStep(idx, StepKindChoice::ReleaseButton)),
            button(crate::i18n::tr("Нажать клавишу", "Press key"))
                .on_press(CombosMessage::AddStep(idx, StepKindChoice::PressKey)),
            button(crate::i18n::tr("Отпустить клавишу", "Release key"))
                .on_press(CombosMessage::AddStep(idx, StepKindChoice::ReleaseKey)),
            button(crate::i18n::tr("Нажать мышь", "Press mouse"))
                .on_press(CombosMessage::AddStep(idx, StepKindChoice::PressMouse)),
            button(crate::i18n::tr("Отпустить мышь", "Release mouse"))
                .on_press(CombosMessage::AddStep(idx, StepKindChoice::ReleaseMouse)),
        ]
        .spacing(8)
        .wrap(),
    );
    col = col.push(
        row![
            button(crate::i18n::tr("пауза", "pause"))
                .on_press(CombosMessage::AddStep(idx, StepKindChoice::Pause)),
            button(crate::i18n::tr("вибрация", "rumble"))
                .on_press(CombosMessage::AddStep(idx, StepKindChoice::Rumble)),
            button("break").on_press(CombosMessage::AddStep(idx, StepKindChoice::Break)),
        ]
        .spacing(8)
        .wrap(),
    );
    col = col.push(
        row![
            button(crate::i18n::tr("стик L", "stick L"))
                .on_press(CombosMessage::AddStep(idx, StepKindChoice::LeftStick)),
            button(crate::i18n::tr("стик R", "stick R"))
                .on_press(CombosMessage::AddStep(idx, StepKindChoice::RightStick)),
            button(crate::i18n::tr("триггер L", "trigger L"))
                .on_press(CombosMessage::AddStep(idx, StepKindChoice::LeftTrigger)),
            button(crate::i18n::tr("триггер R", "trigger R"))
                .on_press(CombosMessage::AddStep(idx, StepKindChoice::RightTrigger)),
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
