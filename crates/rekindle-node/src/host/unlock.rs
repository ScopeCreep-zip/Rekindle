//! One unlock pipeline and one teardown, split by `HostMode` per stage
//! (plan E1.1, D14). `Unlock` and `IdentityCreate` run [`run`] on both
//! hosts; `Lock`, `Logout`, the removal of the unlocked identity, a failed
//! unlock, a panicked task and `Host::shutdown` run [`teardown`].
//!
//! Stages, in order:
//! 1. install the identity, register a bus caller's key, begin the unlock
//!    scope (both modes);
//! 2. the session's one record pool, holding the writes the last lock left
//!    unsent (both modes, when the host has a transport);
//! 3. the Host's own stages in the unlock scope: own records, own presence
//!    (the STATUS publisher), idle, game, the audit check, the communities'
//!    warm cache, then, once the network is ready, their network stage
//!    (open, hydrate, rebuild, republish, history catch-up; both modes, when
//!    the host has a transport); the daemon's subscriptions and broadcast
//!    mesh come up after the warm cache, before the network stage and the
//!    community sync gossip;
//! 4. the presence polls (daemon only, until E3.4 ports them);
//! 5. the shell's unported stages (`ShellHooks::unlocked`, shell only);
//! 6. Operational.

use std::sync::Arc;

use rekindle_ipc::protocol::{IpcResponse, Refusal};
use rekindle_ipc::Caller;
use rekindle_lifecycle::SessionScope;
use rekindle_types::dto::identity::IdentityView;
use rekindle_types::subscription_events::{NotificationEvent, SubscriptionEvent};

use super::identity::Unlocked;
use super::shell_hooks::{EndReason, UnlockedView};
use crate::daemon::dispatch::{transition, DaemonContext};
use crate::daemon::shutdown::ExitReason;
use crate::daemon::DaemonState;
use crate::host::HostMode;

/// How long the unlock scope's tasks get to stop at a teardown.
const UNLOCK_STOP_DEADLINE: std::time::Duration = rekindle_types::config::SESSION_STOP_DEADLINE;

/// How long a teardown lets the unlock's stages stop at their token while
/// the record pool still answers, before draining it: one Veilid 0.5.8 set
/// in flight lands inside it (0.33-1.42 s live, the netsim's `latency::SET`
/// calibration), so its stage stops instead of failing on a refused call
/// (live R1-2).
const STAGE_GRACE: std::time::Duration = std::time::Duration::from_secs(2);

/// Run the unlock pipeline for `unlocked` (its vault and database are in
/// the host's stores already): Locked → Resuming → Operational. Answers the
/// opened identity, or the refusal a failed stage gives, after the teardown
/// took out everything it started.
///
/// # Errors
/// A stage failed, or the lifecycle refused the transition.
pub(crate) async fn run(
    ctx: &DaemonContext,
    caller: &Caller,
    unlocked: Unlocked,
    created: bool,
) -> Result<IdentityView, Refusal> {
    stages(ctx, caller, unlocked, created)
        .await
        .map_err(Refusal::of)
}

/// What an unlock gives: the identity it opened, or why it did not.
type Opened = Result<IdentityView, IpcResponse>;

