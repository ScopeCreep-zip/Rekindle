//! The unlock, the lock and the stop, and the daemon-only stages of an
//! unlock and its teardown. The pipeline itself is `host::unlock`; the
//! node's status is in `status.rs`.

use std::sync::Arc;

use crate::daemon::DaemonState;
use crate::host::shell_hooks::EndReason;
use rekindle_ipc::protocol::{IpcResponse, Refusal};
use rekindle_types::dto::identity::IdentityView;
use rekindle_types::unlock::UnlockProof;

use crate::daemon::shutdown::ExitReason;

use super::{transition, DaemonContext};

/// Open `identity` (`host::identity::unlock`: its vault and database), then
/// the unlock pipeline (`host::unlock::run`): Locked → Resuming →
/// Operational.
///
/// # Errors
/// The state takes no unlock, the proof was refused, or a stage failed.
pub(crate) async fn unlock(
    ctx: &DaemonContext,
    state: DaemonState,
    caller: &super::Caller,
    identity: &str,
    proof: &UnlockProof,
) -> Result<IdentityView, Refusal> {
    // The identity this host already holds: the proof is this client's own,
    // which gets the unlocking client's clearance (a terminal attaches to
    // the desktop's unlock this way).
    if state == DaemonState::Operational && ctx.require_owner().is_ok_and(|owner| owner == identity)
    {
        return attach_client(ctx, caller, identity, proof).await;
    }
    if !state.can_unlock() {
        return Err(Refusal::new(
            409,
            format!("cannot unlock in state '{}'", state.as_str()),
        ));
    }
    match crate::host::identity::unlock(
        &ctx.root,
        &ctx.identity_stores(),
        identity,
        proof,
        ctx.clock.now_ms(),
    )
    .await
    {
        Ok(unlocked) => crate::host::unlock::run(ctx, caller, unlocked, false).await,
        Err(e) => Err(super::identity::failure(ctx, &e).await),
    }
}

/// The daemon's overlays of an unlock (`host::unlock` stage 3e''), until
/// their ports: the subscription manager (E2.1/E3.1) and the broadcast mesh
/// (E3.1). They run once the warm cache has restored the communities and
/// before any stage that gossips (the communities' network stage, the
/// community sync), so no send finds its overlay missing (live R1-13).
///
/// # Errors
/// The subscription loops could not start.
pub(crate) async fn daemon_overlays(
    ctx: &DaemonContext,
    unlock_scope: &Arc<rekindle_lifecycle::SessionScope>,
) -> Result<(), IpcResponse> {
    let Some((transport, session)) = unlocked_memberships(ctx) else {
        return Ok(());
    };
    // The communities' records, leases and keepalive are the Host's
    // network stage (plan E3.1 C2a, `host::adapters::governance::login_stage`).

    // The subscription manager (three-tier inbound: watch + gossip + poll).
    let sub_mgr = rekindle_transport::SubscriptionManager::new(
        Arc::clone(&ctx.session),
        unlock_scope.child("subscriptions"),
        ctx.wall_clock(),
    );
    for membership in session.communities.values() {
        sub_mgr.setup_community(membership);
    }
    // Typing indicators expire and the dedup cache sheds by TTL only if the
    // maintenance loop sweeps them.
    let started = sub_mgr.start_maintenance_loop();
    if let Err(closed) = started {
        sub_mgr.shutdown().await;
        return Err(IpcResponse::error(
            500,
            format!("unlock interrupted: {closed}"),
        ));
    }
    tracing::info!(
        communities = session.communities.len(),
        "subscription manager initialized"
    );
    // The bus server's delivery task forwards what the manager publishes.
    let event_sender = sub_mgr.event_sender().clone();
    let meshes = Arc::clone(sub_mgr.meshes());
    *ctx.subscriptions.write() = Some(sub_mgr);
    ctx.event_watch_tx.send_replace(Some(event_sender));

    // The broadcast manager (outbound gossip mesh).
    let bcast_mgr = rekindle_transport::BroadcastManager::new(
        Arc::clone(&transport),
        Arc::clone(&ctx.session),
        Arc::clone(&ctx.mek_cache),
        meshes,
    );
    for membership in session.communities.values() {
        bcast_mgr.register_mesh(&membership.anchor);
    }
    *ctx.broadcast_mgr.write() = Some(bcast_mgr);
    Ok(())
}

