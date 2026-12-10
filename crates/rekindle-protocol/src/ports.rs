//! The Veilid side of the Veilid-free ports (plan C9.1): records over a
//! per-session [`RecordPool`] on a [`VeilidDht`] backend, routes over [`RouteImports`] and
//! [`OwnRoutes`], app messages over a [`RoutingContext`] per safety profile,
//! and the node's own lifecycle.

use std::sync::Arc;
use std::time::Duration;

use rekindle_records::port::{
    check_message_len, AppCallId, AppMessagePort, NodeLifecycle, PeerTarget, PortError, PortEvent,
    RecordPort, RecordStore, RouteClass, RoutePort, RouteState,
};
use rekindle_route::ordered_watch::Follow;
use rekindle_route::own_routes::OwnRoutes;
use rekindle_types::config::SafetyProfile;
use tokio::sync::{mpsc, watch};
use veilid_core::{
    OperationId, RouteId, RoutingContext, Target, VeilidAPI, VeilidAPIError, VeilidUpdate,
};

use crate::dht::backend::{app_routing_context, VeilidDht};
use crate::dht::pool::{value_change, ChangeSink, RecordCloser, RecordPool};
use crate::dht::route_imports::RouteImports;
use crate::node::log_dropped;
use crate::own_routes::VeilidRouteAllocator;

/// A session's record pool per unlock, over the node's API.
pub struct VeilidRecords {
    api: VeilidAPI,
    profile: SafetyProfile,
    ready: Follow<bool>,
    closer: Arc<RecordCloser>,
    changes: ChangeSink,
}

impl VeilidRecords {
    /// Pools over `api` with the DHT safety `profile`; `ready` follows
    /// `public_internet_ready`; `closer` is the node's; `changes` is the
    /// node's consumer of value changes, where a pool publishes one its
    /// read found (lead decision 57).
    #[must_use]
    pub fn new(
        api: VeilidAPI,
        profile: SafetyProfile,
        ready: Follow<bool>,
        closer: Arc<RecordCloser>,
        changes: ChangeSink,
    ) -> Self {
        Self {
            api,
            profile,
            ready,
            closer,
            changes,
        }
    }
}

/// The node's update queue as a [`ChangeSink`]: a change a read found goes
/// where Veilid's own watch reports go, under the same rule (a full queue
/// drops it rather than block the reader, as the update callback does).
#[must_use]
pub fn update_queue_sink(events: mpsc::Sender<PortEvent>) -> ChangeSink {
    Arc::new(move |change| {
        if events.try_send(PortEvent::ValueChange(change)).is_err() {
            log_dropped("ValueChange");
        }
    })
}

impl RecordStore for VeilidRecords {
    fn start_session(&self) -> Result<Arc<dyn RecordPort>, PortError> {
        // The pool's calls run on its own scope, which outlives the unlock
        // scope's shutdown so the pool can still close its records (C7.3).
        let scope = rekindle_lifecycle::SessionScope::new(
            "record pool",
            Arc::new(|task| tracing::error!(task, "record pool task panicked")),
        );
        let backend = VeilidDht::new(&self.api, &self.profile)?;
        Ok(RecordPool::new(
            Arc::new(backend),
            scope,
            self.ready.follow(),
            Arc::clone(&self.closer),
            Arc::clone(&self.changes),
        ))
    }
}

fn route_id(text: &str) -> Result<RouteId, PortError> {
    text.parse::<RouteId>()
        .map_err(|e| PortError::KeyText(format!("route id: {e}")))
}

/// Peers' routes through the node's one importer, and our own.
pub struct VeilidRoutes {
    imports: Arc<RouteImports>,
    own: Arc<OwnRoutes<VeilidRouteAllocator>>,
}

impl VeilidRoutes {
    #[must_use]
    pub fn new(imports: Arc<RouteImports>, own: Arc<OwnRoutes<VeilidRouteAllocator>>) -> Self {
        Self { imports, own }
    }
}

#[async_trait::async_trait]
impl RoutePort for VeilidRoutes {
    fn import(&self, blob: &[u8]) -> Result<PeerTarget, PortError> {
        Ok(PeerTarget::imported(
            self.imports.get_or_import(blob)?.to_string(),
            blob,
        ))
    }

    fn on_dead_remote(&self, dead: &[PeerTarget]) -> Vec<Vec<u8>> {
        // Every target came from `import`, so each parses.
        let ids: Vec<RouteId> = dead
            .iter()
            .filter_map(|t| route_id(t.as_str()).ok())
            .collect();
        self.imports.on_dead_remote(&ids)
    }

