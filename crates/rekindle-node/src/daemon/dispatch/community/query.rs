//! What we hold of our communities: the lists, one's detail, its members.

use std::collections::HashMap;
use std::future::{ready, Future};

use rekindle_ipc::protocol::community::lifecycle::{
    CoCreationSnapshot, CommunityInfo, CommunityList, CommunityMembers, CommunityViews,
};
use rekindle_ipc::protocol::community::unread::MembersOnScreen;
use rekindle_ipc::protocol::{Answer, Handle, Refusal};
use rekindle_transport::{CommunityMembership, CommunityMetaSummary};
use rekindle_types::display::{CommunityDetail, CommunityOverview};

use super::{failed, Communities};
use crate::daemon::dispatch::DaemonContext;
use crate::host::adapters::governance::{op_publications, removal_display};

impl Handle<CommunityList> for Communities<'_> {
    fn handle(&self, _: CommunityList) -> impl Future<Output = Answer<CommunityList>> + Send {
        ready(overviews(self.ctx))
    }
}

/// The joined communities as [`CommunityList`] answers them (also the
/// Infoview's, plan E7.15 IV4). The counts come from what the Host holds,
/// never from a DHT read: every roster row was W26-verified and ban-filtered
/// when it was scanned, and the channels are the merged governance's.
pub(crate) fn overviews(ctx: &DaemonContext) -> Result<Vec<CommunityOverview>, Refusal> {
    let memberships = ctx.require_session(|session| {
        session
            .communities
            .values()
            .cloned()
            .collect::<Vec<CommunityMembership>>()
    })?;

    let member_counts: HashMap<String, u32> = memberships
        .iter()
        .map(|m| (m.anchor.clone(), member_count(ctx, &m.anchor)))
        .collect();
    let channel_counts: HashMap<String, u32> = memberships
        .iter()
        .map(|m| {
            let channels = ctx
                .communities
                .governance_state(&m.anchor)
                .map_or(0, |gov| gov.channels.len());
            (
                m.anchor.clone(),
                u32::try_from(channels).unwrap_or(u32::MAX),
            )
        })
        .collect();
    let metadata: HashMap<String, CommunityMetaSummary> = memberships
        .iter()
        .filter_map(|m| {
            let gov = ctx.communities.governance_state(&m.anchor)?;
            let meta = gov.metadata.as_ref()?;
            Some((
                m.anchor.clone(),
                CommunityMetaSummary {
                    name: meta.name.clone(),
                    description: meta.description.clone().unwrap_or_default(),
                    creator_pseudonyms: gov.creators.iter().map(|c| hex::encode(c.0)).collect(),
                    created_at: 0,
                },
            ))
        })
        .collect();

    let mut overviews = rekindle_transport::list_communities(
        &memberships,
        &member_counts,
        &channel_counts,
        &metadata,
    );
    for overview in &mut overviews {
        overview.removed = removal_display(&ctx.communities, &overview.anchor);
    }
    Ok(overviews)
}

fn member_count(ctx: &DaemonContext, community: &str) -> u32 {
    u32::try_from(ctx.communities.member_count(community)).unwrap_or(u32::MAX)
}

impl Handle<CommunityInfo> for Communities<'_> {
    async fn handle(&self, r: CommunityInfo) -> Answer<CommunityInfo> {
        let membership = self.ctx.resolve_community(&r.anchor)?;
        let mut detail = self.held_detail(&membership);
        // The window view's own source: the CLI and TUI read exactly the
        // state the window reads.
        detail.op_publications = op_publications(self.ctx, &membership.anchor).await;
        Ok(detail)
    }
}

impl Communities<'_> {
    /// `membership`'s detail from the merged state and the unlock barrier the
    /// Host holds.
    fn held_detail(&self, membership: &CommunityMembership) -> CommunityDetail {
        let (ctx, community) = (self.ctx, &membership.anchor);
        let governance = self.governance();
        let gov = ctx.communities.governance_state(community);
        let meta = gov.as_ref().map_or_default(|gov| CommunityMetaSummary {
            name: gov
                .metadata
                .as_ref()
                .map_or_else(|| membership.community_name.clone(), |m| m.name.clone()),
            description: gov
                .metadata
                .as_ref()
                .and_then(|m| m.description.clone())
                .unwrap_or_default(),
            creator_pseudonyms: gov.creators.iter().map(|c| hex::encode(c.0)).collect(),
            created_at: 0,
        });

        let mut detail = rekindle_transport::community_detail(
            membership,
            member_count(ctx, community),
            governance.channel_overviews(community),
            governance.role_list(community),
            &ctx.communities.my_role_ids(community),
            meta,
        );
        detail.removed = removal_display(&ctx.communities, community);
        detail.catch_up = ctx.communities.unlock_barriers().view(community);
        if detail.removed.is_none() {
            detail.device_status = governance.device_status(community);
        }
        detail.mek_generation = (ctx.communities.mek_generation(community)).unwrap_or_default();
        detail
    }
}

impl Handle<CommunityViews> for Communities<'_> {
    async fn handle(&self, _: CommunityViews) -> Answer<CommunityViews> {
        Ok(self.governance().community_views().await)
    }
}

impl Handle<CoCreationSnapshot> for Communities<'_> {
    async fn handle(&self, _: CoCreationSnapshot) -> Answer<CoCreationSnapshot> {
        self.governance()
            .co_creation_snapshot()
            .await
            .map_err(failed)
    }
}

impl Handle<CommunityMembers> for Communities<'_> {
    async fn handle(&self, r: CommunityMembers) -> Answer<CommunityMembers> {
        // A withdrawn community's members are the ones held at its withdrawal
        // (defect 160), while the session holds it.
        if let Some(held) = crate::host::join_withdrawal::held_view(self.ctx, &r.anchor) {
            return Ok(held.members);
        }
        let community = self.anchor(&r.anchor)?;
        self.governance()
            .community_members(&community)
            .await
            .map_err(failed)
    }
}

impl Handle<MembersOnScreen> for Communities<'_> {
    fn handle(&self, r: MembersOnScreen) -> impl Future<Output = Answer<MembersOnScreen>> + Send {
        ready(self.anchor(&r.community).map(|community| {
            self.governance()
                .set_members_on_screen(&community, r.members);
        }))
    }
}
