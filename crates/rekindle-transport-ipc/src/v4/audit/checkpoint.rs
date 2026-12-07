//! Checkpoint cadence.

use std::time::Duration;

use crate::v4::clock::Instant;

/// Checkpoint emission configuration.
#[derive(Debug, Clone, Copy)]
pub struct CheckpointConfig {
    /// Packets chained before a checkpoint is due; 0 makes one due after
    /// every packet.
    pub max_frames: u64,
    /// How long chained packets wait for a checkpoint when fewer than
    /// `max_frames` follow.
    pub max_interval_ms: u64,
}

impl Default for CheckpointConfig {
    fn default() -> Self {
        Self { max_frames: 1024, max_interval_ms: 50 }
    }
}

/// When the next checkpoint of a chain is due, and its number.
pub struct CheckpointTracker {
    config: CheckpointConfig,
    frames_since_last: u64,
    /// When the oldest packet not yet covered by a checkpoint was chained.
    oldest_uncovered: Option<Instant>,
    next_seq: u64,
}

impl CheckpointTracker {
    #[must_use]
    pub fn new(config: CheckpointConfig) -> Self {
        Self { config, frames_since_last: 0, oldest_uncovered: None, next_seq: 0 }
    }

    /// A packet was chained at `now`.
    pub(crate) fn frame_processed(&mut self, now: Instant) {
        self.frames_since_last += 1;
        self.oldest_uncovered.get_or_insert(now);
    }

    /// Whether a checkpoint is due at `now`: `max_frames` packets are
    /// uncovered, or one has been for `max_interval_ms`.
    #[must_use]
    pub(crate) fn is_due(&self, now: Instant) -> bool {
        self.frames_since_last > 0
            && (self.frames_since_last >= self.config.max_frames
                || self.oldest_uncovered.is_some_and(|since| now.saturating_duration_since(since) >= self.interval()))
    }

    /// How long a chained packet waits for its checkpoint at most.
    #[must_use]
    pub fn interval(&self) -> Duration {
        Duration::from_millis(self.config.max_interval_ms)
    }

    /// A checkpoint was emitted; its number.
    pub fn checkpoint_emitted(&mut self) -> u64 {
        self.frames_since_last = 0;
        self.oldest_uncovered = None;
        let seq = self.next_seq;
        self.next_seq += 1;
        seq
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: Instant = Instant::from_nanos(1_000);
    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn a_checkpoint_is_due_by_count_whatever_the_age() {
        let mut tracker = CheckpointTracker::new(CheckpointConfig { max_frames: 2, max_interval_ms: 60_000 });
        assert!(!tracker.is_due(START));
        tracker.frame_processed(START);
        assert!(!tracker.is_due(START));
        tracker.frame_processed(START);
        assert!(tracker.is_due(START));
        assert_eq!((tracker.checkpoint_emitted(), tracker.is_due(START)), (0, false));
        assert_eq!(tracker.checkpoint_emitted(), 1);
    }

    #[test]
    fn a_checkpoint_is_due_by_the_age_of_the_oldest_uncovered_packet() {
        let mut tracker = CheckpointTracker::new(CheckpointConfig { max_frames: 1000, max_interval_ms: 10 });
        tracker.frame_processed(START);
        // A later packet does not restart the wait of the first.
        tracker.frame_processed(START + 9 * MS);
        let just_short = (10 * MS).checked_sub(Duration::from_nanos(1)).expect("ten milliseconds are more than a nanosecond");
        assert!(!tracker.is_due(START + just_short));
        assert!(tracker.is_due(START + 10 * MS));
        // Covered: the next packet's wait starts with it.
        tracker.checkpoint_emitted();
        tracker.frame_processed(START + 50 * MS);
        assert!(!tracker.is_due(START + 59 * MS));
        assert!(tracker.is_due(START + 60 * MS));
    }

    #[test]
    fn nothing_uncovered_is_never_due() {
        let tracker = CheckpointTracker::new(CheckpointConfig { max_frames: 0, max_interval_ms: 0 });
        assert!(!tracker.is_due(START + 1000 * MS));
    }
}
