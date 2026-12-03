use std::time::{SystemTime, UNIX_EPOCH};

/// The tolerance for a host clock that is a few minutes behind Discord. A
/// message sent just before a deadline is not late, and a claimed turn keeps
/// the same tolerance (R5 participant S7).
pub(crate) const CLOCK_SKEW_SECS: i64 = 600;

/// Injected clock for engine and delivery tests.
pub trait Clock: Send + Sync {
    fn now(&self) -> i64;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs() as i64)
            .unwrap_or(0)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct FixedClock(pub i64);

impl Clock for FixedClock {
    fn now(&self) -> i64 {
        self.0
    }
}
