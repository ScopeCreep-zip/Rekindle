//! `ShellHooks::unlocked` and `own_records`: the GUI's unported unlock
//! stages, in the Host's unlock scope. Each names the step that ports it.

use std::sync::Arc;

use rekindle_lifecycle::SessionScope;
use rekindle_node::host::{OwnRecordKeys, UnlockedView};

use crate::services;
use crate::state::{IdentityState, SharedState, UserStatus};

/// The unlock's keys and projection into `AppState`, the loaders, and, with
/// a window and a node, the network stages.
///
/// # Errors
/// The identity's database cannot be read, or the scope closed while the
/// stages started; the Host then tears the unlock down.
pub(super) async fn run(
    state: &SharedState,
    app: Option<&tauri::AppHandle>,
    view: &UnlockedView,
    scope: &Arc<SessionScope>,
) -> Result<(), String> {
    // What the shell's unported code reads of the unlock (→ E3.1, E4.1).
    *state.identity_secret.lock() = Some(rekindle_secrets::locked::LockedBox::from_bytes(
        &view.secret,
    ));
    *state.identity.write() = Some(IdentityState {
        public_key: view.public_key.clone(),
        display_name: view.display_name.clone(),
        status: UserStatus::Online,
        status_message: String::new(),
    });
    let pool = state.db.current()?;
    let owner = view.public_key.as_str();
    // Call media keys go out on the Host's outbox (plan E2.5).
    services::voice_signaling_adapter::install_media_key_carrier(state);

    // Loaders: preferences (→ E4.1, E5.5). Friends are the Host's (plan
    // E2.1), and so are the communities and their governance (the Host's
    // warm-cache stage, plan E3.1 C1); this shell's live channel keys are
    // the Host's MEK stage's, through `ShellHooks::on_mek_installed` (plan
    // E3.1 C2c) until E3.5 makes the Host's MEK cache the one.
    services::preferences::load(state, &pool, owner).await?;
    services::community::hydrate_peer_reliability(state, &pool).await;
    if let Some(app) = app {
        register_panic_shortcut(state, app, &pool, owner, scope).await?;
    }

    // The network stages need a window to report to and a node.
    let staged = match app {
        Some(app) if state.transport.read().is_some() => {
            let (relay_state, relay_pool, relay_owner) =
                (Arc::clone(state), pool.clone(), owner.to_owned());
            scope
                .spawn_with_token("restore relay offers", move |stop| async move {
                    services::relay::offer::restore_offers(
                        relay_state,
                        relay_pool,
                        relay_owner,
                        stop,
                    )
                    .await;
                })
                .map_err(|e| e.to_string())?;
            network_stages(state, app, &pool, scope).map_err(|e| e.to_string())
        }
        _ => Ok(()),
    };
    // The last stage: a deep link that arrived before the unlock is
    // submitted for review once the unlock is done (plans E2.1, E3.1 D2).
    let held_link = state.held_deep_link.lock().take();
    if let Some(url) = held_link {
        let task_state = Arc::clone(state);
        scope.spawn_or_drop("held deep link", async move {
            crate::deep_links::submit(&task_state, &url).await;
        });
    }
    staged
}

