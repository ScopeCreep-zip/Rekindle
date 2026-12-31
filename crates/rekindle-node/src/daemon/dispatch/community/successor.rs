//! Successor communities (ADR 0011 "Successor community", plan E3.2
//! S7s.4): publish one, follow one, and the snapshot of those offered.

use std::future::{ready, Future};

use rekindle_ipc::protocol::community::lifecycle::{
    CommunityFollowSuccessor, CommunityPublishSuccessor, CommunitySuccessors,
};
use rekindle_ipc::protocol::{Answer, Handle};
use rekindle_types::id::PseudonymKey;

use super::lifecycle::not_joined;
use super::{conflict, Communities};

impl Handle<CommunityPublishSuccessor> for Communities<'_> {
    async fn handle(&self, r: CommunityPublishSuccessor) -> Answer<CommunityPublishSuccessor> {
        let community = self.anchor(&r.anchor)?;
        let continuing: Option<Vec<PseudonymKey>> = r.continuing.map(|keys| {
            keys.iter()
                .map(|key| PseudonymKey::from_hex_lossy(key))
                .collect()
        });
        let governance = self.governance();
        let created = Box::pin(governance.publish_successor(&community, continuing.as_deref()))
            .await
            .map_err(conflict)?;
        governance.activate(&created.anchor);
        Ok(created)
    }
}

/// Both links are re-checked, then the join runs; the old community is kept.
impl Handle<CommunityFollowSuccessor> for Communities<'_> {
    async fn handle(&self, r: CommunityFollowSuccessor) -> Answer<CommunityFollowSuccessor> {
        let community = self.anchor(&r.anchor)?;
        let governance = self.governance();
        let joined = Box::pin(governance.follow_successor(&community, &r.new_anchor))
            .await
            .map_err(not_joined)?;
        governance.activate(&joined.anchor);
        Ok(joined)
    }
}

impl Handle<CommunitySuccessors> for Communities<'_> {
    fn handle(
        &self,
        r: CommunitySuccessors,
    ) -> impl Future<Output = Answer<CommunitySuccessors>> + Send {
        ready(
            self.anchor(&r.anchor)
                .map(|community| self.governance().successor_snapshot(&community)),
        )
    }
}
