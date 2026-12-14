//! A refused join's community as this user held it just before the Host
//! withdrew the join (defect 160): kept in memory only, from the moment
//! the refusal is applied until the withdrawal's `JoinWithdrawn` takes it
//! (`HoldEnd::event`), so a window that never read the community's row can
//! lay it out as it was. Nothing here is written to disk or logged.

use rekindle_types::dto::community::WithdrawnCommunity;

use super::CommunityStore;

impl CommunityStore {
    /// Keep `held` as `community_id`'s view at its withdrawal, in place of
    /// any earlier one.
    pub(crate) fn keep_withdrawn(&self, community_id: &str, held: WithdrawnCommunity) {
        self.withdrawn.lock().insert(community_id.to_owned(), held);
    }

    /// `community_id`'s view at its withdrawal, taken: the withdrawal's
    /// event carries it from here on.
    pub(crate) fn take_withdrawn(&self, community_id: &str) -> Option<WithdrawnCommunity> {
        self.withdrawn.lock().remove(community_id)
    }
}