    fn invalidate_after_send_failure(&self, target: &PeerTarget) {
        if let Ok(id) = route_id(target.as_str()) {
            self.imports.invalidate_after_send_failure(&id);
        }
    }

    fn take_reimported(&self, target: &PeerTarget) -> bool {
        route_id(target.as_str()).is_ok_and(|id| self.imports.take_reimported(&id))
    }

    fn own_blob(&self, class: RouteClass) -> Option<Vec<u8>> {
        self.own.blob(class)
    }

    fn own_id(&self, class: RouteClass) -> Option<String> {
        self.own.id(class).map(|id| id.to_string())
    }

    fn own_state(&self, class: RouteClass) -> watch::Receiver<RouteState> {
        self.own.state(class)
    }

    async fn available_own(&self, class: RouteClass) -> Vec<u8> {
        self.own.available(class).await
    }

    fn own_age(&self, class: RouteClass) -> Option<Duration> {
        self.own.age(class)
    }

    fn want_own(&self) {
        self.own.want_all();
    }

    fn want_own_class(&self, class: RouteClass) {
        self.own.want(class);
    }

    fn release_own_class(&self, class: RouteClass) {
        self.own.release(class);
    }

    fn replace_own_class(&self, class: RouteClass) {
        self.own.replace(class);
    }

    fn release_retired_own(&self, class: RouteClass, replacement: &[u8]) {
        self.own.release_retired(class, replacement);
    }

    fn on_dead_own(&self, dead: &[String]) {
        // Veilid names every route it reports by the id it issued.
        let ids: Vec<RouteId> = dead.iter().filter_map(|t| route_id(t).ok()).collect();
        self.own.on_dead(&ids);
    }

    fn renew_own(&self) {
        self.own.renew();
    }

    fn release_own(&self) {
        self.own.release_all();
    }

    async fn shutdown_own(&self) {
        self.own.shutdown().await;
    }

    fn attach_budget(
        &self,
        state: rekindle_records::port::RouteBudgetState,
        wall: rekindle_records::port::WallMs,
        save: rekindle_records::port::SaveBudget,
    ) {
        self.own.attach_budget(state, wall, save);
    }

    fn attach_unreadable_budget(&self) {
        self.own.attach_unreadable_budget();
    }

    fn detach_budget(&self) {
        self.own.detach_budget();
    }

    fn spend_budget(&self) -> bool {
        self.own.spend_external()
    }

    fn own_paused(&self) -> watch::Receiver<Option<rekindle_records::port::RoutePauseCause>> {
        self.own.paused()
    }

    fn own_down(&self) -> watch::Receiver<rekindle_types::subscription_events::OwnRouteDownSet> {
        self.own.down()
    }

    fn own_deaths(&self, class: RouteClass) -> rekindle_records::port::OwnDeaths {
        self.own.deaths(class)
    }
}

/// App messages and calls over Safe routes (never `Unsafe`: it leaks the
/// sender to the first relay), the hop count floor-clamped. Every send and
/// call is unpinned (plan RV1): Veilid picks the safety route from its
/// tested pool at that hop count (0.5.8 `route_select.rs:119-124`), kept
/// alive by its 10 s loopback keepalive (`private_route_management.rs:7`),
/// and a call's reply route from the same pool to match it
/// (`rpc_processor/destination.rs:487-520`), so no route of ours is handed
/// to a callee (threat model L2).
pub struct VeilidMessages {
    api: VeilidAPI,
}

impl VeilidMessages {
    #[must_use]
    pub fn new(api: VeilidAPI) -> Self {
        Self { api }
    }

    /// The context of a send or call under `profile`.
    fn context(&self, profile: &SafetyProfile) -> Result<RoutingContext, PortError> {
        app_routing_context(&self.api, profile)
    }
}

/// Translate the app-message contract without inferring which leg failed.
fn send_error(error: &VeilidAPIError) -> PortError {
    let reason = error.to_string();
    match error {
        VeilidAPIError::NoConnection { .. } => PortError::RouteUnusable(reason),
        VeilidAPIError::Timeout => PortError::Timeout(reason),
        VeilidAPIError::TryAgain { .. } => PortError::Unreachable(reason),
        VeilidAPIError::InvalidTarget { .. } | VeilidAPIError::Internal { .. } => {
            PortError::Routing(reason)
        }
        // The node is not running (before start-up, or shutting down at a
        // logout, lock or restart): nothing about the target, so the
        // caller defers and sends again once it runs, never settles.
        VeilidAPIError::NotInitialized | VeilidAPIError::Shutdown => PortError::Closed,
        _ => PortError::Send(reason),
    }
}

