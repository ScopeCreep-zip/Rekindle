//! The waiting room: who asks to be let in, and a moderator's answer.
//!
//! A decision is a `MemberApproved` or `MemberRejected` entry and nothing
//! more. It records what was decided and grants no access: every peer
//! validates it independently. The member claims its own registry slot when
//! it joins, and gets the key from its invite, or by `RequestMek` gossip when
//! the invite is stale (join step 10).

use std::future::{ready, Future};

use rekindle_governance_runtime::admission;
use rekindle_ipc::protocol::community::lifecycle::{
    CommunityApprove, CommunityPendingMembers, CommunityReject,
};
use rekindle_ipc::protocol::{Answer, Handle};
use rekindle_types::dto::community_acts::{AdmissionKind, WaitingMember, WaitingRoom};
use rekindle_types::governance::AdmissionMode;

use super::Communities;
use crate::daemon::dispatch::runtime_refused;

impl Handle<CommunityApprove> for Communities<'_> {
    async fn handle(&self, r: CommunityApprove) -> Answer<CommunityApprove> {
        let community = self.anchor(&r.anchor)?;
        admission::approve_member(&self.governance(), &community, &r.member_pseudonym)
            .await
            .map_err(|e| runtime_refused(&e, "approve"))
    }
}

impl Handle<CommunityReject> for Communities<'_> {
    async fn handle(&self, r: CommunityReject) -> Answer<CommunityReject> {
        let community = self.anchor(&r.anchor)?;
        // An empty reason is no reason: the entry carries none.
        let reason = (!r.reason.is_empty()).then_some(r.reason.as_str());
        admission::reject_member(&self.governance(), &community, &r.member_pseudonym, reason)
            .await
            .map_err(|e| runtime_refused(&e, "reject"))
    }
}

impl Handle<CommunityPendingMembers> for Communities<'_> {
    fn handle(
        &self,
        r: CommunityPendingMembers,
    ) -> impl Future<Output = Answer<CommunityPendingMembers>> + Send {
        ready(self.anchor(&r.anchor).map(|community| {
            let governance = self.governance();
            WaitingRoom {
                mode: match admission::admission_mode(&governance, &community) {
                    AdmissionMode::Open => AdmissionKind::Open,
                    AdmissionMode::ApprovalRequired => AdmissionKind::ApprovalRequired,
                },
                pending: admission::pending_members(&governance, &community)
                    .into_iter()
                    .map(|p| WaitingMember {
                        pseudonym_hex: p.pseudonym_hex,
                        display_name: p.display_name,
                        lamport: p.stamp.lamport,
                    })
                    .collect(),
            }
        }))
    }
}
