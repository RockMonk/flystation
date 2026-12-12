//! Запись макросов: состояние записи и конвертация событий кнопок
//! демона в шаги комбо движка. Чистая логика без iced и I/O.
//! События приходят из кольцевого буфера демона (точные timestamps
//! каждого кадра), UI опрашивает их каждые 100 мс во время записи.

use flystation_ipc::{AnalogSample, InputEvent};
use input_engine::combos::{ComboStep, Side};

/// Лимит событий записи: ~2048 переходов ≈ 4000 шагов — TOML профиля
/// помещается в лимит IPC-запроса (256 КБ).
pub const MAX_RECORDING_EVENTS: usize = 2048;

/// Кап длительности записи (аудит этап 4): mute вывода в демоне сам
/// продлевается каждые 2 с тика записи, поэтому без капа запись могла
/// держать вывод заглушённым бессрочно. По истечении UI сам завершает
/// запись как усечённую.
pub const MAX_RECORDING_MS: u64 = 120_000;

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

    /// Истёк ли кап длительности записи (elapsed_ms обновляет тик).
    pub fn is_expired(&self) -> bool {
        self.elapsed_ms >= MAX_RECORDING_MS
    }
}

/// События → шаги комбо: паузы между событиями сохраняют тайминги
/// (удержание кнопки, промежутки и движение аналога), зажатые в конце
/// кнопки отпускаются. Аналоговые снимки дают шаги Stick/Trigger только
/// по изменившимся осям. Паузы длиннее 60000 мс клампятся.
pub fn events_to_steps(events: &[InputEvent]) -> Vec<ComboStep> {
    let mut steps = Vec::new();
    let mut last_t: Option<u64> = None;
    let mut held: Vec<String> = Vec::new();
    let mut prev_analog: Option<AnalogSample> = None;
    for e in events {
        if let Some(prev) = last_t {
            let gap = e.timestamp_ms.saturating_sub(prev);
            if gap > 0 {
                steps.push(ComboStep::Pause {
                    ms: gap.min(input_engine::combos::MAX_COMBO_PAUSE_MS),
                });
            }
        }
        last_t = Some(e.timestamp_ms);
        if let Some(sample) = e.analog {
            push_analog_steps(sample, prev_analog, &mut steps);
            prev_analog = Some(sample);
        } else if e.pressed {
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

/// Порог первого снимка записи (совпадает с deadband демона в 256):
/// стик в покое даёт шум ±сотни единиц, и без порога каждая запись
/// начиналась бы с двух лишних Stick-шагов (-129, -129) — на живом
/// железе именно такой мусорный префикс стоял в записанных макросах.
const FIRST_SAMPLE_STICK_EPS: i32 = 256;

/// Шаги аналога: только изменившиеся оси; первый снимок в нейтрали
/// (стик в 0, 0) шага не даёт — иначе каждая запись начиналась бы
/// с двух лишних Stick-шагов.
fn push_analog_steps(sample: AnalogSample, prev: Option<AnalogSample>, steps: &mut Vec<ComboStep>) {
    // Первый снимок: только заметно отклонённые оси (шум покоя
    // ±сотни единиц не шаг). Триггеры — выше покоя.
    let left_changed = match prev {
        None => {
            (sample.lx as i32).abs() > FIRST_SAMPLE_STICK_EPS
                || (sample.ly as i32).abs() > FIRST_SAMPLE_STICK_EPS
        }
        Some(p) => p.lx != sample.lx || p.ly != sample.ly,
    };
    let right_changed = match prev {
        None => {
            (sample.rx as i32).abs() > FIRST_SAMPLE_STICK_EPS
                || (sample.ry as i32).abs() > FIRST_SAMPLE_STICK_EPS
        }
        Some(p) => p.rx != sample.rx || p.ry != sample.ry,
    };
    let lt_changed = match prev {
        None => sample.lt > 0,
        Some(p) => p.lt != sample.lt,
    };
    let rt_changed = match prev {
        None => sample.rt > 0,
        Some(p) => p.rt != sample.rt,
    };
    if left_changed {
        steps.push(ComboStep::Stick {
            side: Side::Left,
            x: sample.lx,
            y: sample.ly,
        });
    }
    if right_changed {
        steps.push(ComboStep::Stick {
            side: Side::Right,
            x: sample.rx,
            y: sample.ry,
        });
    }
    if lt_changed {
        steps.push(ComboStep::Trigger {
            side: Side::Left,
            value: sample.lt,
        });
    }
    if rt_changed {
        steps.push(ComboStep::Trigger {
            side: Side::Right,
            value: sample.rt,
        });
    }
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
            if let Some(a) = e.analog {
                format!(
                    "{t:.2} с — аналог L({}, {}) R({}, {}) LT {} RT {}",
                    a.lx, a.ly, a.rx, a.ry, a.lt, a.rt
                )
            } else {
                format!(
                    "{t:.2} с — {} {}",
                    e.button,
                    if e.pressed {
                        "нажать"
                    } else {
                        "отпустить"
                    }
                )
            }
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
            analog: None,
        }
    }

    fn analog_ev(seq: u64, timestamp_ms: u64, sample: AnalogSample) -> InputEvent {
        InputEvent {
            seq,
            timestamp_ms,
            button: String::new(),
            pressed: false,
            analog: Some(sample),
        }
    }

    fn sample(lx: i16, ly: i16, rx: i16, ry: i16, lt: u8, rt: u8) -> AnalogSample {
        AnalogSample {
            lx,
            ly,
            rx,
            ry,
            lt,
            rt,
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
    fn recording_expires_at_duration_cap() {
        let mut rec = MacroRecording::new(0);
        assert!(!rec.is_expired());
        rec.elapsed_ms = MAX_RECORDING_MS - 1;
        assert!(!rec.is_expired());
        rec.elapsed_ms = MAX_RECORDING_MS;
        assert!(rec.is_expired());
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

    #[test]
    fn analog_samples_become_stick_and_trigger_steps() {
        let steps = events_to_steps(&[
            analog_ev(1, 1000, sample(10000, -5000, 0, 0, 0, 128)),
            analog_ev(2, 1020, sample(12000, -5000, 0, 0, 0, 128)),
            analog_ev(3, 1040, sample(12000, -5000, 0, 0, 0, 200)),
        ]);
        // Первый снимок: только ненейтральные оси (левый стик) + правый
        // триггер; нейтральный правый стик (0, 0) шага не даёт.
        // Далее — только изменения.
        assert_eq!(
            steps,
            vec![
                ComboStep::Stick {
                    side: Side::Left,
                    x: 10000,
                    y: -5000
                },
                ComboStep::Trigger {
                    side: Side::Right,
                    value: 128
                },
                ComboStep::Pause { ms: 20 },
                ComboStep::Stick {
                    side: Side::Left,
                    x: 12000,
                    y: -5000
                },
                ComboStep::Pause { ms: 20 },
                ComboStep::Trigger {
                    side: Side::Right,
                    value: 200
                },
            ]
        );
    }

    #[test]
    fn analog_and_buttons_interleave_with_pauses() {
        let steps = events_to_steps(&[
            ev(1, 1000, "A", true),
            analog_ev(2, 1050, sample(0, 0, 8000, 0, 0, 0)),
            ev(3, 1100, "A", false),
        ]);
        assert_eq!(
            steps,
            vec![
                ComboStep::PressButton { code: "A".into() },
                ComboStep::Pause { ms: 50 },
                ComboStep::Stick {
                    side: Side::Right,
                    x: 8000,
                    y: 0
                },
                ComboStep::Pause { ms: 50 },
                ComboStep::ReleaseButton { code: "A".into() },
            ]
        );
    }

    #[test]
    fn first_sample_rest_noise_gives_no_stick_steps() {
        // Живое железо: стик в покое даёт ±129 на первом снимке записи.
        // Без порога каждая запись начиналась с мусорных Stick-шагов.
        let steps = events_to_steps(&[
            analog_ev(1, 1000, sample(-129, -129, -129, 128, 0, 0)),
            ev(2, 1500, "A", true),
            ev(3, 1600, "A", false),
        ]);
        assert_eq!(
            steps,
            vec![
                ComboStep::Pause { ms: 500 },
                ComboStep::PressButton { code: "A".into() },
                ComboStep::Pause { ms: 100 },
                ComboStep::ReleaseButton { code: "A".into() },
            ]
        );
        // Заметно отклонённый стик в первом снимке шаг даёт.
        let steps = events_to_steps(&[analog_ev(1, 1000, sample(5000, 0, 0, 0, 0, 0))]);
        assert_eq!(
            steps,
            vec![ComboStep::Stick {
                side: Side::Left,
                x: 5000,
                y: 0
            }]
        );
    }

    #[test]
    fn recent_lines_show_analog() {
        let lines = recent_lines(
            &[analog_ev(1, 1000, sample(100, 200, 0, 0, 0, 50))],
            1000,
            1,
        );
        assert!(lines[0].contains("аналог"));
        assert!(lines[0].contains("100"));
    }
}