/// The session's transport and memberships, without the communities we
/// were removed from: those are read-only history, with no watches, mesh
/// or presence (plan E3.2 S9 own removal).
fn unlocked_memberships(
    ctx: &DaemonContext,
) -> Option<(
    Arc<rekindle_transport::TransportNode>,
    rekindle_transport::Session,
)> {
    let transport = ctx.transport.read().clone();
    let session = ctx.session.read().clone();
    let (Some(transport), Some(mut session)) = (transport, session) else {
        return None;
    };
    session
        .communities
        .retain(|id, _| ctx.communities.own_removal(id).is_none());
    Some((transport, session))
}

/// The daemon's half of a teardown (`host::unlock::teardown`), after the
/// unlock scope stopped and its community scopes went: the subscription state, the
/// per-community runtime (its lease ids name the pool that is ending), the
/// broadcast mesh and the bus's event source.
pub(crate) async fn daemon_teardown(ctx: &DaemonContext) {
    // Our voice session ends with the unlock (the quit's `Offline` beat
    // says no channel); the next unlock starts in none.
    if let Some(session) = ctx.own_voice.leave() {
        tracing::info!(community = %session.community_id, "voice session ended at the lock");
    }
    let subscriptions = ctx.subscriptions.write().take();
    if let Some(subscriptions) = subscriptions {
        subscriptions.shutdown().await;
    }
}

/// The daemon's communities and gossip, released after the teardown's own
/// writes (the quit's beats and their hints need both, plan E3.4).
pub(crate) fn daemon_release_communities(ctx: &DaemonContext) {
    ctx.communities.clear();
    drop(ctx.broadcast_mgr.write().take());
    ctx.event_watch_tx.send_replace(None);
}

/// Ask the node to stop. It answers before the process exits: the stop
/// signal ends the bus subscriber, which answers every request in flight,
/// this one included, before the bus closes. Asked again while stopping, it
/// succeeds: the caller finds what it asked for.
///
/// # Errors
/// The lifecycle refused the transition.
pub(crate) fn shutdown(ctx: &DaemonContext) -> Result<(), Refusal> {
    if ctx.shutdown.is_requested() {
        return Ok(());
    }
    transition(ctx, DaemonState::ShuttingDown).map_err(Refusal::of)?;
    ctx.shutdown.request(ExitReason::Requested);
    Ok(())
}

/// Lock and log out: release everything the unlock created
/// (`host::unlock::teardown`) and return to Locked. A second client that
/// locks finds what it asked for, so locking a locked Host succeeds. Every
/// frontend learns the state from the lifecycle's event.
///
/// # Errors
/// The lifecycle refused a transition.
pub(crate) async fn lock(
    ctx: &DaemonContext,
    state: DaemonState,
    reason: EndReason,
) -> Result<(), Refusal> {
    if state != DaemonState::Locked {
        transition(ctx, DaemonState::Locking).map_err(Refusal::of)?;
        crate::host::unlock::teardown(ctx, reason).await;
        transition(ctx, DaemonState::Locked).map_err(Refusal::of)?;
    }
    Ok(())
}

/// `Unlock` of the identity already unlocked: check the proof off the
/// executor for every caller (a wrong one counts against the identity), and
/// give a bus client the unlocking client's clearance.
async fn attach_client(
    ctx: &DaemonContext,
    caller: &super::Caller,
    identity: &str,
    proof: &UnlockProof,
) -> Result<IdentityView, Refusal> {
    let (root, attempts, pk, proof, now_ms) = (
        ctx.root.clone(),
        std::sync::Arc::clone(&ctx.identity_attempts),
        identity.to_string(),
        proof.clone(),
        ctx.clock.now_ms(),
    );
    let verified = rekindle_lifecycle::run_blocking(move || {
        crate::host::identity::verify(&root, &attempts, &pk, &proof, now_ms)
    })
    .await;
    match verified {
        Ok(Ok(())) => {}
        Ok(Err(e)) => return Err(super::identity::failure(ctx, &e).await),
        Err(e) => return Err(Refusal::new(500, format!("unlock check: {e}"))),
    }
    // Only a bus caller has a key to register; the proof was checked
    // (and counted) for every caller.
    if let Some(key) = caller.static_key {
        crate::daemon::clients::register_unlocking_client(ctx, &key)
            .await
            .map_err(|e| Refusal::new(500, format!("client not registered: {e}")))?;
    }
    ctx.require_session(|session| {
        crate::host::identity::view(
            session.identity.public_key_hex.clone(),
            session.identity.display_name.clone(),
        )
    })
    .map_err(Refusal::of)?
    .map_err(|e| super::identity::refused(&e))
}
