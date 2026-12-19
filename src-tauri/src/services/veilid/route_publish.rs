//! The desktop's reaction to our own routes (plan C7.9b, E1.1).
//!
//! `OwnRoutes` (rekindle-protocol) owns allocation, death and release, and
//! the transport's one route republisher writes a new general blob to our
//! profile and mailbox. This task, in the unlock scope, rewrites the
//! surfaces the shell still owns, since a reallocated route has a new id and
//! a new blob (`route_allocate.rs`):
//! - General: a voice re-announce (→ E4.1). Members re-learn the route
//!   from our member record (`M`/6), and the presence row carries no route
//!   (ADR 0011), so a route change rewrites no row;
//! - Media: a voice re-announce only. The media route is connection data
//!   for a call, so it rides the call's signaling (plan C7.15).
//!
//! Every change also refreshes the network status the window shows.

use std::sync::Arc;

use rekindle_records::port::{RouteClass, RouteState};
use tokio_util::sync::CancellationToken;

use crate::state::AppState;
use crate::state_helpers;

/// Follow both route classes until `stop`. Changes already seen when this
/// starts are the unlock's (its own-records stage reads the current blob).
pub(crate) async fn run(
    app_handle: tauri::AppHandle,
    state: Arc<AppState>,
    stop: CancellationToken,
) {
    let Some(routes) = state_helpers::own_routes(&state) else {
        return;
    };
    let mut general = routes.state(RouteClass::General);
    let mut media = routes.state(RouteClass::Media);
    general.borrow_and_update();
    media.borrow_and_update();
    super::emit_network_status(&app_handle, &state);
    loop {
        // Biased: stop first (a lock republishes nothing more), then
        // General before Media, so two changes at one instant are handled
        // in one order. Each arm is ready only once per route change.
        let (class, route) = tokio::select! {
            biased;
            () = stop.cancelled() => return,
            changed = general.changed() => {
                if changed.is_err() {
                    return;
                }
                (RouteClass::General, general.borrow_and_update().clone())
            }
            changed = media.changed() => {
                if changed.is_err() {
                    return;
                }
                (RouteClass::Media, media.borrow_and_update().clone())
            }
        };
        super::emit_network_status(&app_handle, &state);
        if let RouteState::Available { blob } = route {
            match class {
                RouteClass::General => republish_general(&state, &blob).await,
                RouteClass::Media => republish_media(&state).await,
            }
        }
    }
}

async fn republish_general(state: &Arc<AppState>, blob: &[u8]) {
    // Members re-learn our route from our `M`/6, which the Host's member
    // routes loop rewrites on every new `Available` blob (plan E3.4 S4),
    // never from a gossip re-announce.
    crate::services::voice_adapter::reannounce_voice_route(state).await;
    // A key held behind is asked for by the Host's community sync phase
    // on its own tick, never from here (FX3).
    tracing::info!(blob_len = blob.len(), "own route republished");
}

async fn republish_media(state: &Arc<AppState>) {
    crate::services::voice_adapter::reannounce_voice_route(state).await;
    tracing::info!("own media route republished");
}
