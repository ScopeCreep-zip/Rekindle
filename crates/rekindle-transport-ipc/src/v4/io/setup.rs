//! How long each stage of one connection's setup took, reported once.
//!
//! Between the handshake and the first frame each end creates its arena,
//! its channels and its I/O threads, on its own schedule: the other end's
//! heartbeat is already running. This is the slow end's own account of
//! where the time went.
//!
//! The record reads no clock: whoever runs the setup says when each stage
//! ended.

use std::time::Duration;

use crate::v4::clock::Instant;

/// A setup slower than this is reported as a warning; a faster one at
/// debug.
const SLOW: Duration = Duration::from_millis(100);

/// The stages of one end's setup, in order, with how long each took.
pub(crate) struct SetupClock {
    /// Which end: for the report.
    end: &'static str,
    started: Instant,
    last: Instant,
    stages: Vec<(&'static str, Duration)>,
}

impl SetupClock {
    /// For a setup that starts at `now`.
    #[must_use]
    pub fn start(end: &'static str, now: Instant) -> Self {
        Self { end, started: now, last: now, stages: Vec::with_capacity(8) }
    }

    /// The stage `name` ended at `now`: it took the time since the stage
    /// before it ended.
    pub fn stage(&mut self, name: &'static str, now: Instant) {
        self.stages.push((name, now.saturating_duration_since(self.last)));
        self.last = now;
    }

    /// How long the setup has taken up to its last stage.
    #[must_use]
    pub fn total(&self) -> Duration {
        self.last.saturating_duration_since(self.started)
    }

    /// Whether the setup took long enough to be worth a warning.
    #[must_use]
    pub fn is_slow(&self) -> bool {
        self.total() > SLOW
    }

    /// The setup is complete: report it.
    pub fn finish(self, conn_id: u64) {
        let total = self.total();
        if self.is_slow() {
            tracing::warn!(end = self.end, conn_id, ?total, stages = ?self.stages, "connection setup was slow");
        } else {
            tracing::debug!(end = self.end, conn_id, ?total, stages = ?self.stages, "connection set up");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn each_stage_is_timed_from_the_end_of_the_one_before() {
        let start = Instant::from_nanos(1_000);
        let mut clock = SetupClock::start("test", start);
        clock.stage("first", start + 10 * MS);
        clock.stage("second", start + 10 * MS);
        clock.stage("third", start + 35 * MS);
        assert_eq!(clock.stages, [("first", 10 * MS), ("second", Duration::ZERO), ("third", 25 * MS)]);
        assert_eq!(clock.total(), 35 * MS);
    }

    #[test]
    fn a_setup_is_slow_only_beyond_the_threshold() {
        let start = Instant::from_nanos(1_000);
        let mut clock = SetupClock::start("test", start);
        clock.stage("all of it", start + SLOW);
        assert!(!clock.is_slow());
        clock.stage("one more nanosecond", start + SLOW + Duration::from_nanos(1));
        assert!(clock.is_slow());
    }

    #[test]
    fn a_stage_that_ends_before_the_last_one_took_no_time() {
        let start = Instant::from_nanos(1_000);
        let mut clock = SetupClock::start("test", start + 10 * MS);
        clock.stage("earlier than the start", start);
        assert_eq!(clock.stages, [("earlier than the start", Duration::ZERO)]);
    }
}
