//! Wall-clock time, read in one place and passed in everywhere else.
//!
//! No function here returns the time: a caller holds a [`Clock`]. The process
//! makes one [`SystemClock`] where it starts and hands it to the node, which
//! owns the time from there. `cargo xtask check-wall-clock` fails on any other
//! read.

use std::time::{SystemTime, UNIX_EPOCH};

/// Wall-clock time as the engines and the Host read it (plan C9.2): the
/// production [`SystemClock`], or a simulated clock, so a seeded run fixes
/// every timestamp the code writes or compares.
pub trait Clock: Send + Sync {
    /// Milliseconds since the UNIX epoch.
    fn now_ms(&self) -> u64;

    /// Seconds since the UNIX epoch.
    fn now_secs(&self) -> u64 {
        self.now_ms() / 1000
    }

    /// [`now_ms`](Self::now_ms) as `i64`, for `SQLite` columns.
    fn now_ms_i64(&self) -> i64 {
        i64::try_from(self.now_ms()).unwrap_or(i64::MAX)
    }
}

/// The system's wall clock. A process makes one, where it starts.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    /// Zero if the system's clock is set before the epoch.
    #[allow(
        clippy::disallowed_methods,
        reason = "the one SystemTime::now call in the workspace"
    )]
    fn now_ms(&self) -> u64 {
        let since_epoch = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        u64::try_from(since_epoch.as_millis()).unwrap_or(u64::MAX)
    }
}

#[cfg(test)]
#[path = "time_tests.rs"]
mod tests;
