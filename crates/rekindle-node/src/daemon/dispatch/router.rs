//! The `dispatch()` router: matches every `IpcRequest` variant to its
//! domain handler, plus the audit-logging helper it calls before routing.

use crate::host::gate::Acknowledged;
use rekindle_ipc::protocol::{IpcRequest, IpcResponse};

use rekindle_types::dto::permission_catalogue::PermissionCatalogue;

use super::{
    admin, direct, factors, friends, identity, keys, own, quick_wipe, status, voice, Caller,
    DaemonContext,
};

mod community;

/// Dispatch a validated, gated IPC request to its domain handler
/// (`HostApi::call` validated it and ran the intent gate); `acknowledged`
/// is what committing its review acknowledged (plan E2.3).
///
/// Returns an `IpcResponse` for every request — no request goes unanswered.
/// Every `IpcRequest` variant is explicitly matched; there is no catch-all arm.
pub async fn dispatch(
    ctx: &DaemonContext,
    request: IpcRequest,
    caller: &Caller,
    acknowledged: Acknowledged,
) -> IpcResponse {
    let state = ctx.lifecycle.state();

    // Audit: log every request before dispatch (best-effort, non-blocking).
    audit_request(ctx, &request);

    route(ctx, state, request, caller, acknowledged).await
}

