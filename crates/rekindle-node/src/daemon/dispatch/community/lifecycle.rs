//! Create a community, alone or with co-creators, join, leave, forget and
//! edit one.

use rekindle_ipc::protocol::community::lifecycle::{
    CommunityCreate, CommunityCreateCancel, CommunityForget, CommunityJoin, CommunityLeave,
    CommunityUpdateInfo, CreatorInviteAnswer, CreatorRemove,
};
use rekindle_ipc::protocol::{Answer, Handle, Refusal};
use rekindle_types::governance::AdmissionMode;
use rekindle_types::invite::InviteLink;

use super::{conflict, failed, Communities};
use crate::host::adapters::governance::{ForgetError, InfoEdit, JoinFailure};

impl Handle<CommunityCreate> for Communities<'_> {
    async fn handle(&self, r: CommunityCreate) -> Answer<CommunityCreate> {
        let name = r.name.trim();
        if self
            .ctx
            .require_session(|session| session.community_by_name(name).is_some())?
        {
            return Err(Refusal::with_remediation(
                409,
                "you are already in a community with this name",
                "use a different name, or leave that community first",
            ));
        }
        // Genesis-only, so this is the one chance to set it: the merge
        // honours `AdmissionPolicy` solely as the genesis entry.
        let admission = if r.approval_required {
            AdmissionMode::ApprovalRequired
        } else {
            AdmissionMode::Open
        };
        let governance = self.governance();
        // The creator-set round's stages are a large future: boxed off the
        // dispatch path.
        let created = Box::pin(governance.create(name, &r.description, admission, &r.co_creators))
            .await
            .map_err(failed)?;
        // A creation waiting on co-creators has no community yet.
        if created.pending_co_creators.is_empty() {
            governance.activate(&created.anchor);
        }
        Ok(created)
    }
}

impl Handle<CreatorRemove> for Communities<'_> {
    async fn handle(&self, r: CreatorRemove) -> Answer<CreatorRemove> {
        Box::pin(self.governance().remove_co_creator(&r.anchor, &r.identity))
            .await
            .map_err(conflict)
    }
}

impl Handle<CommunityCreateCancel> for Communities<'_> {
    async fn handle(&self, r: CommunityCreateCancel) -> Answer<CommunityCreateCancel> {
        Box::pin(self.governance().cancel_creation(&r.anchor))
            .await
            .map_err(conflict)
    }
}

impl Handle<CreatorInviteAnswer> for Communities<'_> {
    async fn handle(&self, r: CreatorInviteAnswer) -> Answer<CreatorInviteAnswer> {
        Box::pin(self.governance().answer_creator_invite(&r.anchor, r.accept))
            .await
            .map_err(conflict)
    }
}

impl Handle<CommunityJoin> for Communities<'_> {
    async fn handle(&self, r: CommunityJoin) -> Answer<CommunityJoin> {
        // The seed rides in the invite, so a full link is required (checked
        // by `validation::community` before the gate).
        let link = InviteLink::parse(&r.invite)
            .map_err(|e| Refusal::new(400, format!("community invite: {e}")))?;
        let governance = self.governance();
        let joined = Box::pin(governance.join(&link, r.display_name.as_deref()))
            .await
            .map_err(not_joined)?;
        governance.activate(&joined.anchor);
        Ok(joined)
    }
}

impl Handle<CommunityLeave> for Communities<'_> {
    async fn handle(&self, r: CommunityLeave) -> Answer<CommunityLeave> {
        let membership = self.ctx.resolve_community(&r.anchor)?;
        self.governance().leave(&membership).await.map_err(failed)
    }
}

/// A community we were removed from only (plan E3.2 S9 R3-5).
impl Handle<CommunityForget> for Communities<'_> {
    async fn handle(&self, r: CommunityForget) -> Answer<CommunityForget> {
        let community = self.anchor(&r.anchor)?;
        self.governance()
            .forget(&community)
            .await
            .map_err(|e| match e {
                ForgetError::NotRemoved => Refusal::with_remediation(
                    409,
                    "only a community you were removed from can be forgotten",
                    "leave it instead (rekindle community leave)",
                ),
                ForgetError::Failed(e) => failed(e),
            })
    }
}

impl Handle<CommunityUpdateInfo> for Communities<'_> {
    async fn handle(&self, r: CommunityUpdateInfo) -> Answer<CommunityUpdateInfo> {
        let community = self.attached(&r.anchor)?;
        let edit = InfoEdit {
            name: r.name,
            description: r.description,
            icon_hash: r.icon_hash,
            banner_hash: r.banner_hash,
        };
        self.governance()
            .update_info(&community, edit)
            .await
            .map_err(failed)
    }
}

/// Why a join did not happen. The inviter's typed refusal (plan E3.2 join
/// step 5, ADR 0019) keeps its code and what the user is told, rendered as
/// is; anything else is a 500.
pub(super) fn not_joined(failure: JoinFailure) -> Refusal {
    match failure {
        JoinFailure::Refused(reason) => {
            Refusal::with_remediation(reason.code(), reason.message(), reason.remediation())
        }
        JoinFailure::Failed(e) => failed(e),
    }
}

#[cfg(test)]
#[path = "lifecycle_tests.rs"]
mod tests;
