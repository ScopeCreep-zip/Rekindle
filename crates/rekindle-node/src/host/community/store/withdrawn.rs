//! Withdrawn joins, kept for the session (plan JW, ADR 0013).
//!
//! A withdrawal drops the community's entry and publishes
//! `MembershipEvent::JoinWithdrawn` once. A community window that loads
//! after the drop (Linux #84 `join-withdrawn`: the withdrawal landed 2.3 s
//! after unlock, while the window opened) would find neither the row nor
//! the event, since a new window hydrates and nothing is replayed. So the
//! Host keeps the community's last view, marked withdrawn, and lists it
//! at load for the rest of the session, until a re-join installs the
//! community again or the session ends.

use rekindle_types::dto::community::{CommunityView, CommunityWithdrawalView, KeyStatus};

use super::CommunityStore;

impl CommunityStore {
    /// Keep `view` as a withdrawn join's last view, marked `withdrawal`.
    /// The live state it no longer has goes with it: no catch-up, no key
    /// wait.
    pub fn keep_withdrawn(&self, mut view: CommunityView, withdrawal: CommunityWithdrawalView) {
        view.withdrawn = Some(withdrawal);
        view.catch_up = None;
        view.key_status = KeyStatus::default();
        self.withdrawn.lock().insert(view.id.clone(), view);
    }

    /// Forget a kept withdrawn join: its withdrawal failed, or a re-join
    /// installs the community again.
    pub fn forget_withdrawn(&self, community_id: &str) {
        self.withdrawn.lock().remove(community_id);
    }

    /// The kept withdrawn joins whose community the session no longer
    /// holds, by id.
    #[must_use]
    pub fn withdrawn_views(&self) -> Vec<CommunityView> {
        let held = self.map().read();
        self.withdrawn
            .lock()
            .values()
            .filter(|view| !held.contains_key(&view.id))
            .cloned()
            .collect()
    }
}
