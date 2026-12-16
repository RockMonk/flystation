//! Combos/macros: press/release/pause/rumble/break, loops. Implementation — Phase 4.
//!
//! A pure player without I/O: the engine starts a combo on a button press,
//! calls `update(now_ms)` on every frame, and applies the returned
//! events to the virtual pad, keyboard, mouse, and rumble.
//! Time is passed explicitly — tests are deterministic on VirtualClock.

use serde::{Deserialize, Serialize};

/// Unified combo limits (P1): `Combo::validate`, the UI, and macro recording
/// take them from here rather than from scattered literals. These are the
/// validation maxima: repeats — up to 1000, pause — up to 60000 ms; the UI
/// sliders are already capped at 100 and 10000 ms, manual input — at these maxima.
pub const MAX_COMBO_REPEAT: u32 = 1000;
pub const MAX_COMBO_PAUSE_MS: u64 = 60_000;

/// Side of an analog input/output (stick or trigger).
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
    /// Absolute position of the virtual stick (motion recording).
    Stick {
        side: Side,
        x: i16,
        y: i16,
    },
    /// Absolute value of the virtual trigger (0..255).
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
    /// How many times to run the steps: 1 — once, 0 — infinitely (until Break/stop).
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
                // Analog steps: ranges are enforced by the types (i16/u8).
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

    /// Process a frame: return all events whose time has come.
    /// Pause and Rumble with a duration suspend the following steps.
    /// At most one pass through the steps is executed per call: repetition
    /// (`repeat = 0` — infinite) continues on subsequent frames,
    /// not within a single call — otherwise a combo of only instantaneous
    /// steps with `repeat = 0` would never return control (P0).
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
                // Pass complete: the next pass happens on the next frame.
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
        // One pass through the steps per call: the second pass happens on the next frame.
        assert_eq!(p.update(clock.now_ms()).len(), 1);
        assert!(p.is_running());
        assert_eq!(p.update(clock.now_ms()).len(), 1);
        assert!(!p.is_running());
    }

    #[test]
    fn infinite_repeat_of_instant_steps_is_bounded_per_update() {
        // P0: a combo of only instantaneous steps with repeat = 0 used to
        // spin the while loop inside a single update and never return.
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
