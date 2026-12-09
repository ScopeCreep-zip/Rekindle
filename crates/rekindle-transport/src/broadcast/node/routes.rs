//! Our own routes on both hosts (plan C7.9d, E1.1): the route port
//! allocates, heals and releases them; this module is the one republisher
//! of a new personal route blob wherever peers read it, and backstops a
//! class whose allocation failed for good.

use std::sync::Arc;

use rekindle_records::port::{PeerTarget, RouteClass, RoutePort, RouteState};
use tokio::sync::mpsc;

use super::TransportNode;
use crate::error::{Result, TransportError};
use crate::handler::{InboundHandler, TransportEvent};
use crate::shared::SharedState;

impl TransportNode {
    /// A send target for `route_blob`, imported through the process's one
    /// route importer (plan C7.3, D4): an already-imported blob is a cache
    /// hit, never a second import.
    ///
    /// # Errors
    /// The blob does not decode or import.
    pub fn import_route(&self, route_blob: &[u8]) -> Result<PeerTarget> {
        self.ports
            .routes
            .import(route_blob)
            .map_err(|_| TransportError::RouteImportFailed {
                peer: "the peer".into(),
                reason: "invalid or unavailable route".into(),
            })
    }

    /// Send an unframed payload over a peer's route with the selected traffic profile.
    pub async fn send_route_blob(
        &self,
        blob: &[u8],
        class: rekindle_types::message::MessageClass,
        payload: Vec<u8>,
    ) -> Result<()> {
        let target = self.import_route(blob)?;
        self.ports
            .messages
            .send(&target, self.config.safety.for_class(class), payload)
            .await
            .map_err(|error| crate::broadcast::send::send_failure(&error))
    }
}

/// Republish our personal route blob to the profile's route subkey and
/// the mailbox: `Some(true)` when both landed, `Some(false)` when one
/// missed (the liveness publisher retries it, plan RH1r-c O3). Without an
/// unlocked session, or before its own-records stage has the keys, there
/// is nothing to write to (`None`): that stage publishes the then-current
/// blob itself (`rekindle_node::host::own_records`). `route_id` is the
/// General route's id while `blob` is still its blob, for the trace line
/// (`crate::route_trace`, plan RD2).
pub(crate) async fn publish_personal_route(
    session: &Arc<parking_lot::RwLock<Option<crate::session::Session>>>,
    shared: &Arc<SharedState>,
    blob: &[u8],
    route_id: Option<&str>,
) -> Option<bool> {
    let (profile_key, mailbox_key) = {
        let guard = session.read();
        match guard.as_ref() {
            Some(s) => (
                s.identity.profile_dht_key.clone(),
                s.identity.mailbox_dht_key.clone(),
            ),
            None => return None,
        }
    };
    if profile_key.is_empty() && mailbox_key.is_empty() {
        return None;
    }
    let pool = shared.records()?;
    let mut landed = true;
    if !profile_key.is_empty() {
        match rekindle_protocol::dht::profile::set_own_profile_subkey(
            pool.as_ref(),
            &profile_key,
            crate::payload::dht_types::PROFILE_SUBKEY_ROUTE_BLOB,
            blob.to_vec(),
        )
        .await
        {
            Ok(outcome) if !outcome.missed() => {}
            Ok(outcome) => {
                landed = false;
                tracing::warn!(
                    ?outcome,
                    "personal route: profile republish not at consensus"
                );
            }
            Err(e) => {
                landed = false;
                tracing::warn!(error = %e, "personal route: profile republish failed");
            }
        }
    }
    if !mailbox_key.is_empty() {
        match rekindle_protocol::dht::mailbox::update_mailbox_route(
            pool.as_ref(),
            &mailbox_key,
            blob,
        )
        .await
        {
            Ok(outcome) if !outcome.missed() => {}
            Ok(outcome) => {
                landed = false;
                tracing::warn!(
                    ?outcome,
                    "personal route: mailbox republish not at consensus"
                );
            }
            Err(e) => {
                landed = false;
                tracing::warn!(error = %e, "personal route: mailbox republish failed");
            }
        }
    }
    crate::route_trace::published(RouteClass::General, route_id, blob, landed);
    Some(landed)
}

/// Told when a route changed (the handler's network status), when the node
/// dispatches its own events; the adopted node has no handler until E5.7.
pub(super) type OnRoutesChanged =
    Box<dyn Fn() -> futures::future::BoxFuture<'static, ()> + Send + Sync>;

/// [`OnRoutesChanged`] for `handler`.
pub(super) fn notify_handler<H: InboundHandler>(handler: Arc<H>) -> OnRoutesChanged {
    Box::new(move || {
        let handler = Arc::clone(&handler);
        Box::pin(async move { handler.on_event(TransportEvent::RoutesChanged).await })
    })
}

/// Follow our routes until shutdown, on both hosts (plan E1.1): every
/// change is reported, and a new general blob is offered to the one
/// republisher (`liveness::owner::run_publisher`, plan RH1r-c), which
/// paces it into the session's profile and mailbox; dropping `offers` at
/// shutdown ends it and the self-tests. The watchdog tick wants
/// both classes again, a no-op while a route is live or allocating, so a
/// class whose allocation failed for good is retried. Routes are wanted from
/// node-ready, unlocked or not (C7.9b). They are never rotated on a timer;
/// a route Veilid reports dead in `RouteChange` is replaced by `OwnRoutes`,
/// and one our self-test finds dead by the liveness tasks (RH1r-c).
pub(super) async fn run_route_publisher(
    on_change: Option<OnRoutesChanged>,
    routes: Arc<dyn RoutePort>,
    watchdog_secs: u64,
    mut shutdown_rx: mpsc::Receiver<()>,
    offers: Vec<tokio::sync::watch::Sender<Option<Vec<u8>>>>,
) {
    let mut general = routes.own_state(RouteClass::General);
    let mut media = routes.own_state(RouteClass::Media);
    let mut interval =
        tokio::time::interval(tokio::time::Duration::from_secs(watchdog_secs.max(1)));
    interval.tick().await; // skip immediate first tick
    loop {
        // Biased, shutdown first: a shutdown beside a route change offers
        // no blob to a stopping republisher. General before Media keeps
        // two changes at one instant in one order; none of the arms is
        // ready again until its source changes or the interval's period.
        tokio::select! {
            biased;
            _ = shutdown_rx.recv() => {
                tracing::info!("route publisher shutting down");
                break;
            }
            changed = general.changed() => {
                if changed.is_err() {
                    break;
                }
                let state = general.borrow_and_update().clone();
                if let Some(on_change) = &on_change {
                    on_change().await;
                }
                // A withdrawal publishes the empty route (plan RV1g):
                // readers take an empty blob as no route.
                let blob = match state {
                    RouteState::Available { blob } => Some(blob),
                    RouteState::Withdrawn => Some(Vec::new()),
                    _ => None,
                };
                if let Some(blob) = blob {
                    // The publisher's first, then the self-tests': one
                    // order every run (RK1).
                    for offer in &offers {
                        offer.send_replace(Some(blob.clone()));
                    }
                }
            }
            changed = media.changed() => {
                if changed.is_err() {
                    break;
                }
                media.borrow_and_update();
                if let Some(on_change) = &on_change {
                    on_change().await;
                }
            }
            _ = interval.tick() => routes.want_own(),
        }
    }
}
