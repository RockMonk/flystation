//! Активаторы: single/double/triple/long/start-press/release-press.
//!
//! Чистый конечный автомат без I/O: вызывающий код передаёт текущее
//! состояние кнопки и время (`now_ms`) на каждый кадр. Одиночное
//! нажатие (Single) срабатывает только после истечения окна ожидания
//! двойного нажатия, поэтому `update` нужно вызывать и на кадрах без
//! изменения кнопки. Тесты — на [`crate::clock::VirtualClock`].

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ActivatorKind {
    /// Сразу при нажатии (поведение обычной кнопки, по умолчанию).
    #[default]
    Start,
    /// Одно нажатие: срабатывает при отпускании + истечении окна.
    Single,
    /// Двойное нажатие в пределах окна.
    Double,
    /// Тройное нажатие в пределах окна.
    Triple,
    /// Длинное нажатие: срабатывает один раз при достижении порога.
    Long,
    /// При отпускании после нажатия.
    Release,
}

fn default_window_ms() -> u64 {
    300
}

fn default_long_ms() -> u64 {
    500
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivatorConfig {
    #[serde(default)]
    pub kind: ActivatorKind,
    /// Окно для Single/Double/Triple, мс.
    #[serde(default = "default_window_ms")]
    pub window_ms: u64,
    /// Порог длинного нажатия, мс.
    #[serde(default = "default_long_ms")]
    pub long_ms: u64,
}

impl Default for ActivatorConfig {
    fn default() -> Self {
        Self {
            kind: ActivatorKind::Start,
            window_ms: default_window_ms(),
            long_ms: default_long_ms(),
        }
    }
}

impl ActivatorConfig {
    pub fn is_valid(&self) -> bool {
        self.window_ms > 0 && self.window_ms <= 5000 && self.long_ms > 0 && self.long_ms <= 10000
    }
}

#[derive(Debug, Clone)]
pub struct Activator {
    cfg: ActivatorConfig,
    prev_pressed: bool,
    pressed_since: Option<u64>,
    press_count: u32,
    window_started_at: u64,
    long_fired: bool,
    single_deadline: Option<u64>,
}

impl Activator {
    pub fn new(cfg: ActivatorConfig) -> Self {
        Self {
            cfg,
            prev_pressed: false,
            pressed_since: None,
            press_count: 0,
            window_started_at: 0,
            long_fired: false,
            single_deadline: None,
        }
    }

    pub fn config(&self) -> ActivatorConfig {
        self.cfg
    }

    pub fn reset(&mut self) {
        self.prev_pressed = false;
        self.pressed_since = None;
        self.press_count = 0;
        self.window_started_at = 0;
        self.long_fired = false;
        self.single_deadline = None;
    }

    /// Обработать кадр. Возвращает true ровно на том кадре, где
    /// активатор сработал (импульс; удержание цели — забота движка).
    pub fn update(&mut self, pressed: bool, now_ms: u64) -> bool {
        let press_edge = pressed && !self.prev_pressed;
        let release_edge = !pressed && self.prev_pressed;
        if press_edge {
            self.pressed_since = Some(now_ms);
            self.long_fired = false;
        }
        let mut fired = false;
        match self.cfg.kind {
            ActivatorKind::Start => {
                fired = press_edge;
            }
            ActivatorKind::Release => {
                fired = release_edge;
            }
            ActivatorKind::Single => {
                if press_edge {
                    self.single_deadline = None;
                }
                if release_edge {
                    self.single_deadline = Some(now_ms.saturating_add(self.cfg.window_ms));
                }
                if !pressed {
                    if let Some(deadline) = self.single_deadline {
                        if now_ms >= deadline {
                            fired = true;
                            self.single_deadline = None;
                        }
                    }
                }
            }
            ActivatorKind::Double | ActivatorKind::Triple => {
                let target = if self.cfg.kind == ActivatorKind::Double {
                    2
                } else {
                    3
                };
                if press_edge {
                    if self.press_count == 0
                        || now_ms.saturating_sub(self.window_started_at) > self.cfg.window_ms
                    {
                        self.press_count = 1;
                        self.window_started_at = now_ms;
                    } else {
                        self.press_count += 1;
                    }
                    if self.press_count >= target {
                        fired = true;
                        self.press_count = 0;
                    }
                }
            }
            ActivatorKind::Long => {
                if pressed && !self.long_fired {
                    if let Some(since) = self.pressed_since {
                        if now_ms.saturating_sub(since) >= self.cfg.long_ms {
                            fired = true;
                            self.long_fired = true;
                        }
                    }
                }
            }
        }
        if release_edge {
            self.pressed_since = None;
        }
        self.prev_pressed = pressed;
        fired
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::{Clock, VirtualClock};

    fn cfg(kind: ActivatorKind) -> ActivatorConfig {
        ActivatorConfig {
            kind,
            ..ActivatorConfig::default()
        }
    }

    fn at(clock: &VirtualClock, a: &mut Activator, pressed: bool) -> bool {
        a.update(pressed, clock.now_ms())
    }

    #[test]
    fn start_fires_on_press_edge_only() {
        let clock = VirtualClock::new();
        let mut a = Activator::new(cfg(ActivatorKind::Start));
        assert!(!at(&clock, &mut a, false));
        assert!(at(&clock, &mut a, true));
        clock.advance(50);
        assert!(!at(&clock, &mut a, true));
        assert!(!at(&clock, &mut a, false));
    }

    #[test]
    fn release_fires_on_release_edge() {
        let clock = VirtualClock::new();
        let mut a = Activator::new(cfg(ActivatorKind::Release));
        assert!(!at(&clock, &mut a, true));
        clock.advance(80);
        assert!(at(&clock, &mut a, false));
        assert!(!at(&clock, &mut a, false));
    }

    #[test]
    fn single_fires_after_window_expires() {
        let clock = VirtualClock::new();
        let mut a = Activator::new(cfg(ActivatorKind::Single));
        assert!(!at(&clock, &mut a, true));
        clock.advance(50);
        assert!(!at(&clock, &mut a, false));
        clock.advance(299);
        assert!(!at(&clock, &mut a, false));
        clock.advance(1);
        assert!(at(&clock, &mut a, false));
        assert!(!at(&clock, &mut a, false));
    }

    #[test]
    fn double_fires_on_second_press_within_window() {
        let clock = VirtualClock::new();
        let mut a = Activator::new(cfg(ActivatorKind::Double));
        assert!(!at(&clock, &mut a, true));
        clock.advance(10);
        assert!(!at(&clock, &mut a, false));
        clock.advance(190);
        assert!(at(&clock, &mut a, true));
    }

    #[test]
    fn double_restarts_window_after_expiry() {
        let clock = VirtualClock::new();
        let mut a = Activator::new(cfg(ActivatorKind::Double));
        assert!(!at(&clock, &mut a, true));
        clock.advance(10);
        assert!(!at(&clock, &mut a, false));
        clock.advance(400);
        assert!(!at(&clock, &mut a, true));
        clock.advance(10);
        assert!(!at(&clock, &mut a, false));
        clock.advance(80);
        assert!(at(&clock, &mut a, true));
    }

    #[test]
    fn triple_fires_on_third_press() {
        let clock = VirtualClock::new();
        let mut a = Activator::new(cfg(ActivatorKind::Triple));
        assert!(!at(&clock, &mut a, true));
        clock.advance(10);
        assert!(!at(&clock, &mut a, false));
        clock.advance(90);
        assert!(!at(&clock, &mut a, true));
        clock.advance(10);
        assert!(!at(&clock, &mut a, false));
        clock.advance(90);
        assert!(at(&clock, &mut a, true));
    }

    #[test]
    fn long_fires_once_at_threshold() {
        let clock = VirtualClock::new();
        let mut a = Activator::new(cfg(ActivatorKind::Long));
        assert!(!at(&clock, &mut a, true));
        clock.advance(499);
        assert!(!at(&clock, &mut a, true));
        clock.advance(1);
        assert!(at(&clock, &mut a, true));
        clock.advance(100);
        assert!(!at(&clock, &mut a, true));
        assert!(!at(&clock, &mut a, false));
    }

    #[test]
    fn config_defaults_and_validation() {
        let c = ActivatorConfig::default();
        assert_eq!(c.kind, ActivatorKind::Start);
        assert_eq!(c.window_ms, 300);
        assert_eq!(c.long_ms, 500);
        assert!(c.is_valid());
        assert!(!ActivatorConfig { window_ms: 0, ..c }.is_valid());
    }
}