async fn stages(ctx: &DaemonContext, caller: &Caller, unlocked: Unlocked, created: bool) -> Opened {
    if let Err(refused) = transition(ctx, DaemonState::Resuming) {
        drop(unlocked);
        super::identity::lock(&ctx.identity_stores()).await;
        return Err(refused);
    }
    // 1. Install, the caller's key, the scope.
    let installed = match super::unlocked::install(ctx, unlocked).await {
        Ok(installed) => installed,
        Err(e) => return settle_locked(ctx, IpcResponse::error(500, e)),
    };
    if let Some(key) = caller.static_key {
        if let Err(e) = crate::daemon::clients::register_unlocking_client(ctx, &key).await {
            tracing::error!(error = %e, "the unlocking client is not registered");
        }
    }
    let scope = begin_scope(ctx);
    // The sessions need the identity's storage and nothing else.
    if let Err(e) = super::workspace::start(ctx, &scope, &installed.view.public_key).await {
        return fail(ctx, IpcResponse::error(500, e)).await;
    }
    let ring_host = super::adapters::friends::HostFriends::of(ctx);
    if let Err(error) =
        super::adapters::calls::restore(&ring_host, &installed.view.public_key).await
    {
        return fail(ctx, IpcResponse::error(500, error.to_string())).await;
    }
    if let Some(node) = ctx.transport.read().clone() {
        let (route_host, updates) = (ring_host.clone(), node.peers().read().updates());
        scope.spawn_with_token_or_drop("group ring route wake", move |stop| {
            super::adapters::calls::follow_routes(route_host, updates, stop)
        });
    }
    scope.spawn_with_token_or_drop("group ring expiry", move |stop| {
        super::adapters::calls::run(ring_host, stop)
    });
    // The outbox (plan E2.5, D22) before any stage that sends.
    if let Err(e) = ctx.outbox.start(ctx, &scope, &installed.view.public_key) {
        return fail(ctx, IpcResponse::error(500, format!("outbox: {e}"))).await;
    }
    // Our presence starts Online with the unlock (its publisher runs only
    // with a network).
    ctx.own_presence.start(&scope);
    // The chunk caches, keyed by this identity (plan E3.1 E3c).
    if let Err(e) = super::adapters::files::open(ctx, &scope) {
        return fail(ctx, IpcResponse::error(500, format!("file cache: {e}"))).await;
    }
    // The own-records stage tells the prekey maintenance (3c) when our
    // prekey record is filled; with no transport it is dropped unsent.
    let (prekeys_ready, prekeys_filled) = tokio::sync::oneshot::channel();

    // Every frontend hears the own-records stage from the unlock to the
    // lock (plan E2.5 FC3): `Pending` now, then how the stage ended. With
    // no transport the stage never runs and it stays `Pending`, as
    // `Host::own_records_stage` answers.
    let told = ctx.friend_stores.own_records.subscribe();
    let friends = super::adapters::friends::HostFriends::of(ctx);
    scope.spawn_with_token_or_drop("own records stage events", move |stop| {
        super::own_records::tell_stage(told, friends, stop)
    });

    // The peers whose first contact is still unsettled in the outbox (plan
    // HOL1): only a frame of theirs under the session queries it.
    let first = super::adapters::friends::HostFriends::of(ctx);
    let restored = rekindle_transport::operations::dm::handshake::restore_first_contacts(&first);
    if let Err(e) = restored.await {
        return fail(ctx, IpcResponse::error(500, format!("outbox: {e}"))).await;
    }

    // 2. The session's one record pool, with what the last lock left unsent.
    let transport = ctx.transport.read().clone();
    if let Some(transport) = &transport {
        // The identity's new-route budget (plan RV1) before anything
        // publishes a route blob.
        super::route_budget::attach(ctx, &scope, &installed.view.public_key).await;
        match transport.start_records() {
            Ok(pool) => {
                // The channel posts' key deadline (plan E3.2 S7l); their
                // sends and Retry are the outbox's (plan E3.3).
                if let Err(e) = super::adapters::channel::start_key_deadline(ctx, &scope) {
                    tracing::warn!(error = %e, "channel post key deadline not started");
                }
                let list = super::adapters::outbox::dht_write::HostListWriter(
                    super::adapters::friends::HostFriends::of(ctx),
                );
                ctx.outbox
                    .restore_unsent(pool, Arc::new(list), crate::daemon::dispatch::adapter(ctx))
                    .await;
            }
            Err(e) => {
                tracing::warn!(error = %e, "record pool not started — staying locked");
                return fail(
                    ctx,
                    IpcResponse::error_with_remediation(
                        503,
                        format!("record pool: {e}"),
                        "unlock again",
                    ),
                )
                .await;
            }
        }
        // 3a. Own records.
        let stage = super::own_records::OwnRecords {
            transport: Arc::clone(transport),
            db: Arc::clone(&ctx.db),
            vault: ctx.vault.clone(),
            session: Arc::clone(&ctx.session),
            outcome: ctx.friend_stores.own_records.clone(),
            shell: ctx.shell.clone(),
            rng: Arc::clone(&ctx.rng),
            presence: ctx.own_presence.clone(),
            profile_lease: Arc::clone(&ctx.own_profile_lease),
            prekey_lease: Arc::clone(&ctx.own_prekey_lease),
            prekey_writes: Arc::clone(&ctx.own_prekey_writes),
            prekeys_ready: Some(prekeys_ready),
            friends: super::adapters::friends::HostFriends::of(ctx),
            public_key: installed.view.public_key.clone(),
            secret: installed.secret.clone(),
        };
        if let Err(e) = scope.spawn_with_token("own records", |stop| stage.run(stop)) {
            return fail(
                ctx,
                IpcResponse::error(500, format!("unlock interrupted: {e}")),
            )
            .await;
        }
        // 3b. Idle and game.
        let stage = super::idle::IdleStage {
            presence: ctx.own_presence.clone(),
            db: Arc::clone(&ctx.db),
            source: Arc::clone(&ctx.idle),
            owner: installed.view.public_key.clone(),
        };
        let idle = scope
            .spawn_with_token("idle", |stop| stage.run(stop))
            .map_err(|e| e.to_string());
        // Game detection only while it is on (plan E7.2): off, no scanner.
        let game =
            super::game_stage::start_if_enabled(ctx, &scope, installed.view.public_key.clone())
                .await;
        if let Err(e) = idle.and(game) {
            return fail(
                ctx,
                IpcResponse::error(500, format!("unlock interrupted: {e}")),
            )
            .await;
        }
    }
    // 3c. Friends (plan E2.1): what was decrypted but never applied is
    // applied first (D24, plan E2.3), then the friend and prekey (plan
    // E2.4) maintenance tasks on both hosts (the prekey one waits for the
    // own-records stage to fill our record); and the friends' watches (plan E2.5, D23).
    rekindle_transport::operations::direct::replay_unprocessed(
        &super::adapters::friends::HostFriends::of(ctx),
    )
    .await;
    if let Err(e) = super::adapters::friends::start_maintenance(ctx, &scope).and_then(|()| {
        super::adapters::friends::start_prekey_maintenance(ctx, &scope, prekeys_filled)
    }) {
        return fail(
            ctx,
            IpcResponse::error(500, format!("unlock interrupted: {e}")),
        )
        .await;
    }
    super::adapters::friends::watch_friends(ctx, &scope);
    // 3c'''. The creator-set round (plan E3.2 S7s.3, decision (20)): a
    // creation that died before its genesis withdraws its co-creators, and
    // held co-creator invites are shown again.
    let creators = super::adapters::friends::HostFriends::of(ctx);
    scope.spawn_or_drop("creator round sweep", async move {
        super::adapters::friends::creator_round::sweep(&creators).await;
    });
    // 3c''. Disappearing messages (plan E7.1): the expiry task, woken at
    // the earliest `expire_at`.
    let expiry = super::adapters::friends::HostFriends::of(ctx);
    scope.spawn_with_token_or_drop("disappearing expiry", move |stop| {
        super::expiry::run(expiry, stop)
    });
    // 3c'. The DM chains (plan E2.5, D23): with the outbox and the friends
    // up, every accepted friend's chain is diffed from our cursor, so what
    // arrived while we were away is fetched whether or not its hint was.
    let streams = super::adapters::friends::HostFriends::of(ctx);
    scope.spawn_or_drop("dm stream catch-up", async move {
        rekindle_transport::operations::dm::stream::catch_up_all(&streams).await;
        // The members' group chains likewise (plan E2.6).
        rekindle_transport::operations::group_dm::receive::catch_up_all(&streams).await;
    });
    // 3d. The audit check.
    audit(
        ctx,
        &installed.view.public_key,
        installed.audit.as_ref(),
        created,
    )
    .await;

    // 3e. The warm cache (plan E3.1 C1): every community and its last
    // merged governance from the identity's stores, before any stage that
    // reads them, network or not.
    if let Err(e) = super::adapters::governance::loader::restore(
        ctx,
        &installed.view.public_key,
        &installed.secret,
    )
    .await
    {
        return fail(ctx, IpcResponse::error(500, e)).await;
    }
    let governance = crate::daemon::dispatch::adapter(ctx);
    if let Err(e) = governance.resume_retirement_carriers().await {
        return fail(
            ctx,
            IpcResponse::error(500, format!("retirement carriers: {e}")),
        )
        .await;
    }
    if let Err(e) = governance.resume_held_re_enrol() {
        return fail(
            ctx,
            IpcResponse::error(500, format!("held device re-enrolment: {e}")),
        )
        .await;
    }
    // 3e'. The stored MEKs of those communities and their channels (plan
    // E3.1 C2c), so a post or a read after a restart has its key.
    crate::daemon::dispatch::adapter(ctx)
        .restore_stored_meks()
        .await;
    // 3e'''. The community streams' senders (`bootstrap`, `mek_transfer`),
    // which read the community and its keys from what 3e and 3e' restored;
    // the outbox runs from step 1, so a row it attempted before this
    // deferred instead of reading an empty cache as a community left
    // (finding JW2), and each held community's `bootstrap` row is due now.
    ctx.outbox
        .hand_over_communities(crate::daemon::dispatch::adapter(ctx))
        .await;
    // 3e''. The daemon's overlays (subscriptions, the gossip mesh) before
    // any stage that gossips (live R1-13).
    if ctx.mode == HostMode::Daemon {
        if let Err(refused) = crate::daemon::dispatch::daemon_overlays(ctx, &scope).await {
            return fail(ctx, refused).await;
        }
    }

    // 3f. The communities' network stage (plan E3.1 C2a), after attach.
    if let Some(transport) = &transport {
        let ready = transport.shared().subscribe_ready();
        let governance = crate::daemon::dispatch::adapter(ctx);
        if let Err(e) = super::adapters::governance::login_stage::start(governance, ready, &scope) {
            return fail(
                ctx,
                IpcResponse::error(500, format!("unlock interrupted: {e}")),
            )
            .await;
        }
    }

    // 3g. The community sync and invite expiry timer (plan E3.1 C2b).
    if let Err(e) = super::adapters::governance::community_sync::start(ctx, &scope) {
        return fail(
            ctx,
            IpcResponse::error(500, format!("unlock interrupted: {e}")),
        )
        .await;
    }

    // 3h. The wake trigger (plan VU decision 8): a sleep the network did
    // not see heals the friends and the communities on waking.
    if transport.is_some() {
        super::wake::start(ctx, &scope);
    }

    // 4. The presence polls start per community from the records
    // hand-over of the login stage (3, `login_stage::hand_over`), on both
    // modes (finding IB1).

    // 5. The shell's unported stages.
    if let Some(shell) = ctx.shell.clone() {
        let view = UnlockedView {
            public_key: installed.view.public_key.clone(),
            display_name: installed.view.display_name.clone(),
            secret: installed.secret.clone(),
        };
        if let Err(e) = shell.unlocked(&view, &scope).await {
            tracing::error!(error = %e, "the shell's unlock stages failed — locking again");
            return fail(ctx, IpcResponse::error(500, e)).await;
        }
    }

    // 6. Operational.
    transition(ctx, DaemonState::Operational)?;
    Ok(installed.view)
}

