//! Veilid-backed [`VoiceFrameSender`] for the desktop voice path.
//!
//! This is the sanctioned adapter layer — `src-tauri` may use
//! `veilid-core`, so the RoutingContext / RouteId / `app_message`
//! plumbing that used to live inside `rekindle-voice::transport` lives
//! here instead, keeping the voice crate free of `veilid-core`
//! (Invariant 2). Routes are resolved through the process's one importer
//! (`RouteImports`, plan C7.6). This sender used to keep its own map and
//! release imported routes, and a release removes the **shared** import
//! for every sender in the process, so a voice heal dropped the chat route
//! to the same peer.

use std::sync::Arc;

use async_trait::async_trait;
use rekindle_protocol::dht::route_imports::RouteImports;
use rekindle_protocol::ports::retry_local_selection;
use rekindle_types::message::MessageClass;
use rekindle_voice::{VoiceError, VoiceFrameSender};
use veilid_core::{RouteId, RoutingContext, Target, VeilidAPI, VeilidAPIError};

/// Forget the peer's route in the shared importer only when the send's
/// error shows **their** route unusable (`rekindle_protocol::ports::
/// peer_route_unusable`, the DM send path's rule, plan C7.9e). Our own
/// side's `NoConnection`/`InvalidTarget` (our safety route released at a
/// call's teardown, its first hop down, our node info unpublished) keeps
/// it: the importer is shared, so forgetting it there dropped the peer's
/// DM route too (live finding CR3).
fn forget_if_peer_side(e: &VeilidAPIError, forget: impl FnOnce()) {
    if rekindle_protocol::ports::peer_route_unusable(e) {
        forget();
    }
}

pub struct VeilidVoiceFrameSender {
    routing_context: RoutingContext,
    route_imports: Arc<RouteImports>,
}

impl VeilidVoiceFrameSender {
    /// # Errors
    /// The voice routing context could not be built.
    pub fn new(api: &VeilidAPI, route_imports: Arc<RouteImports>) -> Result<Self, VoiceError> {
        Ok(Self {
            routing_context: Self::build_voice_routing_context(api)?,
            route_imports,
        })
    }

    /// Build the voice routing context: a four-hop Tor-class Safe route
    /// (sender hidden behind an ephemeral route id) with `LowLatency`
    /// stability and PreferUnordered sequencing ([`MessageClass::Voice`],
    /// plan VU decision 2: media keeps UDP, to the peer's Media route,
    /// itself PreferUnordered) — the lowest-latency variant that is still
    /// anonymous.
    /// Voice never uses `SafetySelection::Unsafe`: a vulnerable user's
    /// real node identity must not be exposed to a relay just to shave
    /// latency, and Unsafe routing is gated behind veilid-core's
    /// `footgun-nodeid-target` feature, which we never enable.
    fn build_voice_routing_context(api: &VeilidAPI) -> Result<RoutingContext, VoiceError> {
        rekindle_protocol::dht::backend::app_routing_context(
            api,
            &rekindle_route::profile::profile_for_class(MessageClass::Voice),
        )
        .map_err(|e| VoiceError::Transport(e.to_string()))
    }
}

#[async_trait]
impl VoiceFrameSender for VeilidVoiceFrameSender {
    async fn send_voice_frame(&self, route_blob: &[u8], data: Vec<u8>) -> Result<(), VoiceError> {
        let route_id = self
            .route_imports
            .get_or_import(route_blob)
            .map_err(|e| VoiceError::Transport(format!("import route: {e}")))?;
        send_imported_frame(
            &route_id,
            data,
            |route, payload| {
                self.routing_context
                    .app_message(Target::RouteId(route), payload)
            },
            || self.route_imports.invalidate_after_send_failure(&route_id),
        )
        .await
    }
}

async fn send_imported_frame<F>(
    route: &RouteId,
    data: Vec<u8>,
    send: impl Fn(RouteId, Vec<u8>) -> F,
    forget: impl FnOnce(),
) -> Result<(), VoiceError>
where
    F: std::future::Future<Output = Result<(), VeilidAPIError>>,
{
    match retry_local_selection(data, |payload| send(route.clone(), payload)).await {
        Ok(()) => Ok(()),
        Err(e) => {
            forget_if_peer_side(&e, forget);
            Err(VoiceError::Transport(format!("app_message: {e}")))
        }
    }
}

#[cfg(test)]
#[path = "frame_sender_tests.rs"]
mod tests;
