//! `RouteImports`: the only importer of peers' private routes (plan C7.2, D4).
//! One per node, for the life of the process.
//!
//! veilid-core 0.5.8's import is idempotent: "It is safe to import the same route
//! more than once and it will return the same route id"
//! (`route_spec_store/route_remote.rs:21-28`). Imported routes live in a
//! 1024-entry LRU with a 5-minute idle expiry that Veilid owns
//! (`route_spec_store/mod.rs:41-44`). Releasing an imported id removes the
//! **shared** entry for every sender in the process and reports it as a dead
//! remote route (`route_spec_store_cache.rs:398-415`). So this cache has no
//! TTL and never releases: a dead route (reported, or failed on send) is only
//! forgotten, since Veilid releases a dead remote route itself
//! (`ping_validator.rs:731-745`) and a second release is an ERROR (plan
//! C7.9e, amending C7.2's single release).

use parking_lot::Mutex;
use rekindle_route::peer_imports::PeerImports;
use veilid_core::{RouteId, VeilidAPI};

use crate::ProtocolError;

/// Imported route ids, by the blob they came from.
#[derive(Debug)]
pub struct RouteImports {
    api: VeilidAPI,
    cache: Mutex<PeerImports<RouteId>>,
}

impl RouteImports {
    #[must_use]
    pub fn new(api: VeilidAPI) -> Self {
        Self {
            api,
            cache: Mutex::new(PeerImports::default()),
        }
    }

    /// The route id for a peer's route blob, importing it the first time.
    ///
    /// # Errors
    /// The blob is not a valid route.
    pub fn get_or_import(&self, blob: &[u8]) -> Result<RouteId, ProtocolError> {
        self.cache.lock().get_or_import(blob, || {
            self.api
                .import_remote_private_route(blob.to_vec())
                .map_err(|e| ProtocolError::RoutingError(format!("import route: {e}")))
        })
    }

    /// Veilid reported these imported routes dead (`RouteChange`): forget
    /// them, without releasing (Veilid already dropped them). Returns their
    /// blobs for the caller's route-change notification.
    pub fn on_dead_remote(&self, dead: &[RouteId]) -> Vec<Vec<u8>> {
        let mut cache = self.cache.lock();
        dead.iter()
            .filter_map(|id| cache.reported_dead(id))
            .collect()
    }

    /// Forget the cached id after a failed dispatch. Veilid owns the import's eviction.
    pub fn invalidate_after_send_failure(&self, id: &RouteId) {
        self.cache.lock().forget_after_failure(id);
    }

    /// Claim the log for the first dispatch after re-import.
    pub fn take_reimported(&self, id: &RouteId) -> bool {
        self.cache.lock().take_reimported(id)
    }
}
