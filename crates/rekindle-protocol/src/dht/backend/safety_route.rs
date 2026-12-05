//! A tested, session-owned safety route for DHT writes. Stock Veilid can
//! prune an automatic route between selecting it and assembling it for an
//! RPC. Manual routes are outside that pruning and can be selected by ID.

use std::sync::{Arc, Weak};

use parking_lot::Mutex;
use rekindle_records::port::{DhtCallError, DhtErrorKind};
use rekindle_route::own_routes::RouteAllocator as _;
use veilid_core::{RouteId, RoutingContext, SafetySelection};

use crate::own_routes::{route_lost_during_allocation, VeilidRouteAllocator};

use super::{dht_error, preferred_routing_context, route_unavailable};

#[derive(Default)]
pub(crate) struct Deaths(Mutex<Vec<Weak<Mutex<State>>>>);

impl Deaths {
    pub(crate) fn subscribe(&self, route: &SafetyRoute) {
        let mut routes = self.0.lock();
        routes.retain(|route| route.strong_count() != 0);
        routes.push(Arc::downgrade(&route.state));
    }

    pub(crate) fn report(&self, dead: &[RouteId]) {
        for state in self.0.lock().iter().filter_map(Weak::upgrade) {
            state.lock().on_dead(dead);
        }
    }
}

#[derive(Default)]
enum State {
    #[default]
    Idle,
    /// Remember deaths delivered between the API allocating the route and
    /// handing its ID back to us.
    Allocating(Vec<RouteId>),
    Live(RouteId, RoutingContext),
}

impl State {
    fn on_dead(&mut self, dead: &[RouteId]) {
        match self {
            Self::Allocating(seen) => seen.extend_from_slice(dead),
            Self::Live(id, _) if dead.contains(id) => {
                tracing::debug!(route = %id, "preferred DHT write route died");
                *self = Self::Idle;
            }
            _ => {}
        }
    }
}

pub(crate) struct SafetyRoute {
    allocator: VeilidRouteAllocator,
    base: RoutingContext,
    allocating: tokio::sync::Mutex<()>,
    state: Arc<Mutex<State>>,
}

impl SafetyRoute {
    pub(super) fn new(base: RoutingContext) -> Self {
        Self {
            allocator: VeilidRouteAllocator::new(base.api()),
            base,
            allocating: tokio::sync::Mutex::new(()),
            state: Arc::default(),
        }
    }

    pub(super) fn on_dead(&self, dead: &[RouteId]) {
        self.state.lock().on_dead(dead);
    }

    pub(super) fn is_current(&self, id: &RouteId) -> bool {
        matches!(&*self.state.lock(), State::Live(current, _) if current == id)
    }

    pub(super) fn current(&self) -> Option<(RouteId, RoutingContext)> {
        match &*self.state.lock() {
            State::Live(id, context) => Some((id.clone(), context.clone())),
            _ => None,
        }
    }

    pub(super) async fn context(&self) -> Result<(RouteId, RoutingContext), DhtCallError> {
        if let Some(current) = self.current() {
            return Ok(current);
        }
        let _allocating = self.allocating.lock().await;
        {
            let mut state = self.state.lock();
            if let State::Live(id, context) = &*state {
                return Ok((id.clone(), context.clone()));
            }
            *state = State::Allocating(Vec::new());
        }
        let result = self.allocate().await;
        let mut state = self.state.lock();
        let previous = std::mem::take(&mut *state);
        let (id, context) = result?;
        if matches!(previous, State::Allocating(dead) if dead.contains(&id)) {
            return Err(route_unavailable("DHT safety route died during allocation"));
        }
        *state = State::Live(id.clone(), context.clone());
        tracing::debug!(route = %id, "preferred DHT write route allocated");
        Ok((id, context))
    }

    async fn allocate(&self) -> Result<(RouteId, RoutingContext), DhtCallError> {
        let SafetySelection::Safe(spec) = self.base.safety() else {
            unreachable!("the DHT backend constructs an explicitly safe routing context");
        };
        let id = self
            .allocator
            .allocate_safety(&spec)
            .await
            .map_err(|error| {
                tracing::debug!(?error, "Veilid DHT safety route allocation failed");
                let mut error_kind = dht_error(&error);
                if route_lost_during_allocation(&error) {
                    error_kind.kind = DhtErrorKind::TryAgain;
                }
                error_kind
            })?;
        match preferred_routing_context(&self.base, spec, id.clone()) {
            Ok(context) => Ok((id, context)),
            Err(error) => {
                self.allocator.release(&id);
                Err(dht_error(&error))
            }
        }
    }

    pub(super) fn id(&self) -> Option<RouteId> {
        self.current().map(|(id, _)| id)
    }
}

impl Drop for SafetyRoute {
    fn drop(&mut self) {
        let state = std::mem::take(&mut *self.state.lock());
        if let State::Live(id, _) = state {
            self.allocator.release(&id);
        }
    }
}