#[async_trait::async_trait]
impl AppMessagePort for VeilidMessages {
    async fn send(
        &self,
        target: &PeerTarget,
        profile: &SafetyProfile,
        message: Vec<u8>,
    ) -> Result<(), PortError> {
        check_message_len(&message)?;
        let ctx = self.context(profile)?;
        let route = route_id(target.as_str())?;
        ctx.app_message(Target::RouteId(route), message)
            .await
            .map_err(|error| send_error(&error))
    }

    async fn call(
        &self,
        target: &PeerTarget,
        profile: &SafetyProfile,
        message: Vec<u8>,
    ) -> Result<Vec<u8>, PortError> {
        check_message_len(&message)?;
        let ctx = self.context(profile)?;
        let route = route_id(target.as_str())?;
        ctx.app_call(Target::RouteId(route), message)
            .await
            .map_err(|error| send_error(&error))
    }

    async fn reply(&self, call_id: AppCallId, message: Vec<u8>) -> Result<(), PortError> {
        self.api
            .app_call_reply(OperationId::new(call_id.0), message)
            .await
            .map_err(|e| PortError::Send(format!("app call reply: {e}")))
    }
}

/// The node this process started: detach and stop it.
pub struct VeilidLifecycle {
    api: VeilidAPI,
}

impl VeilidLifecycle {
    #[must_use]
    pub fn new(api: VeilidAPI) -> Self {
        Self { api }
    }
}

#[async_trait::async_trait]
impl NodeLifecycle for VeilidLifecycle {
    async fn detach(&self) -> Result<(), PortError> {
        let result = self.api.detach().await;
        let detached = matches!(&result, Err(VeilidAPIError::Generic { .. }))
            && self.api.get_state().await.is_ok_and(|state| {
                state.attachment.state == veilid_core::AttachmentState::Detached
            });
        detach_result(result, detached)
    }

    async fn shutdown(&self) {
        self.api.clone().shutdown().await;
    }
}

fn detach_result(result: Result<(), VeilidAPIError>, detached: bool) -> Result<(), PortError> {
    match result {
        Ok(()) => Ok(()),
        Err(VeilidAPIError::Generic { .. }) if detached => Ok(()),
        Err(error) => Err(PortError::Node(format!("detach: {error}"))),
    }
}

/// A Veilid update as the transport dispatches it, or `None` for one it
/// does not act on.
#[must_use]
pub fn to_port_event(update: VeilidUpdate) -> Option<PortEvent> {
    Some(match update {
        VeilidUpdate::AppMessage(msg) => PortEvent::AppMessage {
            message: msg.message().to_vec(),
            route: msg.route_id().map(ToString::to_string),
        },
        VeilidUpdate::AppCall(call) => PortEvent::AppCall {
            call_id: AppCallId(call.id().as_u64()),
            message: call.message().to_vec(),
            route: call.route_id().map(ToString::to_string),
        },
        VeilidUpdate::ValueChange(change) => PortEvent::ValueChange(value_change(&change)),
        VeilidUpdate::RouteChange(change) => PortEvent::RouteChange {
            dead: change.dead_routes.iter().map(ToString::to_string).collect(),
            dead_remote: change
                .dead_remote_routes
                .iter()
                .map(ToString::to_string)
                .collect(),
        },
        VeilidUpdate::Attachment(attachment) => PortEvent::Attachment {
            state: attachment.state.to_string(),
            is_attached: attachment.state.is_attached(),
            public_internet_ready: attachment.public_internet_ready,
            reliable_peers: attachment.reliable_peer_count.as_u64(),
            live_peers: attachment.live_peer_count.as_u64(),
            network_size: attachment.estimated_network_size.as_u64(),
            median_latency_us: attachment
                .median_latency
                .map_or_default(veilid_core::TimestampDuration::as_u64),
        },
        VeilidUpdate::Shutdown => PortEvent::Shutdown,
        // Every other variant of veilid-core 0.5.8's `VeilidUpdate`
        // (`veilid_api/types/veilid_state.rs:358-377`, not `non_exhaustive`)
        // is named, so a new upstream variant fails this match at compile
        // time instead of vanishing (plan VU6).
        // Veilid's logs reach our tracing subscriber directly; this is the
        // `ApiTracingLayer` copy (`core_context.rs:100`), not installed.
        VeilidUpdate::Log(_)
        // Peer and byte counts; readiness comes from `Attachment`.
        | VeilidUpdate::Network(_)
        // Echoes the config we started the node with.
        | VeilidUpdate::Config(_) => return None,
    })
}

#[path = "ports_start.rs"]
mod start;
pub use start::VeilidPorts;

#[cfg(test)]
#[path = "ports_tests.rs"]
mod tests;
