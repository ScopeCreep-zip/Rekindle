//! A withdrawal ends membership and publishes its event once. A community
//! window that hydrates afterwards reads the last view from the Host
//! (ADR 0013). The view lasts until re-join or the end of the session.

use std::collections::BTreeSet;

use rekindle_types::dto::community::CommunityView;

use super::CommunityStore;

impl CommunityStore {
    pub(in crate::host) fn keep_withdrawn(&self, view: CommunityView) {
        self.withdrawn.lock().insert(view.id.clone(), view);
    }

    pub(in crate::host) fn withdrawn_ids(&self) -> BTreeSet<String> {
        self.withdrawn.lock().keys().cloned().collect()
    }

    pub(crate) fn is_withdrawn(&self, community: &str) -> bool {
        self.withdrawn.lock().contains_key(community)
    }

    /// Whether a channel remains in the snapshot after its join was withdrawn.
    pub(crate) fn is_withdrawn_channel(&self, channel: &str) -> bool {
        self.withdrawn
            .lock()
            .values()
            .any(|view| view.channels.iter().any(|entry| entry.id == channel))
    }

    /// Include retained views after the async reads. A withdrawal during
    /// those reads replaces its live view in the snapshot.
    pub(in crate::host) fn append_withdrawn_views(&self, views: &mut Vec<CommunityView>) {
        let held = self.map().read();
        let withdrawn = self.withdrawn.lock();
        views.retain(|view| held.contains_key(&view.id) || !withdrawn.contains_key(&view.id));
        views.extend(
            withdrawn
                .values()
                .filter(|view| !held.contains_key(&view.id))
                .cloned(),
        );
    }
}
