//! Serialize writes to a record and collapse queued updates to the same subkey.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use rekindle_records::lease::LeaseId;
use rekindle_records::port::{DhtCallError, PortError, RecordValue, SetOutcome, WriterKey};
use rekindle_utils::random::RandomSource;
use tokio::sync::{oneshot, Mutex as AsyncMutex};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::{Admit, RecordPool};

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
    pending: VecDeque<Request>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum WriteMode {
    Plain,
    Durable,
    Repush,
}

struct Request {
    id: LeaseId,
    subkey: u32,
    data: Vec<u8>,
    writer: Option<WriterKey>,
    repush: bool,
    stop: CancellationToken,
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
    /// The caller holds the record's write lock across the check and send.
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
        if outcome.is_some() {
            self.uncertain.remove(&subkey);
        }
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
    pub(super) fn record_writes(&self, key: &str) -> Arc<RecordWrites> {
        self.writes
            .lock()
            .entry(key.to_owned())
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
        let state = self.record_writes(&key);
        let durable = (mode == WriteMode::Durable).then(|| {
            (
                (key.clone(), subkey),
                Arc::new(()),
                data.clone(),
                writer.clone(),
            )
        });
        let (done, result) = oneshot::channel();
        let admitted = {
            let mut queue = state.queue.lock();
            if let Some((slot, request, ..)) = &durable {
                self.durable_pending
                    .lock()
                    .insert(slot.clone(), Arc::downgrade(request));
            }
            self.write_stop().and_then(|stop| {
                self.enqueue_write(
                    key,
                    &state,
                    &mut queue,
                    Request {
                        id,
                        subkey,
                        data,
                        writer,
                        repush: mode == WriteMode::Repush,
                        stop: stop.clone(),
                        done,
                    },
                )?;
                Ok(stop)
            })
        };
        let result = match admitted {
            Ok(stop) => tokio::select! {
                biased;
                result = result => result.unwrap_or(Err(PortError::Closed)),
                () = stop.cancelled() => Err(PortError::Closed),
            },
            Err(error) => Err(error),
        };
        if let Some((slot, request, data, writer)) = durable {
            self.finish_durable(slot, &request, data, writer, result)
        } else {
            result
        }
    }

    fn enqueue_write(
        &self,
        key: String,
        state: &Arc<RecordWrites>,
        queue: &mut Queue,
        request: Request,
    ) -> Result<(), PortError> {
        if let Some(index) = queue
            .pending
            .iter()
            .position(|pending| pending.subkey == request.subkey)
        {
            if request.repush {
                let _ = request.done.send(Ok(SetOutcome::Offline));
                return Ok(());
            }
            let dropped = queue.pending.remove(index).expect("pending write exists");
            let outcome = if dropped.repush {
                Ok(SetOutcome::Offline)
            } else {
                Err(PortError::NotStored {
                    subkey: request.subkey,
                    outcome: "replaced by a newer queued write".into(),
                })
            };
            let _ = dropped.done.send(outcome);
        }
        queue.pending.push_back(request);
        if !queue.running {
            let pool = self.this.upgrade().ok_or(PortError::Closed)?;
            let state = Arc::clone(state);
            if self
                .scope
                .spawn("dht record writes", async move {
                    pool.write_queue(&key, &state).await;
                })
                .is_err()
            {
                queue.pending.clear();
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
                let Some(next) = queue.pending.front() else {
                    queue.running = false;
                    return;
                };
                next.stop.clone()
            };
            // Keep pending writes replaceable throughout the cooldown.
            let waited = history.wait(&stop).await;
            let request = {
                let mut queue = state.queue.lock();
                if waited.is_err()
                    && queue
                        .pending
                        .front()
                        .is_some_and(|next| !next.stop.is_cancelled())
                {
                    continue;
                }
                queue.pending.pop_front()
            };
            let Some(request) = request else { continue };
            let result = if request.stop.is_cancelled() {
                Err(PortError::Closed)
            } else if request.repush && !self.repush_is_current(key, request.subkey, &request.data)
            {
                Ok(SetOutcome::Offline)
            } else if let Err(error) = self.lookup(request.id) {
                Err(error)
            } else {
                let result = self
                    .write_value(
                        key,
                        request.subkey,
                        request.data,
                        request.writer,
                        &mut history,
                        &request.stop,
                    )
                    .await;
                history.record_result(
                    matches!(result, Ok(SetOutcome::Offline) | Err(_)),
                    self.write_random.as_ref(),
                );
                result
            };
            let _ = request.done.send(result);
        }
    }
}

#[cfg(test)]
#[path = "write_tests.rs"]
mod tests;
