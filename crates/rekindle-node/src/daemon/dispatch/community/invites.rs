//! A community's invites.

use rekindle_ipc::protocol::community::lifecycle::{InviteCreate, InviteList, InviteRevoke};
use rekindle_ipc::protocol::{Answer, Handle, Refusal};

use super::{failed, id16, Communities};

impl Handle<InviteCreate> for Communities<'_> {
    async fn handle(&self, r: InviteCreate) -> Answer<InviteCreate> {
        let community = self.attached(&r.community)?;
        self.governance()
            .create_invite(&community, r.max_uses, r.expires_seconds)
            .await
            .map_err(|e| Refusal::new(e.code(), e.to_string()))
    }
}

impl Handle<InviteList> for Communities<'_> {
    async fn handle(&self, r: InviteList) -> Answer<InviteList> {
        let community = self.anchor(&r.community)?;
        self.governance()
            .list_invites(&community)
            .await
            .map_err(failed)
    }
}

/// By the invite's id, not its code: the code is never published (only its
/// hash is), so a revoker who did not mint it cannot supply it. [`InviteList`]
/// answers the ids.
impl Handle<InviteRevoke> for Communities<'_> {
    async fn handle(&self, r: InviteRevoke) -> Answer<InviteRevoke> {
        let community = self.attached(&r.community)?;
        let invite = id16(&r.invite_code, "invite")?;
        self.governance()
            .revoke_invite(&community, invite)
            .await
            .map_err(failed)
    }
}
