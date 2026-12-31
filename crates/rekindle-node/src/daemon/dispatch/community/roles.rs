//! A community's roles and who holds them
//! (`host/adapters/governance/role_ops.rs`).

use std::future::{ready, Future};

use rekindle_governance_runtime::roles::RoleSnapshotPatch;
use rekindle_ipc::protocol::community::members::{
    RoleAssign, RoleCreate, RoleDelete, RoleList, RoleSelfAssign, RoleSelfUnassign, RoleUnassign,
    RoleUpdate,
};
use rekindle_ipc::protocol::{Answer, Handle, Refusal};
use rekindle_types::id::RoleId;

use super::Communities;
use crate::host::adapters::governance::role_ops::{NewRole, RoleRefusal};

impl From<RoleRefusal> for Refusal {
    fn from(refusal: RoleRefusal) -> Self {
        Self::new(refusal.code().into(), refusal.to_string())
    }
}

/// A role id from a request: the full 16 bytes as hex (plan E3.2 S9).
fn role(role_id: &str) -> Result<RoleId, Refusal> {
    RoleId::from_hex(role_id)
        .ok_or_else(|| Refusal::new(400, "invalid role id: must be 32 hex characters"))
}

impl Handle<RoleList> for Communities<'_> {
    fn handle(&self, r: RoleList) -> impl Future<Output = Answer<RoleList>> + Send {
        ready(
            self.anchor(&r.community)
                .map(|community| self.governance().role_list(&community)),
        )
    }
}

impl Handle<RoleCreate> for Communities<'_> {
    async fn handle(&self, r: RoleCreate) -> Answer<RoleCreate> {
        let community = self.attached(&r.community)?;
        let role = NewRole {
            name: r.name,
            color: r.color,
            permissions: r.permissions,
            hoist: r.hoist,
            mentionable: r.mentionable,
            self_assignable: r.self_assignable,
            exclusion_group: r.exclusion_group,
        };
        Ok(self
            .governance()
            .role_create(&community, role)
            .await?
            .to_hex())
    }
}

impl Handle<RoleUpdate> for Communities<'_> {
    async fn handle(&self, r: RoleUpdate) -> Answer<RoleUpdate> {
        let community = self.attached(&r.community)?;
        let patch = RoleSnapshotPatch {
            name: r.name,
            color: r.color,
            permissions: r.permissions,
            position: r.position,
            hoist: r.hoist,
            mentionable: r.mentionable,
            self_assignable: r.self_assignable,
            exclusion_group: r.exclusion_group,
        };
        Ok(self
            .governance()
            .role_edit(&community, role(&r.role_id)?, patch)
            .await?)
    }
}

/// Archived, not deleted: `RoleArchived` is the CRDT's tombstone.
impl Handle<RoleDelete> for Communities<'_> {
    async fn handle(&self, r: RoleDelete) -> Answer<RoleDelete> {
        let community = self.attached(&r.community)?;
        Ok(self
            .governance()
            .role_delete(&community, role(&r.role_id)?)
            .await?)
    }
}

impl Handle<RoleAssign> for Communities<'_> {
    async fn handle(&self, r: RoleAssign) -> Answer<RoleAssign> {
        let community = self.attached(&r.community)?;
        Ok(self
            .governance()
            .role_grant(&community, &r.member_pseudonym, role(&r.role_id)?, true)
            .await?)
    }
}

impl Handle<RoleUnassign> for Communities<'_> {
    async fn handle(&self, r: RoleUnassign) -> Answer<RoleUnassign> {
        let community = self.attached(&r.community)?;
        Ok(self
            .governance()
            .role_grant(&community, &r.member_pseudonym, role(&r.role_id)?, false)
            .await?)
    }
}

impl Handle<RoleSelfAssign> for Communities<'_> {
    async fn handle(&self, r: RoleSelfAssign) -> Answer<RoleSelfAssign> {
        let community = self.attached(&r.community)?;
        Ok(self
            .governance()
            .role_self(&community, role(&r.role_id)?, true)
            .await?)
    }
}

impl Handle<RoleSelfUnassign> for Communities<'_> {
    async fn handle(&self, r: RoleSelfUnassign) -> Answer<RoleSelfUnassign> {
        let community = self.attached(&r.community)?;
        Ok(self
            .governance()
            .role_self(&community, role(&r.role_id)?, false)
            .await?)
    }
}
