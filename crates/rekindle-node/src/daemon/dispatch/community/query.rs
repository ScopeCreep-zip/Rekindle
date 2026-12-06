//! Community queries: list, info.

use std::collections::HashMap;

use crate::daemon::DaemonState;
use rekindle_ipc::protocol::{CommunityContentRead, IpcResponse};
use rekindle_types::dto::community::CommunityMemberView;

use crate::daemon::dispatch::{state_error, DaemonContext};

/// List joined communities with their real metadata.
///
/// This used to hand-roll `serde_json::json!` with `member_count: 0`
/// and `channel_count: 0` hardcoded, while `QueryEngine::list_communities`
/// — which reads the actual governance metadata — sat unwired. The CLI
/// dashboard has been rendering every community as empty as a result.
///
/// Falls back to the session-only shape when the transport is down, so
/// a detached daemon still lists what it has joined rather than
/// erroring.
pub(crate) fn handle_list(ctx: &DaemonContext, state: DaemonState) -> IpcResponse {
    if !state.can_query() {
        return state_error(state, "query");
    }
    match overviews(ctx) {
        Ok(overviews) => IpcResponse::ok(&overviews),
        Err(e) => e,
    }
}

/// The joined communities as `CommunityList` answers them (also the
/// Infoview's, plan E7.15 IV4).
pub(crate) fn overviews(
    ctx: &DaemonContext,
) -> Result<Vec<rekindle_types::display::CommunityOverview>, IpcResponse> {
    let memberships = ctx.require_session(|session| {
        session
            .communities
            .values()
            .cloned()
            .collect::<Vec<rekindle_transport::CommunityMembership>>()
    })?;

    // From the roster the presence poll materialised, not from a DHT
    // read: every row behind these counts was W26-verified and
    // ban-filtered when it was scanned.
    let member_counts: HashMap<String, u32> = memberships
        .iter()
        .map(|m| {
            (
                m.anchor.clone(),
                u32::try_from(ctx.communities.member_count(&m.anchor)).unwrap_or(u32::MAX),
            )
        })
        .collect();

    // Channel counts from merged governance, same reasoning as the
    // member counts above: the v1.0 manifest channels subkey has had no
    // writer since channels became `ChannelCreated` entries.
    let channel_counts: HashMap<String, u32> = memberships
        .iter()
        .map(|m| {
            let n = ctx
                .communities
                .governance_state(&m.anchor)
                .map_or(0, |gov| {
                    u32::try_from(gov.channels.len()).unwrap_or(u32::MAX)
                });
            (m.anchor.clone(), n)
        })
        .collect();

    let metadata: HashMap<String, rekindle_transport::CommunityMetaSummary> = memberships
        .iter()
        .filter_map(|m| {
            let gov = ctx.communities.governance_state(&m.anchor)?;
            let meta = gov.metadata.as_ref()?;
            Some((
                m.anchor.clone(),
                rekindle_transport::CommunityMetaSummary {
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
        overview.removed =
            crate::host::adapters::governance::removal_display(&ctx.communities, &overview.anchor);
    }
    Ok(overviews)
}

pub(crate) async fn handle_info(
    ctx: &DaemonContext,
    state: DaemonState,
    anchor: &str,
) -> IpcResponse {
    if !state.can_query() {
        return state_error(state, "query");
    }
    let membership = match ctx.resolve_community(anchor) {
        Ok(m) => m,
        Err(e @ IpcResponse::Error { code: 404, .. }) => {
            return match ctx.communities.withdrawn_target(anchor) {
                Some((_, reason)) => IpcResponse::error(409, reason),
                None => e,
            };
        }
        Err(e) => return e,
    };
    let mut detail = held_detail(ctx, &membership);
    // The window view's own source: the CLI and TUI read exactly the state
    // the window reads.
    detail.op_publications =
        crate::host::adapters::governance::op_publications(ctx, &membership.anchor).await;
    IpcResponse::ok(&detail)
}

/// `membership`'s detail from the merged state and the unlock barrier the
/// Host holds.
fn held_detail(
    ctx: &DaemonContext,
    membership: &rekindle_transport::CommunityMembership,
) -> rekindle_types::display::CommunityDetail {
    let member_count =
        u32::try_from(ctx.communities.member_count(&membership.anchor)).unwrap_or(u32::MAX);
    let channels = super::super::channel::channel_overviews(ctx, &membership.anchor);
    let roles = super::super::governance::role_displays(ctx, &membership.anchor);
    let gov = ctx.communities.governance_state(&membership.anchor);
    let meta = gov
        .as_ref()
        .map(|gov| rekindle_transport::CommunityMetaSummary {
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
        })
        .unwrap_or_default();

    let mut detail = rekindle_transport::community_detail(
        membership,
        member_count,
        channels,
        roles,
        &ctx.communities.my_role_ids(&membership.anchor),
        meta,
    );
    detail.removed =
        crate::host::adapters::governance::removal_display(&ctx.communities, &membership.anchor);
    detail.catch_up = ctx.communities.unlock_barriers().view(&membership.anchor);
    if detail.removed.is_none() {
        detail.device_status =
            crate::daemon::dispatch::adapter(ctx).device_status(&membership.anchor);
    }
    detail.mek_generation =
        (ctx.communities.mek_generation(&membership.anchor)).unwrap_or_default();
    detail
}

/// Every joined community as its window renders it (plan E3.1 D1b).
pub(crate) async fn handle_views(
    ctx: &DaemonContext,
    state: DaemonState,
    community_window: bool,
) -> IpcResponse {
    if !state.can_query() {
        return state_error(state, "query");
    }
    let governance = crate::daemon::dispatch::adapter(ctx);
    let views = if community_window {
        governance.community_window_views().await
    } else {
        governance.community_views().await
    };
    IpcResponse::ok(&views)
}

/// The held co-creator invites and our pending creations (plan E3.2
/// S7s.3g, lead decision (33)).
pub(crate) async fn handle_co_creation(ctx: &DaemonContext, state: DaemonState) -> IpcResponse {
    if !state.can_query() {
        return state_error(state, "query");
    }
    match crate::daemon::dispatch::adapter(ctx)
        .co_creation_snapshot()
        .await
    {
        Ok(snapshot) => IpcResponse::ok(&snapshot),
        Err(e) => IpcResponse::error(500, e),
    }
}

/// A community's member list (plan E3.1 D1b).
pub(crate) async fn handle_members(
    ctx: &DaemonContext,
    state: DaemonState,
    anchor: &str,
) -> IpcResponse {
    if !state.can_query() {
        return state_error(state, "query");
    }
    let withdrawn = |reason| {
        IpcResponse::ok(&CommunityContentRead::<CommunityMemberView>::Withdrawn {
            withdrawn: format!("Members are unavailable. {reason}"),
        })
    };
    let membership = match ctx.resolve_community(anchor) {
        Ok(m) => m,
        Err(e @ IpcResponse::Error { code: 404, .. }) => {
            return ctx
                .communities
                .withdrawn_target(anchor)
                .map_or(e, |(_, reason)| withdrawn(reason));
        }
        Err(e) => return e,
    };
    let result = crate::daemon::dispatch::adapter(ctx)
        .community_members(&membership.anchor)
        .await;
    if let Some(reason) = ctx.communities.withdrawn_reason(&membership.anchor) {
        return withdrawn(reason);
    }
    match result {
        Ok(members) => IpcResponse::ok(&CommunityContentRead::Rows(members)),
        Err(e) => IpcResponse::error(500, e),
    }
}