/// The quick wipe's panic shortcut (plan E7.1), registered while the
/// identity is unlocked (`ended` unregisters it): the stored chord now,
/// then each change the Host publishes when an arm or disarm commits
/// (`QuickWipeChanged`), both through `shortcuts::apply_panic_chord`. The
/// Host's stream is taken before the stored chord is read, so an arming
/// that commits in between is still applied.
///
/// # Errors
/// The identity's database cannot be read, the Host's stream did not open,
/// or the scope closed.
async fn register_panic_shortcut(
    state: &SharedState,
    app: &tauri::AppHandle,
    pool: &rekindle_db::Db,
    owner: &str,
    scope: &Arc<SessionScope>,
) -> Result<(), String> {
    use rekindle_ipc::HostApi as _;
    let host = state
        .host
        .current()
        .ok_or("the host is not running the unlock")?;
    let frames = host
        .subscribe(None)
        .await
        .map_err(|e| format!("the host's event stream did not open: {e}"))?;
    let owner = owner.to_string();
    let stored = pool
        .call(move |conn| rekindle_db::repo::preferences::panic_shortcut(conn, &owner))
        .await
        .map_err(|e| format!("the panic shortcut is unreadable: {e}"))?;
    crate::shortcuts::begin_panic_session(app, scope).await;
    crate::shortcuts::apply_panic_chord(app, state, stored.as_deref()).await;
    let (app, state) = (app.clone(), Arc::clone(state));
    scope
        .spawn_with_token("panic shortcut changes", move |stop| async move {
            let mut frames = Some(frames);
            loop {
                let stream = match frames.take() {
                    Some(stream) => stream,
                    None => match host.subscribe(None).await {
                        Ok(stream) => stream,
                        Err(e) => {
                            tracing::error!(error = %e, "the panic shortcut stopped following the host");
                            return;
                        }
                    },
                };
                let apply = |chord: Option<String>| {
                    let (app, state) = (app.clone(), Arc::clone(&state));
                    async move {
                        crate::shortcuts::apply_panic_chord(&app, &state, chord.as_deref()).await;
                    }
                };
                let frames = futures::stream::unfold(stream, |mut stream| async move {
                    stream.next().await.map(|frame| (frame, stream))
                });
                tokio::select! {
                    () = stop.cancelled() => return,
                    end = crate::shortcuts::follow_panic_changes(frames, apply) => {
                        if end == crate::shortcuts::FollowEnd::Stopped {
                            return;
                        }
                    }
                }
            }
        })
        .map_err(|e| e.to_string())
}

/// The unported network stages, each a task of `scope`.
fn network_stages(
    state: &SharedState,
    app: &tauri::AppHandle,
    pool: &rekindle_db::Db,
    scope: &Arc<SessionScope>,
) -> Result<(), rekindle_lifecycle::ScopeClosed> {
    // Voice drop telemetry (→ E4.1).
    services::voice_adapter::spawn_drop_telemetry(state, app, scope)?;

    // Community hydration, rebuild, republish and history catch-up are the
    // Host's network stage (plan E3.1 C2a); each community's presence poll,
    // keepalive and inspect loop start when it hands the records over
    // (`ShellHooks::community_records_ready`).
    services::community::start_peer_reliability_flush(Arc::clone(state), pool.clone());

    // The record our devices share, when this identity has one (→ E5.2).
    let (sync_state, sync_pool) = (Arc::clone(state), pool.clone());
    scope.spawn_or_drop("personal sync", async move {
        if let Err(e) =
            services::cross_device_sync::start_personal_sync_watch(&sync_state, &sync_pool).await
        {
            tracing::warn!(error = %e, "the record shared with other devices is not watched");
        }
    });

    // The desktop's reaction to our routes (→ E3.1/E3.4/E4.1).
    let (route_app, route_state) = (app.clone(), Arc::clone(state));
    scope.spawn_with_token("route reaction", |stop| {
        services::veilid::route_publish::run(route_app, route_state, stop)
    })?;
    // A live 1:1 call's roster follows its peer's route: call signaling
    // carries no routes, so the one route cache is their only source
    // (→ E4.1, which moves the call FSM and this heal into the Host).
    if let Some(node) = state.transport.read().clone() {
        let updates = node.peers().read().updates();
        let heal_state = Arc::clone(state);
        scope.spawn_with_token("call route heal", |stop| {
            services::voice_adapter::heal_call_routes(heal_state, node, updates, stop)
        })?;
    }
    Ok(())
}

/// The Host's own records are up: the keys into the `NodeHandle` projection
/// its readers use. The community keys we hold behind are the Host's
/// community sync phase's to ask for, never the shell's (FX3).
pub(super) fn own_records(state: &SharedState, keys: &OwnRecordKeys) {
    if let Some(nh) = state.node.write().as_mut() {
        nh.profile_dht_key.clone_from(&keys.profile);
        nh.friend_list_dht_key.clone_from(&keys.friend_list);
        nh.mailbox_dht_key.clone_from(&keys.mailbox);
    }
}
