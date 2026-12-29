//! "Rumble feedback" panel in mapping: motor strength tuning and
//! vibration testing on a live gamepad through the service
//! (Request::Rumble → pending_rumble → RumbleMixer in the session).
//! The overall level is written to the profile (rumble_level) and scales
//! game FF and combos in the daemon's mixer; motor strengths and duration
//! are for testing only — the test applies the draft level immediately.

use crate::number_edit::{NumberEdit, NumberTarget};
use crate::theme;
use crate::widgets::help_tip::help_tip;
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
    /// Manual number entry: clicking the number opens a field, Enter applies.
    NumberEditStarted(NumberTarget),
    NumberTextChanged(String),
    NumberSubmitted,
}

/// Panel state for `view`: a single parameter instead of seven,
/// to avoid clippy `too_many_arguments`.
pub struct RumbleViewState<'a> {
    pub left: f32,
    pub right: f32,
    pub left_trigger: f32,
    pub right_trigger: f32,
    pub duration_ms: f32,
    /// Overall profile rumble level, 0..=100 %.
    pub level: f32,
    pub xinput: bool,
    pub switch_pro: bool,
    /// Whether the input model has separate trigger motors
    /// (Apex 4 / Vader 3 Pro don't — the LT/RT sliders are hidden).
    pub has_trigger_rumble: bool,
    pub number_edit: Option<&'a NumberEdit>,
}

/// Manual-entry number button for this page's messages.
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
    let mut col = column![].spacing(10);
    col = col.push(
        row![
            text(crate::tr_format!("Общий уровень вибрации: {level:.0} %", "Overall rumble level: {level:.0} %"))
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
            help_tip(crate::i18n::tr("Общий уровень сохраняется в профиль и масштабирует всю игровую вибрацию после «Применить». Сила моторов и длительность — только для проверки: тест сразу учитывает положение ползунка уровня.", "The overall level is saved in the profile and scales all in-game rumble after “Apply”. Motor strength and duration are only for testing: the test immediately takes the level slider position into account.")),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center),
    );
    col = col.push(motor_row(
        crate::i18n::tr("Левый мотор (сильный)", "Left motor (strong)"),
        left,
        NumberTarget::RumbleLeft,
        number_edit,
        RumbleMessage::LeftChanged,
    ));
    col = col.push(motor_row(
        crate::i18n::tr("Правый мотор (слабый)", "Right motor (weak)"),
        right,
        NumberTarget::RumbleRight,
        number_edit,
        RumbleMessage::RightChanged,
    ));
    // XInput has no separate trigger motors: LT goes to the left motor,
    // RT to the right; we label this directly on the sliders (P1).
    let lt_label: &str = if xinput || switch_pro {
        crate::i18n::tr(
            "Левый триггер LT → левый мотор",
            "Left trigger LT → left motor",
        )
    } else {
        crate::i18n::tr("Левый триггер LT", "Left trigger LT")
    };
    let rt_label: &str = if xinput || switch_pro {
        crate::i18n::tr(
            "Правый триггер RT → правый мотор",
            "Right trigger RT → right motor",
        )
    } else {
        crate::i18n::tr("Правый триггер RT", "Right trigger RT")
    };
    // XInput/Switch Pro have no separate trigger motors, but during testing
    // LT/RT are added to the main motors — keep the sliders.
    // Apex 4 / Vader 3 Pro have no trigger channels at all (the daemon zeroes
    // them in the V1 command), so hide the sliders and explain in text.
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
            text(crate::i18n::tr("У этой модели нет отдельных моторов вибрации триггеров: проверка LT/RT недоступна, доступна только вибрация ручек геймпада.", "This model has no separate trigger rumble motors: LT/RT testing is unavailable; only grip rumble is available."))
                .size(12)
                .style(theme::muted_style),
        );
    }
    if xinput {
        col = col.push(
            text(crate::i18n::tr("У XInput-геймпадов отдельных моторов триггеров нет: LT добавляется к левому мотору, RT — к правому, поэтому проверка триггеров ощущается в ручках геймпада.", "XInput gamepads have no separate trigger motors: LT is added to the left motor and RT to the right, so trigger testing is felt in the grips."))
                .size(12)
                .style(theme::muted_style),
        );
    }
    if switch_pro {
        col = col.push(
            text(crate::i18n::tr("У Switch Pro Controller HD-вибрация идёт на два актуатора в ручках: LT добавляется к левому, RT — к правому, отдельных моторов триггеров нет.", "On Switch Pro Controller, HD rumble goes to two actuators in the grips: LT is added to the left and RT to the right; there are no separate trigger motors."))
                .size(12)
                .style(theme::muted_style),
        );
    }
    col = col.push(
        row![
            text(crate::tr_format!(
                "Длительность: {duration_ms:.0} мс",
                "Duration: {duration_ms:.0} ms"
            ))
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
            button(text(crate::i18n::tr("Проверить вибрацию", "Test rumble")).size(13))
                .style(theme::primary_style)
                .padding([6, 14])
                .on_press(RumbleMessage::Test),
            button(text(crate::i18n::tr("Стоп", "Stop")).size(13))
                .style(theme::secondary_style)
                .padding([6, 14])
                .on_press(RumbleMessage::Stop),
        ]
        .spacing(8)
        .wrap(),
    );
    col.into()
}