/// A stage failed after the install: tear down, return to Locked, answer
/// `error`.
async fn fail(ctx: &DaemonContext, error: IpcResponse) -> Opened {
    teardown(ctx, EndReason::Failed).await;
    settle_locked(ctx, error)
}

fn settle_locked(ctx: &DaemonContext, error: IpcResponse) -> Opened {
    transition(ctx, DaemonState::Locked)?;
    Err(error)
}

/// Begin the unlock's scope. A panicking task shared the unlocked
/// identity's state with every other task
/// (`evidence/c4-session-scope-research.md`): `rekindled` exits so its
/// supervisor restarts it fresh; the GUI's Host runs a lock teardown, which
/// the shell renders as "Session ended".
fn begin_scope(ctx: &DaemonContext) -> Arc<SessionScope> {
    let on_panic: rekindle_lifecycle::OnPanic = match ctx.mode {
        HostMode::Daemon => {
            let shutdown = Arc::clone(&ctx.shutdown);
            Arc::new(move |task| {
                tracing::error!(
                    task,
                    "an unlock task panicked — exiting for a clean restart"
                );
                shutdown.request(ExitReason::HandlerPanic);
            })
        }
        HostMode::Shell => {
            let panics = ctx.unlock_panics.clone();
            Arc::new(move |task| {
                tracing::error!(task, "an unlock task panicked — ending the session");
                let _ = panics.send(task.to_string());
            })
        }
    };
    let scope = SessionScope::new("unlock", on_panic);
    *ctx.unlock_scope.write() = Some(Arc::clone(&scope));
    scope
}

