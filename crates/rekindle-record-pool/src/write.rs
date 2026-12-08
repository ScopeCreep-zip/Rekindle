//! Serialize writes to a record subkey and collapse queued updates to the same subkey.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use rekindle_records::lease::LeaseId;
use rekindle_records::port::{DhtCallError, PortError, RecordValue, SetOutcome, WriterKey};
use rekindle_utils::random::RandomSource;
use tokio::sync::{oneshot, Mutex as AsyncMutex};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::{
    durable::{ScopedWrite, WriteBudget},
    Admit, RecordPool,
};

const WRITE_FAILURE_THRESHOLD: u32 = 2;
const BACKOFF_BASE_MS: u64 = 250;
const BACKOFF_MAX_MS: u64 = 8_000;

#[derive(Default)]
pub(super) struct RecordWrites {
    queue: Mutex<Queue>,
    pub(super) history: AsyncMutex<WriteHistory>,
}

#[derive(Default)]
struct Queue {
    running: bool,
    pending: Option<Request>,
}

pub(super) enum WriteMode {
    Plain,
    Republished,
    Durable,
    Scoped(Arc<ScopedWrite>),
    Initial(Arc<WriteBudget>),
    Repush(Arc<WriteBudget>),
}

pub(super) struct Request {
    id: LeaseId,
    pub(super) subkey: u32,
    pub(super) data: Vec<u8>,
    pub(super) writer: Option<WriterKey>,
    mode: WriteMode,
    pub(super) stop: CancellationToken,
    done: oneshot::Sender<Result<SetOutcome, PortError>>,
}

#[derive(Default)]
pub(super) struct WriteHistory {
    failures: u32,
    next_attempt: Option<Instant>,
    uncertain: HashMap<u32, RecordValue>,
}

impl WriteHistory {
    pub(super) async fn wait(&self, stop: &CancellationToken) -> Result<(), DhtCallError> {
        if stop.is_cancelled() {
            return Err(DhtCallError::shutdown());
        }
        let Some(deadline) = self
            .next_attempt
            .filter(|deadline| *deadline > Instant::now())
        else {
            return Ok(());
        };
        tokio::select! {
            biased;
            () = stop.cancelled() => Err(DhtCallError::shutdown()),
            () = tokio::time::sleep_until(deadline) => Ok(()),
        }
    }

    pub(super) fn record_result(&mut self, failed: bool, random: &dyn RandomSource) {
        if !failed {
            self.failures = 0;
            self.next_attempt = None;
            return;
        }
        self.failures = self.failures.saturating_add(1);
        if self.failures >= WRITE_FAILURE_THRESHOLD {
            let steps = (self.failures - WRITE_FAILURE_THRESHOLD).min(5);
            let cap = (BACKOFF_BASE_MS << steps).min(BACKOFF_MAX_MS);
            let delay = Duration::from_millis(random.below(cap + 1));
            self.next_attempt = Some(Instant::now() + delay);
        }
    }

    /// Check a previous timeout for the same write before sending it again.
    /// The caller holds the subkey's write lock across the check and send.
    pub(super) async fn confirm_timeout(
        &mut self,
        pool: &RecordPool,
        key: &str,
        subkey: u32,
        data: &[u8],
        signer: Option<&str>,
    ) -> Result<Option<SetOutcome>, DhtCallError> {
        let Some(expected) = self.uncertain.get(&subkey) else {
            return Ok(None);
        };
        if expected.data != data || Some(expected.writer.as_str()) != signer {
            return Ok(None);
        }
        let observed = pool.backend.get(key, subkey, true).await?;
        if let Some(value) = &observed {
            pool.hand_read(key, subkey, value, true);
        }
        let outcome = match observed {
            Some(value) if value == *expected => Some(SetOutcome::Landed),
            Some(value)
                if value.seq >= expected.seq
                    && (value.writer != expected.writer || value.data != expected.data) =>
            {
                Some(SetOutcome::Superseded(value))
            }
            _ => None,
        };
        self.uncertain.remove(&subkey);
        Ok(outcome)
    }

    pub(super) fn forget_timeout(&mut self, subkey: u32) {
        self.uncertain.remove(&subkey);
    }

