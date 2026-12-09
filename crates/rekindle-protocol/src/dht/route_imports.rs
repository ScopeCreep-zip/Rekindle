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

use std::collections::{HashMap, HashSet};

use parking_lot::Mutex;
use veilid_core::{RouteId, VeilidAPI};

use crate::ProtocolError;

/// Imported route ids, by the blob they came from.
#[derive(Debug)]
pub struct RouteImports {
    api: VeilidAPI,
    cache: Mutex<Imports>,
}

#[derive(Debug, Default)]
struct Imports {
    by_blob: HashMap<Vec<u8>, RouteId>,
    by_id: HashMap<RouteId, Vec<u8>>,
    evicted: HashSet<RouteId>,
    reimported: HashSet<RouteId>,
}

impl RouteImports {
    #[must_use]
    pub fn new(api: VeilidAPI) -> Self {
        Self {
            api,
            cache: Mutex::new(Imports::default()),
        }
    }

    /// The route id for a peer's route blob, importing it the first time.
    ///
    /// # Errors
    /// The blob is not a valid route.
    pub fn get_or_import(&self, blob: &[u8]) -> Result<RouteId, ProtocolError> {
        let mut cache = self.cache.lock();
        if let Some(id) = cache.by_blob.get(blob) {
            return Ok(id.clone());
        }
        let id = self
            .api
            .import_remote_private_route(blob.to_vec())
            .map_err(|e| ProtocolError::RoutingError(format!("import route: {e}")))?;
        cache.by_blob.insert(blob.to_vec(), id.clone());
        cache.by_id.insert(id.clone(), blob.to_vec());
        if cache.evicted.remove(&id) {
            cache.reimported.insert(id.clone());
        }
        Ok(id)
    }

    /// Veilid reported these imported routes dead (`RouteChange`): forget
    /// them, without releasing (Veilid already dropped them). Returns their
    /// blobs for the caller's route-change notification.
    pub fn on_dead_remote(&self, dead: &[RouteId]) -> Vec<Vec<u8>> {
        let mut cache = self.cache.lock();
        dead.iter()
            .filter_map(|id| {
                let blob = cache.by_id.remove(id)?;
                cache.by_blob.remove(&blob);
                cache.reimported.remove(id);
                cache.evicted.insert(id.clone());
                Some(blob)
            })
            .collect()
    }

    /// Forget the cached id after a failed dispatch. Veilid owns the import's eviction.
    pub fn invalidate_after_send_failure(&self, id: &RouteId) {
        let mut cache = self.cache.lock();
        if let Some(blob) = cache.by_id.remove(id) {
            cache.by_blob.remove(&blob);
        }
    }

    /// Claim the log for the first dispatch after re-import.
    pub fn take_reimported(&self, id: &RouteId) -> bool {
        self.cache.lock().reimported.remove(id)
    }
}