/// The audit step: the chain verified end to end, the unlock appended, and
/// a truncated or broken chain raised as `AuditChainBroken` with its alert.
async fn audit(
    ctx: &DaemonContext,
    owner: &str,
    restored: Option<&rekindle_audit::Restored>,
    created: bool,
) {
    let Ok(db) = ctx.db.current() else {
        return;
    };
    if let Some(rekindle_audit::Restored::Truncated { anchor_cursor }) = restored {
        super::audit_alert::truncated(ctx, *anchor_cursor);
    }
    super::audit_alert::verify(ctx, &db, owner).await;
    super::audit::append(
        &ctx.audit_chain,
        &db,
        &ctx.vault,
        owner,
        rekindle_audit::AuditKind::VaultUnlocked,
        serde_json::json!({ "first_time": created }),
        ctx.clock.now_ms_i64(),
    );
}

/// Release everything an unlock created, in the plan's order, so no path
/// leaves part of an unlock behind: the shell's leave of calls, the scope
/// (stop token, pool drain, shutdown), the daemon's community and
/// subscription state, the Offline write, the writes still held (saved for
/// the next unlock, with an alert), the record pool, this unlock's routes
/// (released, and wanted again unless the host stops), the identity, and
/// the shell's own cleanup. The caller moves the lifecycle.
pub(crate) async fn teardown(ctx: &DaemonContext, reason: EndReason) {
    let shell = ctx.shell.clone();
    if let Some(shell) = &shell {
        shell.ending().await;
    }
    // The stop token first, and the stages get [`STAGE_GRACE`] to stop at
    // it while the pool still answers, so a call in flight lands rather
    // than failing (R1-2); then draining the pool releases every task still
    // waiting on it, so the scope stops at once. Calls in flight run on
    // (C7.6g).
    let scope = ctx.unlock_scope.write().take();
    if let Some(scope) = &scope {
        if !scope.stop_within(STAGE_GRACE).await {
            tracing::debug!(running = ?scope.running(), "unlock stages still in a call at the grace's end");
        }
    }
    let transport = ctx.transport.read().clone();
    if let Some(transport) = &transport {
        transport.drain_records();
    }
    if let Some(scope) = scope {
        if let Err(stuck) = scope.shutdown(UNLOCK_STOP_DEADLINE).await {
            tracing::warn!(%stuck, "unlock scope did not stop in time");
        }
    }
    // The community scopes are children of the stopped unlock scope: kept,
    // the next unlock's `community_scope` handed back a closed one and every
    // community task it started (the unlock barrier's rounds among them) was
    // dropped. Both modes forget them here.
    ctx.community_scopes.lock().clear();
    ctx.call_mutes.clear();
    ctx.group_rings.clear().await;
    ctx.outbox.stop();
    ctx.game.forget();
    super::adapters::files::close(ctx);
    if ctx.mode == HostMode::Daemon {
        crate::daemon::dispatch::daemon_teardown(ctx).await;
    }
    if let Some(transport) = transport {
        // Offline, once the unlock's tasks (its STATUS publisher among
        // them) stopped: the teardown's own write on the drained pool,
        // while the communities and their gossip overlays are still held
        // (the quit's beat is written to our member record in each and
        // hinted to its members, plan E3.4).
        transport.admit_records_teardown();
        ctx.own_presence.publish_offline().await;
        // A creation still collecting its co-creators gives up its records
        // here, on the pool (decision (23)); its rows withdraw its invites
        // at the next unlock (decision (20)).
        let released = ctx.pending_creations.release_all(&transport).await;
        if released > 0 {
            tracing::info!(released, "pending community creations released at lock");
        }
        let unsent = transport.take_unsent();
        if !unsent.is_empty() {
            save_unsent(ctx, unsent).await;
        }
        transport.end_records();
        // No route serves two identities (C7.9b): this unlock's go, and the
        // next login gets fresh ones at once.
        super::route_budget::detach(transport.routes().as_ref());
        transport.release_routes();
        if reason != EndReason::Exit {
            transport.want_routes();
        }
    }
    // Every unlock re-arms its barriers on both modes (plan E3.2
    // S7d-keys.8): the shell keeps its community store across a log-out, and
    // a kept barrier read as passed let the next unlock's first write sign
    // with every ring peer silent.
    ctx.communities.unlock_barriers().clear();
    // The follow-up and card refresh markers go with the scope their tasks
    // ran on (plan E3.2 S7l, JP1): kept, the shell's next unlock never
    // started either task.
    ctx.communities.reset_session_state();
    if ctx.mode == HostMode::Daemon {
        crate::daemon::dispatch::daemon_release_communities(ctx);
    }
    super::unlocked::release(ctx).await;
    if let Some(shell) = shell {
        shell.ended(reason).await;
    }
}

