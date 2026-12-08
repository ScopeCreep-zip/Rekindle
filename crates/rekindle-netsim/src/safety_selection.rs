//! Veilid’s exact-depth predicate for ordinary sends and unpinned replies.

use super::{Network, RouteOrdering};

impl Network {
    /// Today's safety selections and unpinned replies require the same
    /// exact hop count and ordering. Every simulated API route is
    /// bidirectional, so it satisfies Veilid's directions predicate.
    pub(crate) fn select_safety(
        &self,
        node: usize,
        profile: &rekindle_types::config::SafetyProfile,
    ) {
        let ordering = match profile.sequencing {
            rekindle_types::config::SequencingPreference::NoPreference => RouteOrdering::Unordered,
            _ => RouteOrdering::Ordered,
        };
        let mut inner = self.inner.lock();
        let manual = inner.routes.iter().find(|(_, route)| {
            route.node == node
                && route.ordering == ordering
                && !route.published
                && route.hops == rekindle_types::config::SAFETY_ROUTE_HOP_COUNT
        });
        if let Some((id, _)) = manual {
            let event = format!("manual route selected for safety: {id}");
            inner.trace.push(node, event);
        }
    }

    pub(crate) fn select_pool_reply(
        &self,
        node: usize,
        profile: &rekindle_types::config::SafetyProfile,
    ) {
        self.select_safety(node, profile);
        if let Some(slot) = self.inner.lock().nodes.get_mut(node) {
            let released = slot
                .pool_reply_valid
                .is_none_or(|valid| valid.elapsed() >= crate::loopback::ROUTE_MIN_IDLE);
            if released {
                slot.pool_reply_valid = Some(tokio::time::Instant::now());
            }
        }
    }
}
