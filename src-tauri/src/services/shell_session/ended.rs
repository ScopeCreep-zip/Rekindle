//! `ShellHooks::ending` and `ended`: what the GUI does at the end of an
//! unlock. The Host's teardown runs between the two: the scope's tasks, the
//! Offline write, the record pool, our routes and the identity's keys and
//! stores.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use rekindle_lifecycle::SessionScope;
use rekindle_node::host::EndReason;
use tauri::Manager as _;

use crate::commands::voice::{shutdown_voice, VoiceShutdownOpts};
use crate::services;
use crate::state::{AppState, SharedState};

/// How long the end waits for us to leave calls and voice (plan C7.27): the
/// `CallEnd`s, the `VoiceLeave` with its channel-session cleanup, stopping
/// voice and the presence row without a voice claim. Past it the task doing
/// them is aborted at its next await (`leave_on_end`); nothing of it is
/// retried.
const LEAVE_ON_END_WAIT: Duration = Duration::from_secs(3);

/// Before the Host cancels the unlock scope, while the session can still
/// send: leave calls and voice (→ E4.1), and flush the peer-reliability
/// counters while the database is open (→ E3.1).
pub(super) async fn ending(state: &SharedState, app: Option<&tauri::AppHandle>) {
    if let Some(app) = app {
        leave_calls_and_voice(app, state).await;
    }
    if let Ok(pool) = state.db.current() {
        services::community::flush_peer_reliability(state, &pool).await;
    }
}

/// The identity is out of the Host: clear what the GUI held of it, and show
/// the login window when the user is signed out.
pub(super) async fn ended(state: &SharedState, app: Option<&tauri::AppHandle>, reason: EndReason) {
    // The audio devices; the loops stopped with the scope.
    shutdown_voice(state, &VoiceShutdownOpts::FULL).await;
    let signed_out = state
        .identity
        .read()
        .as_ref()
        .map(|id| id.public_key.clone());
    clear(state);
    let Some(app) = app else {
        return;
    };
    // The panic shortcut is the unlocked identity's (plan E7.1).
    crate::shortcuts::end_panic_session(app, state).await;
    services::veilid::emit_network_status(app, state);
    // No session, no status: the tray shows the app mark again (plan E7.2).
    crate::tray::show_status(app, None);
    match reason {
        // A terminal may be what locked it: the windows follow all the same.
        EndReason::Lock | EndReason::Logout | EndReason::Deleted => {
            show_login(app, signed_out.as_deref());
        }
        EndReason::TaskPanicked(task) => {
            crate::event_dispatch::emit_notification(
                app,
                rekindle_types::subscription_events::NotificationEvent::SystemAlert {
                    id: uuid::Uuid::new_v4().to_string(),
                    title: "Session ended".into(),
                    subject: None,
                    body: format!(
                        "An internal error ({task}) ended your session. Log in again to continue."
                    ),
                },
            );
            show_login(app, signed_out.as_deref());
        }
        // A failed unlock leaves the login window up; at exit no window
        // follows.
        EndReason::Failed | EndReason::Exit => {}
    }
}

/// Everything the GUI held for the identity, so none of it reaches the
/// next one to log in.
fn clear(state: &AppState) {
    *state.identity.write() = None;
    *state.identity_secret.lock() = None;
    services::preferences::reset(state);
    // A deep link belongs to the user it reached (the Host's teardown
    // cleared the identity's friend state, plan E2.1).
    *state.held_deep_link.lock() = None;
    state.held_links.clear();
    if let Some(nh) = state.node.write().as_mut() {
        nh.profile_dht_key = None;
        nh.friend_list_dht_key = None;
        nh.mailbox_dht_key = None;
    }
    *state.personal_sync_lease.lock() = None;
    state.communities.write().clear();
    // Each cache is the identity's own keyed tree (plan E3.0a).
    crate::state_helpers::clear_meks(state);
    state.dedup_cache.lock().clear();
    state.voice_sender_keys.clear();
    tracing::info!("session state cleared — node still running");
}

