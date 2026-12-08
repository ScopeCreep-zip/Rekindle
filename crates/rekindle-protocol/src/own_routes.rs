//! The Veilid allocator behind `rekindle_route::own_routes::OwnRoutes`, the
//! node's private routes, one owner per route class (plan C7.9a, D4 "own
//! routes react to `RouteChange`"). One per node, like `RouteImports`.
//!
//! Published veilid-core 0.5.8 route behavior:
//! - `RouteChange.dead_routes` lists routes that died **or were released**
//!   (`veilid_api/types/veilid_state.rs:272-278`), so the live owner forgets it.
//!   The registry retains its row until startup verifies Veilid no longer
//!   knows the id.
//! - Allocation returns `TryAgain` until PublicInternet peer info is
//!   published, with too few nodes, or when the new route fails its test
//!   (`route_allocate.rs:170-176,212`, `api.rs:831-839`). A route that
//!   disappears before publication also needs a fresh allocation.
//! - A manual route has no lifetime: Veilid tests it and kills it on a
//!   failed test, and persists it across restarts. So a route that is
//!   replaced while live is released here, or it would live on unused.
//!
//! Allocation is single-flight per class and starts once the node is ready
//! (`public_internet_ready`), so the route exists before login and login
//! is reachable at once (owner, 2026-10-07: login and "Connected" are
//! paired). Logout releases the session's routes and allocates fresh ones
//! for the next login: a route is never shared by two identities, which
//! would link them.

use std::future::Future;

use async_trait::async_trait;
use rekindle_records::port::RouteClass;
use rekindle_route::own_routes::{AllocError, RouteAllocator};
use rekindle_types::config::RECEIVE_ROUTE_HOP_COUNT;
use veilid_core::{RouteBlob, RouteId, VeilidAPI, VeilidAPIError, VeilidAPIResult};

use crate::own_route_registry;

/// Keep app-owned receive routes outside the automatic pool's depths.
/// General and relay offers use Veilid's default ordering and stability.
pub fn private_route_spec(class: RouteClass) -> veilid_core::PrivateSpec {
    let mut spec = veilid_core::PrivateSpec {
        hop_count: usize::from(RECEIVE_ROUTE_HOP_COUNT),
        ..Default::default()
    };
    if class == RouteClass::Media {
        spec.stability = veilid_core::Stability::LowLatency;
        spec.sequencing = veilid_core::Sequencing::PreferUnordered;
    }
    spec
}

pub struct VeilidRouteAllocator {
    api: VeilidAPI,
}

impl VeilidRouteAllocator {
    #[must_use]
    pub fn new(api: VeilidAPI) -> Self {
        Self { api }
    }

    pub(crate) fn release_id(api: &VeilidAPI, id: RouteId) -> VeilidAPIResult<()> {
        api.release_private_route(id)
    }

    pub(crate) async fn allocate_with(
        &self,
        allocate: impl Future<Output = VeilidAPIResult<RouteBlob>>,
    ) -> Result<(RouteId, Vec<u8>), AllocError> {
        let table = own_route_registry::open(&self.api)
            .await
            .map_err(|_| AllocError::Fatal("could not open the own route registry".into()))?;
        let route = allocate.await.map_err(allocation_error)?;
        if own_route_registry::record(&table, &route.route_id)
            .await
            .is_err()
        {
            self.release(&route.route_id);
            return Err(AllocError::Fatal(
                "could not record the allocated route".into(),
            ));
        }
        Ok((route.route_id, route.blob))
    }
}

fn allocation_error(error: VeilidAPIError) -> AllocError {
    match error {
        VeilidAPIError::TryAgain { message } => AllocError::TryAgain(message),
        // Stock Veilid can drop a route between testing it and returning a
        // published blob. These errors come from assemble_private_route_set
        // and mark_route_published. There is no live allocation to keep.
        VeilidAPIError::InvalidTarget { message }
            if matches!(
                message.as_str(),
                "route id does not exist" | "route does not exist"
            ) =>
        {
            AllocError::TryAgain(message)
        }
        error => AllocError::Fatal(error.to_string()),
    }
}

#[async_trait]
impl RouteAllocator for VeilidRouteAllocator {
    type Id = RouteId;

    async fn allocate(&self, class: RouteClass) -> Result<(Self::Id, Vec<u8>), AllocError> {
        self.allocate_with(self.api.new_custom_private_route(private_route_spec(class)))
            .await
    }

    fn hop_count(&self, _class: RouteClass) -> Option<usize> {
        self.api
            .config()
            .ok()
            .map(|_| usize::from(RECEIVE_ROUTE_HOP_COUNT))
    }

    fn release(&self, id: &Self::Id) {
        if Self::release_id(&self.api, id.clone()).is_err() {
            tracing::debug!("releasing own route failed");
        }
    }
}

#[cfg(test)]
#[path = "own_routes_tests.rs"]
mod tests;
