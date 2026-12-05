//! Запись макросов: состояние записи и конвертация событий кнопок
//! демона в шаги комбо движка. Чистая логика без iced и I/O.
//! События приходят из кольцевого буфера демона (точные timestamps
//! каждого кадра), UI опрашивает их каждые 100 мс во время записи.

use flystation_ipc::InputEvent;
use input_engine::combos::ComboStep;

/// Лимит событий записи: ~2048 переходов ≈ 4000 шагов — TOML профиля
/// помещается в лимит IPC-запроса (256 КБ).
pub const MAX_RECORDING_EVENTS: usize = 2048;

pub fn now_wall_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Debug, Clone)]
pub struct MacroRecording {
    pub start_wall_ms: u64,
    pub last_seq: u64,
    pub events: Vec<InputEvent>,
    pub finishing: bool,
    pub ticks: u32,
    pub elapsed_ms: u64,
}

impl MacroRecording {
    pub fn new(start_wall_ms: u64) -> Self {
        Self {
            start_wall_ms,
            last_seq: 0,
            events: Vec::new(),
            finishing: false,
            ticks: 0,
            elapsed_ms: 0,
        }
    }

    /// Добавить события из ответа демона. Первый запрос (since_seq=0)
    /// возвращает и историю буфера — она отсекается по времени старта
    /// записи, но last_seq продвигается по ВСЕМ полученным событиям,
    /// чтобы следующий опрос не тянул историю повторно.
    pub fn extend(&mut self, events: Vec<InputEvent>) {
        for e in events {
            if e.seq <= self.last_seq {
                continue;
            }
            self.last_seq = e.seq;
            if e.timestamp_ms >= self.start_wall_ms && self.events.len() < MAX_RECORDING_EVENTS {
                self.events.push(e);
            }
        }
    }

    pub fn is_full(&self) -> bool {
        self.events.len() >= MAX_RECORDING_EVENTS
    }
}

/// События → шаги комбо: паузы между переходами сохраняют тайминги
/// (удержание кнопки и промежутки), зажатые в конце кнопки отпускаются.
/// Паузы длиннее 60000 мс клампятся — лимит валидации движка.
pub fn events_to_steps(events: &[InputEvent]) -> Vec<ComboStep> {
    let mut steps = Vec::new();
    let mut last_t: Option<u64> = None;
    let mut held: Vec<String> = Vec::new();
    for e in events {
        if let Some(prev) = last_t {
            let gap = e.timestamp_ms.saturating_sub(prev);
            if gap > 0 {
                steps.push(ComboStep::Pause {
                    ms: gap.min(60_000),
                });
            }
        }
        last_t = Some(e.timestamp_ms);
        if e.pressed {
            steps.push(ComboStep::PressButton {
                code: e.button.clone(),
            });
            if !held.contains(&e.button) {
                held.push(e.button.clone());
            }
        } else {
            steps.push(ComboStep::ReleaseButton {
                code: e.button.clone(),
            });
            held.retain(|b| b != &e.button);
        }
    }
    for code in held {
        steps.push(ComboStep::ReleaseButton { code });
    }
    steps
}

/// Последние n событий строками для панели записи (свежие внизу).
pub fn recent_lines(events: &[InputEvent], start_wall_ms: u64, n: usize) -> Vec<String> {
    events
        .iter()
        .rev()
        .take(n)
        .rev()
        .map(|e| {
            let t = e.timestamp_ms.saturating_sub(start_wall_ms) as f64 / 1000.0;
            format!(
                "{t:.2} с — {} {}",
                e.button,
                if e.pressed {
                    "нажать"
                } else {
                    "отпустить"
                }
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(seq: u64, timestamp_ms: u64, button: &str, pressed: bool) -> InputEvent {
        InputEvent {
            seq,
            timestamp_ms,
            button: button.into(),
            pressed,
        }
    }

    #[test]
    fn press_hold_release_and_gap_become_pauses() {
        let steps = events_to_steps(&[
            ev(1, 1000, "A", true),
            ev(2, 1120, "A", false),
            ev(3, 1500, "B", true),
            ev(4, 1560, "B", false),
        ]);
        assert_eq!(
            steps,
            vec![
                ComboStep::PressButton { code: "A".into() },
                ComboStep::Pause { ms: 120 },
                ComboStep::ReleaseButton { code: "A".into() },
                ComboStep::Pause { ms: 380 },
                ComboStep::PressButton { code: "B".into() },
                ComboStep::Pause { ms: 60 },
                ComboStep::ReleaseButton { code: "B".into() },
            ]
        );
    }

    #[test]
    fn held_buttons_are_released_at_end_and_long_pause_clamped() {
        let steps = events_to_steps(&[ev(1, 1000, "A", true), ev(2, 71_000, "B", true)]);
        assert_eq!(
            steps,
            vec![
                ComboStep::PressButton { code: "A".into() },
                ComboStep::Pause { ms: 60_000 },
                ComboStep::PressButton { code: "B".into() },
                ComboStep::ReleaseButton { code: "A".into() },
                ComboStep::ReleaseButton { code: "B".into() },
            ]
        );
        assert!(events_to_steps(&[]).is_empty());
    }

    #[test]
    fn extend_filters_history_but_advances_seq() {
        let mut rec = MacroRecording::new(1000);
        rec.extend(vec![
            ev(1, 900, "A", true),
            ev(2, 1010, "A", true),
            ev(3, 1100, "A", false),
        ]);
        assert_eq!(rec.events.len(), 2);
        assert_eq!(rec.last_seq, 3);
        // Повторная доставка тех же seq не дублирует события.
        rec.extend(vec![ev(2, 1010, "A", true), ev(3, 1100, "A", false)]);
        assert_eq!(rec.events.len(), 2);
    }

    #[test]
    fn recording_caps_at_limit() {
        let mut rec = MacroRecording::new(0);
        let many: Vec<InputEvent> = (0..MAX_RECORDING_EVENTS + 50)
            .map(|i| ev(i as u64 + 1, i as u64, "A", true))
            .collect();
        rec.extend(many);
        assert!(rec.is_full());
        assert_eq!(rec.events.len(), MAX_RECORDING_EVENTS);
    }

    #[test]
    fn recent_lines_show_last_events_with_relative_time() {
        let events = vec![
            ev(1, 1000, "A", true),
            ev(2, 1120, "A", false),
            ev(3, 1500, "B", true),
        ];
        let lines = recent_lines(&events, 1000, 2);
        assert_eq!(lines.len(), 2);
        assert!(lines[0].contains("0.12"));
        assert!(lines[1].contains("B"));
        assert!(lines[1].contains("нажать"));
    }
}
