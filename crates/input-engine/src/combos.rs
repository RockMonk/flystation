//! Комбо/макросы: press/release/pause/rumble/break, циклы. Реализация — Фаза 4.
//!
//! Чистый плеер без I/O: движок запускает комбо по нажатию кнопки,
//! на каждый кадр вызывает `update(now_ms)` и применяет вернувшиеся
//! события к виртуальным паду, клавиатуре, мыши и вибрации.
//! Время передаётся явно — тесты детерминированы на VirtualClock.

use serde::{Deserialize, Serialize};

/// Единые лимиты комбо (P1): `Combo::validate`, UI и запись макросов
/// берут их отсюда, а не из разрозненных литералов. Это максимумы
/// валидации: повторы — до 1000, пауза — до 60000 мс; слайдеры в UI
/// уже ограничены 100 и 10000 мс, ручной ввод — этими максимумами.
pub const MAX_COMBO_REPEAT: u32 = 1000;
pub const MAX_COMBO_PAUSE_MS: u64 = 60_000;

/// Сторона аналогового входа/выхода (стик или триггер).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Left,
    Right,
}

impl Side {
    pub fn index(self) -> usize {
        match self {
            Self::Left => 0,
            Self::Right => 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ComboStep {
    PressButton {
        code: String,
    },
    ReleaseButton {
        code: String,
    },
    PressKey {
        code: String,
    },
    ReleaseKey {
        code: String,
    },
    PressMouse {
        button: String,
    },
    ReleaseMouse {
        button: String,
    },
    /// Абсолютное положение виртуального стика (запись движения).
    Stick {
        side: Side,
        x: i16,
        y: i16,
    },
    /// Абсолютное значение виртуального триггера (0..255).
    Trigger {
        side: Side,
        value: u8,
    },
    Pause {
        ms: u64,
    },
    Rumble {
        left: u8,
        right: u8,
        #[serde(default)]
        left_trigger: u8,
        #[serde(default)]
        right_trigger: u8,
        duration_ms: u64,
    },
    Break,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComboEvent {
    PressButton {
        code: String,
    },
    ReleaseButton {
        code: String,
    },
    PressKey {
        code: String,
    },
    ReleaseKey {
        code: String,
    },
    PressMouse {
        button: String,
    },
    ReleaseMouse {
        button: String,
    },
    Stick {
        side: Side,
        x: i16,
        y: i16,
    },
    Trigger {
        side: Side,
        value: u8,
    },
    Rumble {
        left: u8,
        right: u8,
        left_trigger: u8,
        right_trigger: u8,
        duration_ms: u64,
    },
}

fn default_repeat() -> u32 {
    1
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Combo {
    pub name: String,
    pub steps: Vec<ComboStep>,
    /// Сколько раз пройти шаги: 1 — один раз, 0 — бесконечно (до Break/стоп).
    #[serde(default = "default_repeat")]
    pub repeat: u32,
}

impl Combo {
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("пустое имя комбо".into());
        }
        if self.steps.is_empty() {
            return Err(format!("комбо {} без шагов", self.name));
        }
        if self.repeat > MAX_COMBO_REPEAT {
            return Err(format!("repeat комбо должен быть 0..={MAX_COMBO_REPEAT}"));
        }
        for step in &self.steps {
            match step {
                ComboStep::PressButton { code } | ComboStep::ReleaseButton { code } => {
                    if crate::engine::parse_button(code).is_none() {
                        return Err(format!("неизвестная кнопка в комбо: {code}"));
                    }
                }
                ComboStep::PressKey { code } | ComboStep::ReleaseKey { code } => {
                    if !vdev::is_supported_key(code) {
                        return Err(format!("неподдерживаемый код клавиши в комбо: {code}"));
                    }
                }
                ComboStep::PressMouse { button } | ComboStep::ReleaseMouse { button } => {
                    if !vdev::is_supported_mouse_button(button) {
                        return Err(format!("неподдерживаемая кнопка мыши в комбо: {button}"));
                    }
                }
                ComboStep::Pause { ms } => {
                    if *ms > MAX_COMBO_PAUSE_MS {
                        return Err(format!("пауза в комбо не больше {MAX_COMBO_PAUSE_MS} мс"));
                    }
                }
                ComboStep::Rumble { duration_ms, .. } => {
                    if *duration_ms > 10_000 {
                        return Err("rumble в комбо не дольше 10000 мс".into());
                    }
                }
                // Аналоговые шаги: диапазоны заданы типами (i16/u8).
                ComboStep::Stick { .. } | ComboStep::Trigger { .. } => {}
                ComboStep::Break => {}
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct ComboPlayer {
    combo: Combo,
    index: usize,
    completed_loops: u32,
    wait_until: Option<u64>,
    running: bool,
}

impl ComboPlayer {
    pub fn new(combo: Combo) -> Self {
        Self {
            combo,
            index: 0,
            completed_loops: 0,
            wait_until: None,
            running: false,
        }
    }

    pub fn name(&self) -> &str {
        &self.combo.name
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    pub fn start(&mut self, _now_ms: u64) {
        self.index = 0;
        self.completed_loops = 0;
        self.wait_until = None;
        self.running = true;
    }

    pub fn stop(&mut self) {
        self.running = false;
        self.wait_until = None;
    }

    /// Обработать кадр: вернуть все события, чей момент наступил.
    /// Pause и Rumble с длительностью приостанавливают следующие шаги.
    /// За один вызов выполняется максимум один проход шагов: повтор
    /// (`repeat = 0` — бесконечно) продолжается на следующих кадрах,
    /// а не внутри одного вызова — иначе комбо из одних мгновенных
    /// шагов с `repeat = 0` никогда не возвращает управление (P0).
    pub fn update(&mut self, now_ms: u64) -> Vec<ComboEvent> {
        let mut events = Vec::new();
        if !self.running {
            return events;
        }
        if let Some(until) = self.wait_until {
            if now_ms < until {
                return events;
            }
            self.wait_until = None;
        }
        if self.combo.steps.is_empty() {
            self.running = false;
            return events;
        }
        while self.running {
            if self.index >= self.combo.steps.len() {
                self.completed_loops = self.completed_loops.saturating_add(1);
                if self.combo.repeat != 0 && self.completed_loops >= self.combo.repeat {
                    self.running = false;
                    break;
                }
                // Проход завершён: следующий проход — на следующем кадре.
                self.index = 0;
                break;
            }
            let step = &self.combo.steps[self.index];
            self.index += 1;
            match step {
                ComboStep::PressButton { code } => {
                    events.push(ComboEvent::PressButton { code: code.clone() })
                }
                ComboStep::ReleaseButton { code } => {
                    events.push(ComboEvent::ReleaseButton { code: code.clone() })
                }
                ComboStep::PressKey { code } => {
                    events.push(ComboEvent::PressKey { code: code.clone() })
                }
                ComboStep::ReleaseKey { code } => {
                    events.push(ComboEvent::ReleaseKey { code: code.clone() })
                }
                ComboStep::PressMouse { button } => events.push(ComboEvent::PressMouse {
                    button: button.clone(),
                }),
                ComboStep::ReleaseMouse { button } => events.push(ComboEvent::ReleaseMouse {
                    button: button.clone(),
                }),
                ComboStep::Stick { side, x, y } => events.push(ComboEvent::Stick {
                    side: *side,
                    x: *x,
                    y: *y,
                }),
                ComboStep::Trigger { side, value } => events.push(ComboEvent::Trigger {
                    side: *side,
                    value: *value,
                }),
                ComboStep::Pause { ms } => {
                    if *ms > 0 {
                        self.wait_until = Some(now_ms.saturating_add(*ms));
                        break;
                    }
                }
                ComboStep::Rumble {
                    left,
                    right,
                    left_trigger,
                    right_trigger,
                    duration_ms,
                } => {
                    events.push(ComboEvent::Rumble {
                        left: *left,
                        right: *right,
                        left_trigger: *left_trigger,
                        right_trigger: *right_trigger,
                        duration_ms: *duration_ms,
                    });
                    if *duration_ms > 0 {
                        self.wait_until = Some(now_ms.saturating_add(*duration_ms));
                        break;
                    }
                }
                ComboStep::Break => {
                    self.running = false;
                }
            }
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::{Clock, VirtualClock};

    fn combo(steps: Vec<ComboStep>, repeat: u32) -> Combo {
        Combo {
            name: "test".into(),
            steps,
            repeat,
        }
    }

    #[test]
    fn press_pause_release_sequence() {
        let clock = VirtualClock::new();
        let mut p = ComboPlayer::new(combo(
            vec![
                ComboStep::PressKey {
                    code: "KEY_R".into(),
                },
                ComboStep::Pause { ms: 100 },
                ComboStep::ReleaseKey {
                    code: "KEY_R".into(),
                },
            ],
            1,
        ));
        p.start(clock.now_ms());
        assert_eq!(p.update(clock.now_ms()).len(), 1);
        clock.advance(99);
        assert!(p.update(clock.now_ms()).is_empty());
        clock.advance(1);
        assert_eq!(p.update(clock.now_ms()).len(), 1);
        assert!(!p.is_running());
    }

    #[test]
    fn break_stops_and_repeat_loops() {
        let clock = VirtualClock::new();
        let mut p = ComboPlayer::new(combo(
            vec![
                ComboStep::PressButton { code: "A".into() },
                ComboStep::Break,
                ComboStep::ReleaseButton { code: "A".into() },
            ],
            0,
        ));
        p.start(clock.now_ms());
        assert_eq!(p.update(clock.now_ms()).len(), 1);
        assert!(!p.is_running());
        let mut p = ComboPlayer::new(combo(vec![ComboStep::PressButton { code: "A".into() }], 2));
        p.start(clock.now_ms());
        // Один проход шагов за вызов: второй проход — на следующем кадре.
        assert_eq!(p.update(clock.now_ms()).len(), 1);
        assert!(p.is_running());
        assert_eq!(p.update(clock.now_ms()).len(), 1);
        assert!(!p.is_running());
    }

    #[test]
    fn infinite_repeat_of_instant_steps_is_bounded_per_update() {
        // P0: комбо из одних мгновенных шагов с repeat = 0 раньше
        // крутило while внутри одного update и никогда не возвращалось.
        let clock = VirtualClock::new();
        let mut p = ComboPlayer::new(combo(vec![ComboStep::PressButton { code: "A".into() }], 0));
        p.start(clock.now_ms());
        for _ in 0..10 {
            assert_eq!(p.update(clock.now_ms()).len(), 1);
            assert!(p.is_running());
        }
    }

    #[test]
    fn rumble_waits_for_duration() {
        let clock = VirtualClock::new();
        let mut p = ComboPlayer::new(combo(
            vec![
                ComboStep::Rumble {
                    left: 255,
                    right: 128,
                    left_trigger: 0,
                    right_trigger: 0,
                    duration_ms: 200,
                },
                ComboStep::PressButton { code: "A".into() },
            ],
            1,
        ));
        p.start(clock.now_ms());
        assert_eq!(p.update(clock.now_ms()).len(), 1);
        clock.advance(199);
        assert!(p.update(clock.now_ms()).is_empty());
        clock.advance(1);
        assert_eq!(p.update(clock.now_ms()).len(), 1);
    }

    #[test]
    fn validation_rejects_bad_steps() {
        assert!(combo(vec![ComboStep::Pause { ms: 60_001 }], 1)
            .validate()
            .is_err());
        assert!(combo(vec![ComboStep::PressKey { code: "R".into() }], 1)
            .validate()
            .is_err());
        assert!(combo(vec![], 1).validate().is_err());
    }
}
