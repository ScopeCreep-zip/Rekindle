//! Allocate relay receive routes with the same retry policy as the other routes.

use std::sync::Arc;

use rekindle_lifecycle::SessionScope;
use tokio_util::sync::CancellationToken;

use crate::own_route_down::{failed_test_streak, SLOW_AFTER_FAILED_TESTS, SLOW_BACKOFF};

use super::{next_backoff, AllocError, OwnRoutes, RouteAllocator, RouteClass};

fn budget_spent() -> AllocError {
    AllocError::Fatal("new-route budget unavailable; relay offer paused".into())
}

fn stopped() -> AllocError {
    AllocError::Fatal("relay allocation stopped with the session".into())
}

impl<A: RouteAllocator> OwnRoutes<A> {
    /// Allocate a relay route. A failed attempt costs no new-route token.
    ///
    /// # Errors
    /// The session closed, its route budget ran out, or the allocator failed.
    pub async fn allocate_relay(
        self: &Arc<Self>,
        session: &SessionScope,
    ) -> Result<(A::Id, Vec<u8>), AllocError> {
        let stop = session.token();
        let owner = Arc::clone(self);
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.scope
            .spawn_with_token("relay route allocation", move |node_stop| async move {
                let result = owner.allocate_relay_until_stopped(&stop, &node_stop).await;
                if let Err(Ok((id, _))) = tx.send(result) {
                    owner.alloc.release(&id);
                }
            })
            .map_err(|_| stopped())?;
        rx.await.map_err(|_| stopped())?
    }

    async fn allocate_relay_until_stopped(
        &self,
        stop: &CancellationToken,
        node_stop: &CancellationToken,
    ) -> Result<(A::Id, Vec<u8>), AllocError> {
        let cancelled = async {
            tokio::select! {
                () = stop.cancelled() => {}
                () = node_stop.cancelled() => {}
            }
        };
        tokio::pin!(cancelled);
        let mut ready = self.ready.follow();
        let mut backoff = self.backoff_min;
        let mut failed_tests = 0;
        loop {
            if !self.accounts.can_spend_external() {
                return Err(budget_spent());
            }
            tokio::select! {
                biased;
                () = &mut cancelled => return Err(stopped()),
                result = ready.wait_for(|ready| *ready) => {
                    result.map_err(|_| stopped())?;
                }
            }
            if !self.accounts.can_spend_external() {
                return Err(budget_spent());
            }
            match self.alloc.allocate(RouteClass::General).await {
                Ok((id, blob)) => {
                    if stop.is_cancelled() || node_stop.is_cancelled() {
                        self.alloc.release(&id);
                        return Err(stopped());
                    }
                    if !self.spend_external() {
                        self.alloc.release(&id);
                        return Err(budget_spent());
                    }
                    return Ok((id, blob));
                }
                Err(AllocError::TryAgain(reason)) => {
                    failed_tests = failed_test_streak(failed_tests, &reason);
                    let wait = if failed_tests < SLOW_AFTER_FAILED_TESTS {
                        backoff
                    } else {
                        SLOW_BACKOFF
                    };
                    tracing::debug!(%reason, retry_ms = wait.as_millis(), "relay route allocation will retry");
                    tokio::select! {
                        biased;
                        () = &mut cancelled => return Err(stopped()),
                        () = tokio::time::sleep(wait) => {}
                    }
                    backoff = next_backoff(backoff);
                }
                Err(error) => return Err(error),
            }
        }
    }
}
