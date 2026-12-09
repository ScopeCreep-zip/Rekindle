//! Desktop presentation policy for the Host's review lifecycle.

use std::collections::HashMap;

use rekindle_types::intent::IntentId;
use rekindle_types::subscription_events::{CallEvent, SubscriptionEvent};

/// Native work requested by a review lifecycle event.
pub enum Update {
    /// An unanswered review should be brought forward on the buddy list.
    RaiseBuddyList {
        hold_id: IntentId,
        intent_id: IntentId,
    },
    /// A review may have settled. Consult the current queues before returning.
    Reconcile,
}

impl Update {
    /// Window-initiated reviews are returned to their caller by the gate.
    /// Only a live backend hold can ask the shell to raise the buddy list.
    #[must_use]
    pub fn for_event(event: &SubscriptionEvent) -> Option<Self> {
        match event {
            SubscriptionEvent::IntentPending {
                review,
                hold_id: Some(hold_id),
            } => Some(Self::RaiseBuddyList {
                hold_id: *hold_id,
                intent_id: review.intent_id,
            }),
            SubscriptionEvent::HeldReviews(_)
            | SubscriptionEvent::Call(
                CallEvent::Connected { .. }
                | CallEvent::Declined { .. }
                | CallEvent::Ended { .. }
                | CallEvent::Missed { .. }
                | CallEvent::TimedOut { .. },
            ) => Some(Self::Reconcile),
            _ => None,
        }
    }
}

/// The window displaced by buddy-list reviews. The shell supplies native
/// focus and lifetime facts and uses this policy to decide when to return.
#[derive(Default)]
pub struct ReviewFocus {
    origin: Option<String>,
    rings: HashMap<String, u64>,
}

impl ReviewFocus {
    pub fn ring(&mut self, call_id: String, expires_at_ms: u64) {
        self.rings.insert(call_id, expires_at_ms);
    }

    /// Whether the signaling engine's request can still surface Buddy.
    #[must_use]
    pub fn ring_pending(
        &self,
        call_id: &str,
        now: u64,
        incoming: impl FnOnce(&str) -> bool,
    ) -> bool {
        self.rings
            .get(call_id)
            .is_some_and(|until| *until > now && incoming(call_id))
    }

    pub fn discard_return(&mut self) {
        self.origin = None;
    }

    /// Keep only rings whose deadline and signaling state still permit an answer.
    pub fn rings_waiting(&mut self, now: u64, incoming: impl Fn(&str) -> bool) -> bool {
        self.rings.retain(|id, until| *until > now && incoming(id));
        !self.rings.is_empty()
    }

    /// Capture the last app window the user was working in. A second
    /// review raised over the buddy list keeps the original return target.
    pub fn raised(&mut self, displaced: Option<String>) {
        if displaced.is_some() {
            self.origin = displaced;
        }
    }

    pub fn closed(&mut self, label: &str) {
        if self.origin.as_deref() == Some(label) {
            self.origin = None;
        }
    }

    /// Keep the target until the shell can actually reveal it. Another
    /// review can arrive while a skin window waits for its document.
    #[must_use]
    pub fn return_target(&self, review_waiting: bool) -> Option<&str> {
        if review_waiting {
            None
        } else {
            self.origin.as_deref()
        }
    }

    /// Consume the pending return only when the native reveal can use it.
    pub fn returning_to(&mut self, label: &str, review_waiting: bool) -> bool {
        if self.return_target(review_waiting) == Some(label) {
            self.origin = None;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
#[path = "review_focus_tests.rs"]
mod tests;