    pub(super) fn note_timeout(
        &mut self,
        subkey: u32,
        data: &[u8],
        signer: Option<&str>,
        seq: u32,
    ) {
        if let Some(writer) = signer {
            self.uncertain.insert(
                subkey,
                RecordValue {
                    seq,
                    data: data.to_vec(),
                    writer: writer.to_owned(),
                },
            );
        }
    }
}

impl RecordPool {
    pub(super) fn record_writes(&self, key: &str, subkey: u32) -> Arc<RecordWrites> {
        self.writes
            .lock()
            .entry((key.to_owned(), subkey))
            .or_default()
            .clone()
    }

    pub(super) fn write_stop(&self) -> Result<CancellationToken, PortError> {
        let admit = self.admit.lock();
        if *admit == Admit::Draining {
            return Err(PortError::Closed);
        }
        Ok(self.waits.lock().clone())
    }

    pub(super) async fn queue_write(
        &self,
        key: String,
        id: LeaseId,
        subkey: u32,
        data: Vec<u8>,
        writer: Option<WriterKey>,
        mode: WriteMode,
    ) -> Result<SetOutcome, PortError> {
        let state = self.record_writes(&key, subkey);
        let (done, result) = oneshot::channel();
        let (stop, durable) = {
            let mut queue = state.queue.lock();
            // Drain cannot export held writes until this admission is recorded.
            let admit = self.admit.lock();
            if *admit == Admit::Draining {
                return Err(PortError::Closed);
            }
            let scoped = match &mode {
                WriteMode::Scoped(scoped) => Some(Arc::clone(scoped)),
                WriteMode::Repush(budget) => budget.scoped.clone(),
                _ => None,
            };
            let stop = scoped
                .as_ref()
                .map_or_else(|| self.waits.lock().clone(), |scoped| scoped.stop.clone());
            let (mode, durable, enqueue) = match mode {
                WriteMode::Durable | WriteMode::Scoped(_) => {
                    let (budget, result, enqueue) = self.begin_durable(
                        (key.clone(), subkey),
                        data.clone(),
                        writer.clone(),
                        scoped,
                    );
                    (
                        WriteMode::Initial(Arc::clone(&budget)),
                        Some((budget, result)),
                        enqueue,
                    )
                }
                mode => (mode, None, true),
            };
            let slot = (key.clone(), subkey);
            let queued = if enqueue {
                self.enqueue_write(
                    key,
                    &state,
                    &mut queue,
                    Request {
                        id,
                        subkey,
                        data,
                        writer,
                        mode,
                        stop: stop.clone(),
                        done,
                    },
                )
            } else {
                Ok(())
            };
            if let Err(error) = queued {
                if let Some((budget, _)) = &durable {
                    self.finish_durable(&slot, budget, Err(error.clone()));
                }
                return Err(error);
            }
            (stop, durable)
        };
        if let Some((budget, result)) = durable {
            return Self::wait_durable(budget, result, stop).await;
        }
        tokio::select! {
            biased;
            result = result => result.unwrap_or(Err(PortError::Closed)),
            () = stop.cancelled() => Err(PortError::Closed),
        }
    }

    async fn wait_durable(
        budget: Arc<WriteBudget>,
        mut result: super::durable::DurableWait,
        stop: CancellationToken,
    ) -> Result<SetOutcome, PortError> {
        tokio::select! {
            biased;
            result = result.wait_for(|outcome| {
                outcome.as_ref().is_some_and(|outcome| {
                    budget.scoped.is_none()
                        || !matches!(outcome, Ok(SetOutcome::Offline | SetOutcome::Unconfirmed))
                })
            }) => {
                result.ok().and_then(|outcome| outcome.clone()).unwrap_or(Err(PortError::Closed))
            }
            () = stop.cancelled() => Err(PortError::Closed),
            () = tokio::time::sleep_until(budget.deadline), if budget.scoped.is_none() => {
                Ok(SetOutcome::Unconfirmed)
            },
        }
    }

