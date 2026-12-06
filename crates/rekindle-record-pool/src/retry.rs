//! Bound the foreground wait for idempotent DHT operations.
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use rekindle_records::port::{DhtBackend, DhtCallError, DhtErrorKind};
use tokio::sync::OwnedMutexGuard;
use tokio::time::Instant;

use super::{call, transient, Admit, CallContext, RecordPool, Unclaimed, RETRY_BUDGET};

const RETRY_DELAY: Duration = Duration::from_secs(1);

pub(super) struct ReadBudget {
    pub(super) deadline: Instant,
    pub(super) serial: Option<Arc<OwnedMutexGuard<()>>>,
}

pub(super) fn retry_expired(name: &str, kind: DhtErrorKind) -> DhtCallError {
    DhtCallError {
        kind,
        message: format!("{name} exceeded its retry budget; outcome unconfirmed"),
    }
}

impl RecordPool {
    pub(super) async fn run_attempt<T, F, Fut>(
        &self,
        name: &'static str,
        call: F,
        unclaimed: Option<Unclaimed<T>>,
        budget: Option<&ReadBudget>,
    ) -> Result<T, DhtCallError>
    where
        T: Send + 'static,
        F: FnOnce(Arc<dyn DhtBackend>) -> Fut,
        Fut: Future<Output = Result<T, DhtCallError>> + Send + 'static,
    {
        if *self.admit.lock() == Admit::Draining {
            return Err(DhtCallError::shutdown());
        }
        let waits = self.waits.lock().clone();
        let deadline = budget.map(|b| (b.deadline, retry_expired(name, DhtErrorKind::Timeout)));
        if let Some((at, error)) = &deadline {
            if Instant::now() >= *at {
                return Err(error.clone());
            }
        }
        let backend = Arc::clone(&self.backend);
        let fut = call(Arc::clone(&backend));
        call::handover(
            &self.scope,
            name,
            CallContext {
                backend,
                _serial: budget.and_then(|b| b.serial.clone()),
            },
            fut,
            unclaimed,
            call::Wait {
                stop: &waits,
                released: DhtCallError::shutdown(),
                deadline,
            },
        )
        .await
    }

    pub(crate) async fn run_retrying<T, F, Fut>(
        &self,
        name: &'static str,
        call: F,
    ) -> Result<T, DhtCallError>
    where
        T: Send + 'static,
        F: Fn(Arc<dyn DhtBackend>) -> Fut,
        Fut: Future<Output = Result<T, DhtCallError>> + Send + 'static,
    {
        self.run_retrying_with(
            name,
            call,
            None,
            &ReadBudget {
                deadline: Instant::now() + RETRY_BUDGET,
                serial: None,
            },
        )
        .await
    }

    pub(super) async fn run_retrying_with<T, F, Fut>(
        &self,
        name: &'static str,
        call: F,
        unclaimed: Option<Unclaimed<T>>,
        budget: &ReadBudget,
    ) -> Result<T, DhtCallError>
    where
        T: Send + 'static,
        F: Fn(Arc<dyn DhtBackend>) -> Fut,
        Fut: Future<Output = Result<T, DhtCallError>> + Send + 'static,
    {
        let mut ready = self.ready.clone();
        loop {
            let error = match self.run_attempt(name, &call, unclaimed, Some(budget)).await {
                Err(error) if transient(&error) => error,
                result => return result,
            };
            if Instant::now() >= budget.deadline {
                return Err(retry_expired(name, error.kind));
            }
            tracing::debug!(name, %error, "transient DHT failure; retrying");
            let wait = async {
                if *ready.borrow() {
                    tokio::time::sleep(RETRY_DELAY).await;
                    Ok(())
                } else {
                    ready.wait_for(|r| *r).await.map(drop)
                }
            };
            let waits = self.waits.lock().clone();
            tokio::select! {
                biased;
                () = waits.cancelled() => return Err(DhtCallError::shutdown()),
                () = tokio::time::sleep_until(budget.deadline) => {
                    return Err(retry_expired(name, error.kind));
                }
                result = wait => {
                    result.map_err(|_| DhtCallError::shutdown())?;
                }
            }
        }
    }
}
