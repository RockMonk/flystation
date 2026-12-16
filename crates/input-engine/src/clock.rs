//! Time abstraction for deterministic tests of activators/combos.

use std::cell::Cell;
use std::time::Instant;

pub trait Clock {
    fn now_ms(&self) -> u64;
}

/// System clock based on a monotonic timer (`Instant`): the value never
/// goes backwards when the wall clock is adjusted. Audit 2026-12-10: it used
/// to be `SystemTime` (epoch), and stepping the clock backwards froze all
/// activator/combo deadlines in the engine. Values are milliseconds since the
/// clock was created, not epoch: that is enough for deadlines and durations.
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

/// Controllable clock for tests.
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
        // Audit 2026-12-10: `get() + delta` panicked in debug builds near u64::MAX.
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
