//! When a session is saved. The first change starts the clock and later ones
//! join it, so constant use can never postpone a save, and a session is
//! written at most once an [`INTERVAL`].

use std::time::Duration;

use tokio::time::Instant;

/// The time between two saves of one session. A save writes one row.
pub(super) const INTERVAL: Duration = Duration::from_secs(1);

/// The most times the wait after a failed save doubles: about a minute.
const MAX_DOUBLINGS: u32 = 6;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum State {
    #[default]
    Clean,
    Dirty {
        due: Instant,
    },
    Saving {
        /// It changed while it was being written.
        again: bool,
        /// How many saves failed before this one.
        failed: u32,
    },
    Backoff {
        due: Instant,
        failed: u32,
    },
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Saver {
    state: State,
    last_started: Option<Instant>,
}

impl Saver {
    pub(super) fn changed(&mut self, now: Instant) {
        match &mut self.state {
            State::Clean => {
                self.state = State::Dirty {
                    due: self.next_allowed(now),
                };
            }
            State::Saving { again, .. } => *again = true,
            State::Dirty { .. } | State::Backoff { .. } => {}
        }
    }

    /// When to save; `None` while there is nothing to save or a save runs.
    pub(super) const fn due(&self) -> Option<Instant> {
        match self.state {
            State::Dirty { due } | State::Backoff { due, .. } => Some(due),
            State::Clean | State::Saving { .. } => None,
        }
    }

    pub(super) fn started(&mut self, now: Instant) {
        let failed = match self.state {
            State::Backoff { failed, .. } => failed,
            State::Clean | State::Dirty { .. } | State::Saving { .. } => 0,
        };
        self.last_started = Some(now);
        self.state = State::Saving {
            again: false,
            failed,
        };
    }

    pub(super) fn finished(&mut self, now: Instant, saved: bool) {
        let State::Saving { again, failed } = self.state else {
            return;
        };
        self.state = match (saved, again) {
            (true, false) => State::Clean,
            (true, true) => State::Dirty {
                due: self.next_allowed(now),
            },
            (false, _) => State::Backoff {
                due: now + INTERVAL * 2_u32.pow(failed.min(MAX_DOUBLINGS)),
                failed: failed.saturating_add(1),
            },
        };
    }

    fn next_allowed(&self, now: Instant) -> Instant {
        self.last_started
            .map_or(now, |last| (last + INTERVAL).max(now))
    }
}

#[cfg(test)]
#[path = "saver_tests.rs"]
mod tests;
