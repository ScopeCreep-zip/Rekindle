//! Bound the wait for the first document to commit its skin.

use std::time::{Duration, Instant};

pub(super) const LOAD_LIMIT: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Show {
    First,
    Raise,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SkinRevealEffect {
    Wait,
    Skipped,
    Skinned(Show),
    RevealAndReportTimeout(Show),
    Failed(Show),
}

#[derive(Default)]
pub(super) struct SkinRevealGate {
    committed: Option<(String, Instant)>,
    pending: Option<(Instant, Show)>,
    failed: bool,
}

impl SkinRevealGate {
    /// Returns a deadline only for the first request in a pending reveal.
    pub(super) fn request(&mut self, now: Instant, show: Show) -> Option<Instant> {
        if let Some((_, pending)) = &mut self.pending {
            if show == Show::Raise {
                *pending = show;
            }
            return None;
        }
        let end = now + LOAD_LIMIT;
        self.pending = Some((end, show));
        Some(end)
    }

    pub(super) fn pending(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) fn pending_show(&self) -> Option<Show> {
        self.pending.map(|(_, show)| show)
    }

    pub(super) fn failed(&self) -> bool {
        self.failed
    }

    fn ready_before(&self, deadline: Instant) -> bool {
        self.committed
            .as_ref()
            .is_some_and(|(_, rendered)| *rendered < deadline)
    }

    pub(super) fn commit(&mut self, href: String, now: Instant) {
        if !self.committed_to(&href) {
            self.committed = Some((href, now));
        }
    }

    pub(super) fn committed_to(&self, href: &str) -> bool {
        self.committed
            .as_ref()
            .is_some_and(|(shown, _)| shown == href)
    }

    pub(super) fn new_document(&mut self) {
        self.committed = None;
        self.failed = false;
    }

    pub(super) fn poll(&mut self, now: Instant) -> SkinRevealEffect {
        self.poll_with(now, Some)
    }

    pub(super) fn poll_with(
        &mut self,
        now: Instant,
        permit: impl FnOnce(Show) -> Option<Show>,
    ) -> SkinRevealEffect {
        let Some((end, show)) = self.pending else {
            return SkinRevealEffect::Wait;
        };
        if !self.failed && !self.ready_before(end) && now < end {
            return SkinRevealEffect::Wait;
        }
        self.pending = None;
        let Some(show) = permit(show) else {
            return SkinRevealEffect::Skipped;
        };
        if self.failed {
            SkinRevealEffect::Failed(show)
        } else if self.ready_before(end) {
            SkinRevealEffect::Skinned(show)
        } else {
            self.failed = true;
            SkinRevealEffect::RevealAndReportTimeout(show)
        }
    }
}

#[cfg(test)]
#[path = "skin_reveal_tests.rs"]
mod tests;
