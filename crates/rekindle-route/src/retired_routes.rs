//! Keep a retired route allocated while its inbound calls can still answer.

use std::sync::Arc;

use parking_lot::Mutex;
use tokio::time::Instant;

use super::{OwnRoutes, RouteAllocator, RouteClass, CLASSES};

pub(super) struct Retired<Id> {
    id: Id,
    drain_until: Option<Instant>,
}

impl<A: RouteAllocator> OwnRoutes<A> {
    fn retirement_queue(&self, class: Option<RouteClass>) -> &Mutex<Vec<Retired<A::Id>>> {
        match class {
            Some(class) => &self.slot(class).retiring,
            None => &self.retiring_relays,
        }
    }

    pub(super) fn hold_for_replacement(&self, class: RouteClass, id: A::Id) {
        self.retirement_queue(Some(class)).lock().push(Retired {
            id,
            drain_until: None,
        });
    }

    /// Drain the currently retired routes after their replacement is available.
    pub fn release_retired(self: &Arc<Self>, class: RouteClass, replacement: &[u8]) {
        let current = self.slot(class).current.lock();
        if current
            .as_ref()
            .is_some_and(|live| live.blob == replacement)
        {
            self.start_drain(Some(class), None);
        }
    }

    pub(super) fn drain_live_class(self: &Arc<Self>, class: RouteClass) {
        let mut live = self.slot(class).current.lock();
        self.start_drain(Some(class), live.take().map(|route| route.id));
    }

    /// Retire a relay route after its replacement is acknowledged or it is revoked.
    pub fn retire_relay(self: &Arc<Self>, id: A::Id) {
        self.start_drain(None, Some(id));
    }

    /// How many retired routes of the class remain allocated.
    #[must_use]
    pub fn retiring(&self, class: RouteClass) -> usize {
        self.retirement_queue(Some(class)).lock().len()
    }

    fn start_drain(self: &Arc<Self>, class: Option<RouteClass>, id: Option<A::Id>) {
        let deadline = Instant::now() + rekindle_types::config::RETIRED_ROUTE_DRAIN;
        let mut queue = self.retirement_queue(class).lock();
        if self.scope.token().is_cancelled() {
            if let Some(id) = id {
                self.alloc.release(&id);
            }
            return;
        }
        if let Some(id) = id {
            if queue.iter().all(|route| route.id != id) {
                queue.push(Retired {
                    id,
                    drain_until: None,
                });
            }
        }
        if queue.iter().all(|entry| entry.drain_until.is_some()) {
            return;
        }
        for entry in queue.iter_mut() {
            entry.drain_until.get_or_insert(deadline);
        }
        drop(queue);
        let owner = Arc::clone(self);
        self.scope
            .spawn_with_token_or_drop("retired route drain", move |stop| async move {
                if stop
                    .run_until_cancelled(tokio::time::sleep_until(deadline))
                    .await
                    .is_some()
                {
                    let drained: Vec<_> = owner
                        .retirement_queue(class)
                        .lock()
                        .extract_if(.., |entry| {
                            entry.drain_until.is_some_and(|at| at <= deadline)
                        })
                        .collect();
                    for entry in drained {
                        owner.alloc.release(&entry.id);
                    }
                }
            });
    }

    pub(super) fn release_retiring_now(&self, class: Option<RouteClass>) {
        let retired = std::mem::take(&mut *self.retirement_queue(class).lock());
        for entry in retired {
            self.alloc.release(&entry.id);
        }
    }

    pub(super) fn forget_dead_retiring(&self, dead: &[A::Id]) {
        for class in CLASSES.into_iter().map(Some).chain([None]) {
            self.retirement_queue(class)
                .lock()
                .retain(|entry| !dead.contains(&entry.id));
        }
    }
}