/// Keep the drained pool's held writes for the next unlock, and say so.
async fn save_unsent(ctx: &DaemonContext, unsent: Vec<rekindle_records::port::UnsentWrite>) {
    let owner = ctx
        .session
        .read()
        .as_ref()
        .map(|s| s.identity.public_key_hex.clone());
    let Some(owner) = owner else {
        tracing::warn!(count = unsent.len(), "unsent DHT writes lost: no identity");
        return;
    };
    let saved = super::adapters::outbox::save_unsent(ctx, &owner, unsent).await;
    if saved > 0 {
        tracing::info!(saved, "unsent DHT writes kept for the next unlock");
        ctx.publish_event(SubscriptionEvent::Notification(
            NotificationEvent::SystemAlert {
                id: ctx.alert_id(),
                title: "Changes still to publish".into(),
                subject: None,
                body: format!(
                    "{saved} profile or contact change(s) did not reach the network before \
                     you logged out. They will be published the next time you log in."
                ),
            },
        ));
    }
}

/// End the session after a task panicked (the shell's scope hook): a lock
/// teardown with `TaskPanicked`, on the Host's worker that owns the
/// context. Runs until the Host's stop is requested: the only sender is
/// the context's own `unlock_panics`, which this worker keeps alive, so the
/// channel never closes by itself (it held every shell-mode stop to the
/// full `WORKER_STOP_DEADLINE`). The stop's own teardown ends the session.
pub(crate) async fn run_panic_teardowns(
    ctx: Arc<DaemonContext>,
    mut panics: tokio::sync::mpsc::UnboundedReceiver<String>,
) {
    loop {
        let task = tokio::select! {
            biased;
            () = ctx.shutdown.requested() => return,
            task = panics.recv() => match task {
                Some(task) => task,
                None => return,
            },
        };
        if transition(&ctx, DaemonState::Locking).is_err() {
            continue;
        }
        teardown(&ctx, EndReason::TaskPanicked(task)).await;
        let _ = transition(&ctx, DaemonState::Locked);
    }
}
