//! A withdrawal ends membership and publishes its event once. A community
//! window that hydrates afterwards reads the last view from the Host
//! (ADR 0013). The view lasts until re-join or the end of the session.

use rekindle_types::dto::community::CommunityView;

use super::CommunityStore;

impl CommunityStore {
    pub(in crate::host) fn keep_withdrawn(&self, view: CommunityView) {
        self.withdrawn.lock().insert(view.id.clone(), view);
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
