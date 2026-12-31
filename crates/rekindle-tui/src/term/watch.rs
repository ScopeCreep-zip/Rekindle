//! Following the terminal's own colours as the person changes them. The
//! terminal is asked again after its own notice, when the window has the
//! focus back, and when input resumes after a quiet spell; any number of
//! those inside one short window are one question. Nothing here wakes an
//! idle client: a wake is owed only while a question is due.

use std::time::Duration;

/// How long signals are gathered before the one question they cause. The
/// window opens at the first signal and later ones do not push it back.
pub const GATHER_FOR: Duration = Duration::from_millis(100);
/// Input after this much quiet may follow a change nobody reported.
pub const QUIET_AFTER: Duration = Duration::from_secs(30);

/// Why the colours may have changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    /// The terminal said its colours changed.
    Reported,
    /// The window has the focus again.
    FocusBack,
    /// The person did something.
    Input,
}

/// When the terminal is next asked. Time is handed in as the time since
/// the session opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Watch {
    due: Option<Duration>,
    last_input: Duration,
}

impl Watch {
    pub const fn new(now: Duration) -> Self {
        Self {
            due: None,
            last_input: now,
        }
    }

    /// Take `signal` at `now`.
    pub fn on(&mut self, signal: Signal, now: Duration) {
        let asks = match signal {
            Signal::Reported | Signal::FocusBack => true,
            Signal::Input => {
                let quiet = now.saturating_sub(self.last_input) >= QUIET_AFTER;
                self.last_input = now;
                quiet
            }
        };
        if asks && self.due.is_none() {
            self.due = Some(now.saturating_add(GATHER_FOR));
        }
    }

    /// When the loop must come back, if it must.
    pub const fn wake(&self) -> Option<Duration> {
        self.due
    }

    /// Whether the question is due at `now`. Answering yes spends it.
    pub fn due(&mut self, now: Duration) -> bool {
        match self.due {
            Some(due) if now >= due => {
                self.due = None;
                true
            }
            Some(_) | None => false,
        }
    }
}

#[cfg(test)]
#[path = "watch_tests.rs"]
mod tests;