/// Route an audited, validated request to its domain handler: one arm per
/// `IpcRequest` variant.
async fn route(
    ctx: &DaemonContext,
    state: crate::daemon::DaemonState,
    request: IpcRequest,
    caller: &Caller,
    acknowledged: Acknowledged,
) -> IpcResponse {
    match request {
        IpcRequest::GroupCall(request) => super::group_calls::route(ctx, state, request).await,
        // ── Identities, their factors, the node, the quick wipe ──
        IpcRequest::Identity(request) => identity::route(ctx, state, request, caller).await,
        IpcRequest::Factor(request) => factors::route(ctx, state, request).await,
        IpcRequest::Node(request) => status::route(ctx, state, request).await,
        IpcRequest::QuickWipe(request) => quick_wipe::route(ctx, state, request).await,
        IpcRequest::IntentListHeld => IpcResponse::ok(&crate::host::held_reviews_of(ctx)),
        // The gate answers these in `HostApi::call`; they never route.
        IpcRequest::IntentCommit { .. }
        | IpcRequest::IntentCancel { .. }
        | IpcRequest::Undo { .. } => IpcResponse::error(
            400,
            "intent commits and undos are answered by the host's gate",
        ),

        // ── Community, channels, governance and channel keys (plan E3.1) ──
        #[cfg(all(feature = "webdriver-test", debug_assertions))]
        IpcRequest::WebdriverPostSkippingLocalPermission {
            channel,
            body,
            reply_to,
        } => {
            let text = super::channel_message::PostText {
                body,
                reply_to,
                draft: None,
            };
            super::channel_message::handle_post_skipping_local_permission(
                ctx, state, &channel, text,
            )
            .await
        }
        #[cfg(all(feature = "webdriver-test", debug_assertions))]
        IpcRequest::WebdriverHoldGovernanceOps { community } => {
            crate::host::webdriver::hold_governance_ops(ctx, &community).await
        }
        #[cfg(all(feature = "webdriver-test", debug_assertions))]
        IpcRequest::WebdriverReleaseGovernanceOps { community } => {
            crate::host::webdriver::release_governance_ops(ctx, &community).await
        }
        IpcRequest::Community(request) => community::route(ctx, state, request).await,
        IpcRequest::PermissionCatalogue => IpcResponse::ok(&PermissionCatalogue::current()),
        // ── File transfers (plan E7.2 G12) ──
        IpcRequest::Transfer(request) => super::transfers::route(ctx, request).await,
        // ── Local search (plan E7.2 G11) ──
        IpcRequest::LocalSearch { scope, query } => {
            super::local_search::handle(ctx, state, scope, query).await
        }

        // ── What was read, in any conversation ──────────────────
        IpcRequest::Reading(request) => super::reading::handle(ctx, state, request).await,

        // ── What every client of this identity shares ───────────
        IpcRequest::Following(request) => super::following::handle(ctx, state, request).await,
        IpcRequest::Draft(request) => super::drafts::handle(ctx, state, request).await,
        IpcRequest::Workspace(request) => {
            super::workspace::handle(ctx, state, request, caller.conn)
        }

        // ── Friends, session resets and verification (plans E2.1, E2.3) ──
        IpcRequest::Friend(request) => friends::route(ctx, state, request, acknowledged).await,

        // ── Direct messages, groups, lobbies, the outbox (plan E2.3) ──
        IpcRequest::Dm(request) => direct::messages(ctx, state, request, acknowledged).await,
        IpcRequest::Outbox(request) => direct::outbox(ctx, state, request, acknowledged).await,
        IpcRequest::Disappearing(request) => direct::timer(ctx, state, request).await,
        IpcRequest::GroupDm(request) => direct::group(ctx, state, request, acknowledged).await,
        IpcRequest::Lobby(request) => direct::lobby(ctx, state, request).await,

        // ── Keys ─────────────────────────────────────────────────
        IpcRequest::PrekeyStatus => keys::handle_prekey_status(ctx, state).await,

        // ── Our presence, profile, game, audit log, links ────────
        request @ (IpcRequest::PresenceSet { .. }
        | IpcRequest::PresenceSetMessage { .. }
        | IpcRequest::PresenceGet
        | IpcRequest::GameTotalsGet
        | IpcRequest::FriendGameTotalsGet { .. }
        | IpcRequest::ProfileSetNickname { .. }
        | IpcRequest::ProfileBioGet
        | IpcRequest::FriendBioGet { .. }
        | IpcRequest::ProfileSetBio { .. }
        | IpcRequest::SetReadReceiptsEnabled { .. }
        | IpcRequest::SetShareGameTotals { .. }
        | IpcRequest::SetGameDetection { .. }
        | IpcRequest::SetAutoAway { .. }
        | IpcRequest::SetShareCurrentGame { .. }
        | IpcRequest::SetKeepActivityLog { .. }
        | IpcRequest::ActivityList { .. }
        | IpcRequest::InfoviewGet { .. }
        | IpcRequest::HiddenGamesGet
        | IpcRequest::GameHide { .. }
        | IpcRequest::GameUnhide { .. }
        | IpcRequest::GameInviteSend { .. }
        | IpcRequest::Servers(_)
        | IpcRequest::ProfileSetAvatar { .. }
        | IpcRequest::AvatarGet { .. }
        | IpcRequest::GamePresenceSet { .. }
        | IpcRequest::GamePresenceClear
        | IpcRequest::AuditVerify
        | IpcRequest::AuditExport { .. }
        | IpcRequest::LinkOpen { .. }
        | IpcRequest::InstalledGamesGet
        | IpcRequest::GameLaunch { .. }) => own::route(ctx, state, request).await,

        // ── Skins (plan E7.7.2) ──────────────────────────────────
        IpcRequest::Skin(request) => crate::host::skin::route(ctx, state, request).await,

        IpcRequest::MediaDevicesGet => crate::host::media_devices::read(ctx).await,
        IpcRequest::SetMediaDevice { choice } => {
            crate::host::media_devices::select(ctx, choice).await
        }

        // ── Voice ────────────────────────────────────────────────
        IpcRequest::VoiceJoin {
            community,
            channel,
            muted,
            deafened,
        } => voice::handle_voice_join(ctx, state, &community, &channel, muted, deafened),
        IpcRequest::VoiceLeave => voice::handle_voice_leave(ctx, state),

        // ── Admin / Network ──────────────────────────────────────
        // Subscribe/Unsubscribe are handled server-side in the IPC bus router.
        // They never reach daemon dispatch — the server intercepts them to
        // register filters in the EventRouter before routing to daemon.
        // If they arrive here, something bypassed the server layer.
        IpcRequest::Subscribe { .. } | IpcRequest::Unsubscribe { .. } => IpcResponse::error(
            400,
            "subscriptions are handled by the IPC bus server, not daemon dispatch",
        ),
        IpcRequest::NetworkStatus => admin::handle_network_status(ctx, state),
        IpcRequest::NetworkPeers => admin::handle_network_peers(ctx, state),
        IpcRequest::AgentRegister {
            public_key,
            name,
            agent_type,
            capabilities,
        } => admin::handle_agent_register(ctx, &public_key, &name, agent_type, &capabilities).await,
        IpcRequest::AgentRevoke { name } => admin::handle_agent_revoke(ctx, &name).await,
        IpcRequest::PolicyReload => admin::handle_policy_reload(ctx),
    }
}

/// Record a request in the unlocked identity's audit chain (`host::audit`):
/// the variant name only, never a field, so no key, name or message content
/// reaches the trail. Best-effort, and nothing is recorded while locked —
/// no identity database is open, and an unauthenticated caller must not
/// write into one (plan D1).
fn audit_request(ctx: &DaemonContext, request: &IpcRequest) {
    let Ok(db) = ctx.db.current() else {
        return;
    };
    let Some(owner) = ctx
        .session
        .read()
        .as_ref()
        .map(|s| s.identity.public_key_hex.clone())
    else {
        return;
    };
    crate::host::audit::append(
        &ctx.audit_chain,
        &db,
        &ctx.vault,
        &owner,
        rekindle_audit::AuditKind::Request,
        serde_json::json!({ "request": request.name() }),
        ctx.clock.now_ms_i64(),
    );
}
