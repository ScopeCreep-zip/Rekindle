//! The `dispatch()` router: matches every `IpcRequest` variant to its
//! domain handler, plus the audit-logging helper it calls before routing.

use crate::host::gate::Acknowledged;
use crate::host::shell_hooks::EndReason;
use rekindle_ipc::protocol::{GroupDmRequest, IpcRequest, IpcResponse};

use rekindle_types::dto::permission_catalogue::PermissionCatalogue;

use super::{
    admin, friends, identity, keys, lifecycle, own, quick_wipe, status, voice, Caller,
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
        // ── Lifecycle (any state) ────────────────────────────────
        IpcRequest::Status => status::handle_status(ctx, state).await,
        IpcRequest::Unlock {
            identity,
            passphrase,
        } => lifecycle::handle_unlock(ctx, state, caller, &identity, &passphrase).await,
        // Both end the unlock (its teardown announces offline first); the
        // reason tells the shell which window to show.
        IpcRequest::Lock => lifecycle::handle_lock(ctx, state, EndReason::Lock).await,
        IpcRequest::Logout => lifecycle::handle_lock(ctx, state, EndReason::Logout).await,
        IpcRequest::Shutdown => lifecycle::handle_shutdown(ctx),

        // ── Identity ─────────────────────────────────────────────
        IpcRequest::IdentityCreate {
            display_name,
            passphrase,
        } => {
            identity::handle_create(ctx, state, caller, display_name.as_deref(), &passphrase).await
        }
        IpcRequest::IdentityList => identity::handle_list(ctx),
        IpcRequest::IdentityShow => identity::handle_show(ctx),
        IpcRequest::IdentityExport { passphrase } => {
            identity::handle_export(ctx, state, &passphrase).await
        }
        IpcRequest::IdentityImport {
            archive,
            passphrase,
        } => identity::handle_import(ctx, &archive, &passphrase).await,
        IpcRequest::IdentityRotate { passphrase } => {
            identity::handle_rotate(ctx, state, &passphrase).await
        }
        // Protected: the gate checked the passphrase (plan D3.3).
        IpcRequest::IdentityDelete { identity } => {
            identity::handle_delete(ctx, state, &identity).await
        }
        IpcRequest::IdentityWipe => identity::handle_wipe(ctx, state).await,
        // Protected: the gate checked the passphrase (plan E7.1).
        IpcRequest::QuickWipeArm {
            duress_passphrase,
            shortcut,
        } => quick_wipe::handle_arm(ctx, state, &duress_passphrase, shortcut).await,
        IpcRequest::QuickWipeDisarm => quick_wipe::handle_disarm(ctx, state).await,
        IpcRequest::QuickWipeTrigger => quick_wipe::handle_trigger(ctx, state).await,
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
            super::channel_message::handle_post_skipping_local_permission(
                ctx, state, &channel, &body, reply_to,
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

        // ── Friends, DMs and session resets (plan E2.1) ─────────
        request @ (IpcRequest::FriendAddFromCode { .. }
        | IpcRequest::FriendAccept { .. }
        | IpcRequest::FriendReject { .. }
        | IpcRequest::FriendRemove { .. }
        | IpcRequest::FriendList
        | IpcRequest::FriendRequests
        | IpcRequest::FriendCancelRequest { .. }
        | IpcRequest::FriendRetryHandshake { .. }
        | IpcRequest::FriendAddFromInvite { .. }
        | IpcRequest::FriendInviteCreate
        | IpcRequest::FriendCode
        | IpcRequest::FriendTokenRotate
        | IpcRequest::FriendInviteList
        | IpcRequest::FriendInviteCancel { .. }
        | IpcRequest::FriendBlock { .. }
        | IpcRequest::FriendUnblock { .. }
        | IpcRequest::FriendBlockedList
        | IpcRequest::FriendSetNickname { .. }
        | IpcRequest::FriendGroupCreate { .. }
        | IpcRequest::FriendGroupRename { .. }
        | IpcRequest::FriendGroupMove { .. }
        | IpcRequest::FriendGroupDelete { .. }
        | IpcRequest::SessionResetStart { .. }
        | IpcRequest::SessionReinitiate { .. }
        | IpcRequest::SessionResetAccept { .. }
        | IpcRequest::IdentityRotationAccept { .. }
        | IpcRequest::IdentityRotationDecline { .. }
        | IpcRequest::SessionResetDecline { .. }
        | IpcRequest::IdentitySafetyNumber { .. }
        | IpcRequest::IdentityMarkVerified { .. }
        | IpcRequest::IdentityClearVerification { .. }
        | IpcRequest::DmSend { .. }
        | IpcRequest::DmTyping { .. }
        | IpcRequest::DmInbox { .. }
        | IpcRequest::DmHistory { .. }
        | IpcRequest::DmMarkRead { .. }
        | IpcRequest::OutboxRetry { .. }
        | IpcRequest::OutboxDiscard { .. }
        | IpcRequest::GroupDm(
            GroupDmRequest::Create { .. }
            | GroupDmRequest::Accept { .. }
            | GroupDmRequest::Decline { .. }
            | GroupDmRequest::Leave { .. }
            | GroupDmRequest::Rename { .. }
            | GroupDmRequest::Invite { .. }
            | GroupDmRequest::Send { .. }
            | GroupDmRequest::Typing { .. }
            | GroupDmRequest::List
            | GroupDmRequest::Messages { .. }
            | GroupDmRequest::MarkRead { .. },
        )
        | IpcRequest::Lobby(_)
        | IpcRequest::DisappearingSet { .. }
        | IpcRequest::DisappearingGet { .. }) => {
            friends::route(ctx, state, request, acknowledged).await
        }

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
        request @ (IpcRequest::RunSkinAction { .. }
        | IpcRequest::SkinSelectionSet { .. }
        | IpcRequest::SkinViewShown { .. }) => {
            // A changed selection recomposes the Infoviews that follow it
            // (plan E7.15, IV5); the poke serves a shown view to the popups
            // its window launched (plan SK2-N4). An admitted press pokes
            // once in `DaemonContext::call`, after its view is recorded.
            let press = matches!(request, IpcRequest::RunSkinAction { .. });
            let changed = match &request {
                IpcRequest::SkinSelectionSet { window, selection } => {
                    (ctx.skin.selection.get(window) != *selection).then(|| window.clone())
                }
                _ => None,
            };
            let answer = crate::host::skin::answer::answer(&ctx.skin, request);
            if !press {
                ctx.skin.signals.poke();
            }
            if let Some(window) = changed {
                ctx.infoview.selection_changed(&window);
            }
            answer
        }
        request @ IpcRequest::SkinApplyFailed { .. } => {
            crate::host::skin::failure::report(ctx, request).await
        }
        request @ (IpcRequest::SkinList
        | IpcRequest::SkinGet { .. }
        | IpcRequest::SkinFile { .. }
        | IpcRequest::SkinFrames
        | IpcRequest::SkinImport { .. }
        | IpcRequest::SkinRemove { .. }
        | IpcRequest::SkinSelect { .. }
        | IpcRequest::SkinSetLogin { .. }
        | IpcRequest::SkinKeep { .. }
        | IpcRequest::SkinValidateDraft { .. }
        | IpcRequest::SkinDraftStart { .. }
        | IpcRequest::SkinExportDraft { .. }
        | IpcRequest::SkinDraftCheck { .. }
        | IpcRequest::SkinExportSchema { .. }) => {
            crate::host::skin::route(ctx, state, request).await
        }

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
            name,
            agent_type,
            capabilities,
        } => admin::handle_agent_register(ctx, caller, &name, agent_type, &capabilities).await,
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
