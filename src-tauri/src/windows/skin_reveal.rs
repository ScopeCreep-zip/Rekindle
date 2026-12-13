//! Bound the wait for the current document to commit its skin.

use std::time::{Duration, Instant};

pub(super) const LOAD_LIMIT: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Show {
    First,
    Background,
    Raise,
    InPlace,
}

impl Show {
    pub(super) fn for_document(visible: bool, minimized: bool) -> Option<Self> {
        (visible || minimized).then_some(Self::InPlace)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SkinRevealEffect {
    Wait,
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
            // A document load must preserve a first show or an explicit raise.
            if (show == Show::Raise && *pending != Show::First)
                || (*pending == Show::InPlace && show != Show::InPlace)
            {
                *pending = show;
            }
            return None;
        }
        let end = now + LOAD_LIMIT;
        self.pending = Some((end, show));
        Some(end)
    }

    #[cfg(test)]
    pub(super) fn pending_reveal(&self) -> bool {
        self.pending_show().is_some()
    }

    #[cfg(any(target_os = "linux", test))]
    pub(super) fn pending_show(&self) -> Option<Show> {
        self.pending
            .map(|(_, show)| show)
            .filter(|show| *show != Show::InPlace)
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
        let Some((end, show)) = self.pending else {
            return SkinRevealEffect::Wait;
        };
        let effect = if self.failed {
            SkinRevealEffect::Failed(show)
        } else if self.ready_before(end) {
            SkinRevealEffect::Skinned(show)
        } else if now >= end {
            self.failed = true;
            SkinRevealEffect::RevealAndReportTimeout(show)
        } else {
            return SkinRevealEffect::Wait;
        };
        self.pending = None;
        effect
    }
}

#[cfg(test)]
#[path = "skin_reveal_tests.rs"]
mod tests;
