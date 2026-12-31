//! The `dispatch()` router: matches every `IpcRequest` variant to its
//! domain handler, plus the audit-logging helper it calls before routing.

use crate::host::gate::Acknowledged;
use rekindle_ipc::protocol::{IpcRequest, IpcResponse};

use super::{direct, factors, friends, identity, quick_wipe, status, voice, Caller, DaemonContext};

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
            use super::StateServes as _;
            let posted = match state.serves(rekindle_ipc::protocol::Lane::Write) {
                Ok(()) => {
                    super::community::post_skipping_local_permission(ctx, &channel, &body, reply_to)
                        .await
                }
                Err(refused) => Err(refused),
            };
            match posted {
                Ok(posted) => IpcResponse::ok(&posted),
                Err(refused) => refused.into(),
            }
        }
        #[cfg(all(feature = "webdriver-test", debug_assertions))]
        IpcRequest::WebdriverHoldGovernanceOps { community } => {
            crate::host::webdriver::hold_governance_ops(ctx, &community).await
        }
        #[cfg(all(feature = "webdriver-test", debug_assertions))]
        IpcRequest::WebdriverReleaseGovernanceOps { community } => {
            crate::host::webdriver::release_governance_ops(ctx, &community).await
        }
        IpcRequest::Community(request) => super::community::route(ctx, state, request).await,
        // ── File transfers (plan E7.2 G12) ──
        IpcRequest::Transfer(request) => super::transfers::route(ctx, request).await,

        // ── What was read, in any conversation ──────────────────
        IpcRequest::Reading(request) => super::reading::route(ctx, state, request).await,

        // ── What every client of this identity shares ───────────
        IpcRequest::Following(request) => super::following::route(ctx, state, request).await,
        IpcRequest::Draft(request) => super::drafts::route(ctx, state, request).await,
        IpcRequest::Workspace(request) => {
            super::workspace::route(ctx, state, request, caller.conn).await
        }

        // ── Friends, session resets and verification (plans E2.1, E2.3) ──
        IpcRequest::Friend(request) => friends::route(ctx, state, request, acknowledged).await,

        // ── Direct messages, groups, lobbies, the outbox (plan E2.3) ──
        IpcRequest::Dm(request) => direct::messages(ctx, state, request, acknowledged).await,
        IpcRequest::Outbox(request) => direct::outbox(ctx, state, request, acknowledged).await,
        IpcRequest::Disappearing(request) => direct::timer(ctx, state, request).await,
        IpcRequest::GroupDm(request) => direct::group(ctx, state, request, acknowledged).await,
        IpcRequest::Lobby(request) => direct::lobby(ctx, state, request).await,

        // ── Our presence, profile, preferences, games ────────────
        IpcRequest::Presence(request) => super::presence::route(ctx, state, request).await,
        IpcRequest::Profile(request) => super::profile::route(ctx, state, request).await,
        IpcRequest::Preferences(request) => super::preferences::route(ctx, state, request).await,
        IpcRequest::Game(request) => super::games::route(ctx, state, request).await,
        IpcRequest::Servers(request) => crate::host::servers::route(ctx, state, request).await,

        // ── The Host itself ──────────────────────────────────────
        IpcRequest::Host(request) => super::host::route(ctx, state, request).await,

        // ── Skins (plan E7.7.2) ──────────────────────────────────
        IpcRequest::Skin(request) => crate::host::skin::route(ctx, state, request).await,

        // ── Voice ────────────────────────────────────────────────
        IpcRequest::Voice(request) => voice::route(ctx, state, request).await,

        // ── Subscriptions ────────────────────────────────────────
        // Subscribe/Unsubscribe are handled server-side in the IPC bus router.
        // They never reach daemon dispatch — the server intercepts them to
        // register filters in the EventRouter before routing to daemon.
        // If they arrive here, something bypassed the server layer.
        IpcRequest::Subscribe { .. } | IpcRequest::Unsubscribe { .. } => IpcResponse::error(
            400,
            "subscriptions are handled by the IPC bus server, not daemon dispatch",
        ),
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
