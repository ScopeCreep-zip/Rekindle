use std::sync::Arc;

use rekindle_records::port::PortSet;
use tokio::sync::mpsc;

use super::{
    to_port_event, update_queue_sink, Follow, OwnRoutes, PortEvent, RecordCloser, RouteImports,
    SafetyProfile, VeilidLifecycle, VeilidMessages, VeilidRecords, VeilidRoutes,
};
use crate::error::ProtocolError;
use crate::node::{log_dropped, startup, veilid_update_name, NodeConfig, UPDATE_QUEUE};
use crate::own_routes::VeilidRouteAllocator;

/// A node this process starts, as ports.
pub struct VeilidPorts;

impl VeilidPorts {
    /// Start Veilid (the one startup path, shared with
    /// `RekindleNode::start`) and build its ports: record sessions under the
    /// DHT safety profile `dht`, routes and route allocation gated on
    /// `ready` (`public_internet_ready`), messages, and the node's own
    /// lifecycle. `wall` is the clock port's wall time (milliseconds since
    /// the epoch), which stamps when an own route class went down. Updates
    /// arrive mapped, on a bounded channel; a full channel drops the event
    /// rather than block the core thread.
    ///
    /// # Errors
    /// Veilid failed to start or attach.
    pub async fn start(
        config: &NodeConfig,
        dht: SafetyProfile,
        ready: Follow<bool>,
        wall: rekindle_records::port::WallMs,
    ) -> Result<(PortSet, mpsc::Receiver<PortEvent>), ProtocolError> {
        Self::start_with(dht, ready, wall, |callback| startup(config, callback)).await
    }

    /// Build the ports over a supplied Veilid startup. The contract tests
    /// supply the mock node here because it has no persistent route store.
    ///
    /// # Errors
    /// The supplied startup failed.
    pub async fn start_with<F, Start>(
        dht: SafetyProfile,
        ready: Follow<bool>,
        wall: rekindle_records::port::WallMs,
        start: Start,
    ) -> Result<(PortSet, mpsc::Receiver<PortEvent>), ProtocolError>
    where
        F: std::future::Future<Output = Result<veilid_core::VeilidAPI, ProtocolError>>,
        Start: FnOnce(veilid_core::UpdateCallback) -> F,
    {
        let (event_tx, event_rx) = mpsc::channel::<PortEvent>(UPDATE_QUEUE);
        let changes = update_queue_sink(event_tx.clone());
        let api = start(Arc::new(move |update| {
            let label = veilid_update_name(&update);
            if let Some(event) = to_port_event(update) {
                if event_tx.try_send(event).is_err() {
                    log_dropped(label);
                }
            }
        }))
        .await?;
        let own = OwnRoutes::new(VeilidRouteAllocator::new(api.clone()), ready.clone(), wall);
        let imports = Arc::new(RouteImports::new(api.clone()));
        let ports = PortSet {
            records: Arc::new(VeilidRecords::new(
                api.clone(),
                dht,
                ready,
                RecordCloser::new(),
                changes,
            )),
            routes: Arc::new(VeilidRoutes::new(imports, own)),
            messages: Arc::new(VeilidMessages::new(api.clone())),
            lifecycle: Some(Arc::new(VeilidLifecycle::new(api))),
        };
        Ok((ports, event_rx))
    }
}