    fn enqueue_write(
        &self,
        key: String,
        state: &Arc<RecordWrites>,
        queue: &mut Queue,
        request: Request,
    ) -> Result<(), PortError> {
        if queue.pending.is_some() && matches!(request.mode, WriteMode::Repush(_)) {
            let _ = request.done.send(Ok(SetOutcome::Offline));
            return Ok(());
        }
        if let Some(dropped) = queue.pending.replace(request) {
            let outcome = if matches!(dropped.mode, WriteMode::Repush(_)) {
                Ok(SetOutcome::Offline)
            } else {
                Err(PortError::NotStored {
                    subkey: dropped.subkey,
                    outcome: "replaced by a newer queued write".into(),
                })
            };
            self.complete_write(&key, dropped, outcome);
        }
        if !queue.running {
            let pool = self.this.upgrade().ok_or(PortError::Closed)?;
            let state = Arc::clone(state);
            if self
                .scope
                .spawn("dht subkey writes", async move {
                    pool.write_queue(&key, &state).await;
                })
                .is_err()
            {
                queue.pending = None;
                return Err(PortError::Closed);
            }
            queue.running = true;
        }
        Ok(())
    }

    async fn write_queue(&self, key: &str, state: &RecordWrites) {
        loop {
            let mut history = state.history.lock().await;
            let stop = {
                let mut queue = state.queue.lock();
                let Some(next) = queue.pending.as_ref() else {
                    queue.running = false;
                    return;
                };
                next.stop.clone()
            };
            // A durable write is never sent before the node is ready: it
            // would only miss. It settles `Offline` at once, unattempted,
            // which hands it to the background re-push (`durable.rs`), and
            // the re-push sends it at the ready edge.
            if !*self.ready.borrow() {
                // Checked and taken under one lock, so a plain write queued
                // in between is never the one settled unattempted.
                let held = Self::take_pending_durable(state);
                if let Some(request) = held {
                    tracing::debug!("durable write held: network not ready");
                    self.complete_write(key, request, Ok(SetOutcome::Offline));
                    continue;
                }
            }
            // Keep pending writes replaceable throughout the cooldown.
            let waited = history.wait(&stop).await;
            let request = {
                let mut queue = state.queue.lock();
                if waited.is_err()
                    && queue
                        .pending
                        .as_ref()
                        .is_some_and(|next| !next.stop.is_cancelled())
                {
                    continue;
                }
                queue.pending.take()
            };
            let Some(request) = request else { continue };
            let budget = match &request.mode {
                WriteMode::Initial(budget) | WriteMode::Repush(budget) => Some(budget),
                _ => None,
            };
            let result = if request.stop.is_cancelled() {
                Err(PortError::Closed)
            } else if budget.is_some_and(|budget| {
                !self.durable_is_current(key, request.subkey, budget) || budget.expired()
            }) {
                Ok(SetOutcome::Unconfirmed)
            } else if let Err(error) = self.lookup(request.id) {
                Err(error)
            } else {
                let result = self
                    .write_value(key, &request, &mut history, budget.map(Arc::as_ref))
                    .await;
                history.record_result(
                    matches!(
                        result,
                        Ok(SetOutcome::Offline | SetOutcome::Unconfirmed) | Err(_)
                    ),
                    self.write_random.as_ref(),
                );
                result
            };
            self.complete_write(key, request, result);
        }
    }

    /// The subkey's pending write, taken if it is a durable one.
    fn take_pending_durable(state: &RecordWrites) -> Option<Request> {
        let mut queue = state.queue.lock();
        queue
            .pending
            .take_if(|next| matches!(next.mode, WriteMode::Initial(_) | WriteMode::Repush(_)))
    }

    fn complete_write(&self, key: &str, request: Request, result: Result<SetOutcome, PortError>) {
        if let WriteMode::Initial(budget) = request.mode {
            self.finish_durable(&(key.to_owned(), request.subkey), &budget, result);
        } else {
            if matches!(request.mode, WriteMode::Republished)
                && matches!(result, Ok(SetOutcome::Landed | SetOutcome::Unchanged))
            {
                self.republish_after(key, request.subkey, request.data, request.writer);
            }
            let _ = request.done.send(result);
        }
    }
}

#[cfg(test)]
#[path = "write_tests.rs"]
mod tests;
