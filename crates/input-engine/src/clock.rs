//! Абстракция времени для детерминированных тестов активаторов/комбо.

use std::cell::Cell;
use std::time::Instant;

pub trait Clock {
    fn now_ms(&self) -> u64;
}

/// Системные часы на монотонном таймере (`Instant`): значение никогда не
/// идёт назад при переводах wall clock. Аудит 2026-12-10: раньше был
/// `SystemTime` (epoch), и шаг часов назад замораживал все дедлайны
/// активаторов/комбо в движке. Значения — миллисекунды от создания часов,
/// не epoch: для дедлайнов и длительностей этого достаточно.
#[derive(Debug)]
pub struct SystemClock {
    start: Instant,
}

impl Default for SystemClock {
    fn default() -> Self {
        Self {
            start: Instant::now(),
        }
    }
}

impl Clock for SystemClock {
    fn now_ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }
}

/// Управляемые часы для тестов.
#[derive(Debug, Default)]
pub struct VirtualClock {
    ms: Cell<u64>,
}

impl VirtualClock {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn advance(&self, delta_ms: u64) {
        self.ms.set(self.ms.get().saturating_add(delta_ms));
    }
}

impl Clock for VirtualClock {
    fn now_ms(&self) -> u64 {
        self.ms.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn virtual_clock_advances() {
        let c = VirtualClock::new();
        assert_eq!(c.now_ms(), 0);
        c.advance(150);
        assert_eq!(c.now_ms(), 150);
        c.advance(50);
        assert_eq!(c.now_ms(), 200);
    }

    #[test]
    fn virtual_clock_saturates_instead_of_overflowing() {
        // Аудит 2026-12-10: `get() + delta` паниковал в debug около u64::MAX.
        let c = VirtualClock::new();
        c.advance(u64::MAX);
        assert_eq!(c.now_ms(), u64::MAX);
        c.advance(1);
        assert_eq!(c.now_ms(), u64::MAX);
    }

    #[test]
    fn system_clock_is_monotonic() {
        let c = SystemClock::default();
        let a = c.now_ms();
        let b = c.now_ms();
        assert!(b >= a);
    }
}