/// The login window, with the identity that signed out preselected, and no
/// other window.
fn show_login(app: &tauri::AppHandle, signed_out: Option<&str>) {
    let preselect = match signed_out
        .map(rekindle_types::key_format::public_key_hex)
        .transpose()
    {
        Ok(preselect) => preselect,
        Err(e) => {
            tracing::warn!(error = %e, "the signed-out identity's key is malformed");
            None
        }
    };
    if let Err(e) = crate::windows::open_login(app, preselect.as_ref()) {
        tracing::error!(error = %e, "the login window did not open");
    }
    for (label, window) in app.webview_windows() {
        if label != crate::window_labels::LOGIN {
            let _ = window.destroy();
        }
    }
}

/// End every call and leave the voice channel before the session closes:
/// `CallEnd` to each call peer, `VoiceLeave` to the channel roster, voice
/// shut down, and our community presence row rewritten without its voice
/// claim, so peers drop us at once instead of after 180 s of presence
/// staleness (plan C7.27). The steps and their bound are
/// [`leave_on_end`]'s.
async fn leave_calls_and_voice(app: &tauri::AppHandle, state: &Arc<AppState>) {
    let Ok(pool) = state.db.current() else {
        return;
    };
    let voice_community = state
        .voice_engine
        .lock()
        .as_ref()
        .and_then(|engine| engine.community_id.clone());
    let calls = services::calls_adapter::CallsAdapter::new(Arc::clone(state), app.clone(), pool);
    let voice = services::voice_runtime::build_voice_session_deps(app, state).ok();
    let (shutdown_state, presence_state) = (Arc::clone(state), Arc::clone(state));
    let _ = leave_on_end(
        async move {
            rekindle_calls::signaling::end_all_calls(calls.as_ref(), "signed out").await;
        },
        async move {
            if let Some(voice) = &voice {
                rekindle_voice::session::announce_leave(voice).await;
            }
        },
        async move { shutdown_voice(&shutdown_state, &VoiceShutdownOpts::FULL).await },
        voice_community.map(|community_id| async move {
            services::community::presence::registry::write_our_presence(
                &presence_state,
                &community_id,
            )
            .await;
        }),
        LEAVE_ON_END_WAIT,
    )
    .await;
}

/// The session end's leave, as one task on its own scope that the end
/// waits for up to `wait`: the calls' ends and the voice leave at once,
/// then stopping voice, then the presence row (when we were in a community
/// channel).
///
/// The calls' ends and the voice leave run at once (defect 100): neither
/// uses what the other tears down (a call's media stops only when that call
/// owns the voice engine, and the leave only runs while a community channel
/// holds it), and in one serial budget a slow leave would starve the calls'
/// ends, or the reverse. The leave bounds its own sends inside this wait
/// (`rekindle_types::config::VOICE_LEAVE_HANDOFF`); its channel-session
/// cleanup runs beside them and is bounded only by this wait.
///
/// Past `wait` the step then running is logged and answered, and the task
/// is aborted at its next await, unwinding what it held: a leave message
/// not yet handed off is simply not delivered (nothing retries it), the
/// steps after it do not run, and a presence write already begun is a
/// record-pool call on the pool's own scope, which is never aborted (C7.6g).
async fn leave_on_end(
    calls: impl Future<Output = ()> + Send + 'static,
    voice: impl Future<Output = ()> + Send + 'static,
    shutdown: impl Future<Output = ()> + Send + 'static,
    presence: Option<impl Future<Output = ()> + Send + 'static>,
    wait: Duration,
) -> Result<(), &'static str> {
    let scope = SessionScope::new(
        "session end",
        Arc::new(|task| tracing::error!(task, "session end task panicked")),
    );
    let step = Arc::new(parking_lot::Mutex::new(
        "end calls and announce voice leave",
    ));
    let step_task = Arc::clone(&step);
    scope.spawn_or_drop("leave calls and voice", async move {
        tokio::join!(calls, voice);
        *step_task.lock() = "shut down voice";
        shutdown.await;
        if let Some(presence) = presence {
            *step_task.lock() = "presence row without voice";
            presence.await;
        }
    });
    scope.shutdown(wait).await.map_err(|stuck| {
        let step = *step.lock();
        tracing::info!(step, %stuck, "session end: leaving calls and voice ran past its wait");
        step
    })
}

#[cfg(test)]
#[path = "ended_tests.rs"]
mod tests;
