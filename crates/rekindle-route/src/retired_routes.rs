//! Keep a retired route allocated while its inbound calls can still answer.

use std::sync::Arc;

use super::{OwnRoutes, RouteAllocator, RouteClass};

impl<A: RouteAllocator> OwnRoutes<A> {
    /// Drain the currently retired routes after their replacement is available.
    pub fn release_retired(self: &Arc<Self>, class: RouteClass, replacement: &[u8]) {
        let slot = self.slot(class);
        let current = slot.current.lock();
        if current.as_ref().is_none_or(|live| live.blob != replacement) {
            return;
        }
        let now = tokio::time::Instant::now();
        let deadline = now + rekindle_types::config::RETIRED_ROUTE_DRAIN;
        let mut retiring = self.slot(class).retiring.lock();
        if retiring.iter().all(|entry| entry.drain_until.is_some()) {
            return;
        }
        for entry in retiring.iter_mut() {
            entry.drain_until.get_or_insert(deadline);
        }
        drop(retiring);
        drop(current);
        let owner = Arc::clone(self);
        self.scope
            .spawn_with_token_or_drop("retired route drain", move |stop| async move {
                if stop
                    .run_until_cancelled(tokio::time::sleep_until(deadline))
                    .await
                    .is_some()
                {
                    let drained: Vec<_> = owner
                        .slot(class)
                        .retiring
                        .lock()
                        .extract_if(.., |entry| {
                            entry.drain_until.is_some_and(|at| at <= deadline)
                        })
                        .collect();
                    for entry in drained {
                        owner.alloc.release(&entry.live.id);
                    }
                }
            });
    }
}
