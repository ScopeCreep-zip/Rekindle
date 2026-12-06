//! One pool call: run it as a task on the pool's scope and wait for it,
//! until logout releases the wait (plan C7.6g).
//!
//! The handover is a oneshot. `send` fails exactly when the waiter is gone,
//! so a result is either claimed by its caller or given to the call's
//! [`Unclaimed`] handler; an open or create can never be lost between the
//! two (it would stay open in Veilid, writer key and watches, with no lease).

use std::future::Future;
use std::sync::Arc;

use futures::future::BoxFuture;
use rekindle_lifecycle::SessionScope;
use tokio_util::sync::CancellationToken;

/// What a call's task does with a result its caller no longer waits for.
pub(super) type Unclaimed<C, T> = fn(C, T) -> BoxFuture<'static, ()>;

pub(super) struct Wait<'a, E> {
    pub(super) stop: &'a CancellationToken,
    pub(super) released: E,
    pub(super) deadline: Option<(tokio::time::Instant, E)>,
}

/// Spawn `fut` on `scope` and wait for its result, cancellation or deadline. `released` is the error a released (or refused) wait gets.
/// `ctx` is handed to `unclaimed` with a result nobody claimed.
pub(super) async fn handover<C, T, E, Fut>(
    scope: &Arc<SessionScope>,
    name: &'static str,
    ctx: C,
    fut: Fut,
    unclaimed: Option<Unclaimed<C, T>>,
    wait: Wait<'_, E>,
) -> Result<T, E>
where
    C: Send + 'static,
    T: Send + 'static,
    E: Clone + Send + 'static,
    Fut: Future<Output = Result<T, E>> + Send + 'static,
{
    let (tx, mut rx) = tokio::sync::oneshot::channel();
    let deadline = wait.deadline.clone();
    let spawned = scope.spawn(name, async move {
        if let Some((at, error)) = &deadline {
            if tokio::time::Instant::now() >= *at {
                let _ = tx.send(Err(error.clone()));
                return;
            }
        }
        let result = fut.await;
        let unclaimed_value = match deadline {
            Some((at, error)) if tokio::time::Instant::now() >= at => {
                let _ = tx.send(Err(error));
                result.ok()
            }
            _ => tx.send(result).err().and_then(Result::ok),
        };
        if let (Some(value), Some(handle)) = (unclaimed_value, unclaimed) {
            handle(ctx, value).await;
        }
    });
    if spawned.is_err() {
        return Err(wait.released);
    }
    let expired = async {
        let Some((at, error)) = wait.deadline else {
            return std::future::pending().await;
        };
        tokio::time::sleep_until(at).await;
        error
    };
    let stop = tokio::select! {
        biased;
        result = &mut rx => return result.unwrap_or(Err(wait.released)),
        () = wait.stop.cancelled() => wait.released,
        error = expired => error,
    };
    // If a result was already handed over concurrently, retrieving it
    // here keeps a successful open from escaping its unclaimed handler.
    rx.close();
    rx.try_recv().unwrap_or(Err(stop))
}

#[cfg(test)]
#[path = "call_tests.rs"]
mod tests;
