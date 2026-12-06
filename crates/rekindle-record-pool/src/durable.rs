//! The one owner of missed own-record writes (plan C7, the C7.4-run item).
//!
//! With `allow_offline: false` Veilid stores and queues nothing for a write
//! that misses consensus (V20), so before this a missed profile field or
//! route blob stayed missing until the next login. A **durable** write
//! ([`RecordPool::set_durable`]) that misses is held here as the latest
//! wanted value for its (record, subkey) and re-pushed with backoff, and at
//! once when the network turns ready, until it lands, is `Unchanged`, or a
//! newer value is found on the network (`Superseded`, which the next
//! durable write settles). A newer durable write replaces a held one. This
//! is Signal's job queue and Matrix's unsent-event queue: retry until
//! acknowledged. It is not a second call-retry layer: `run_retrying` covers
//! transient errors within one call, this carries a write across calls.
//!
//! Present-tense writes (presence heartbeats, slot claims) use plain
//! [`RecordPool::set`] during ordinary updates: a heartbeat landing late
//! would tell readers we were reachable when we were not. Initial
//! publication may hold one while its command waits, then drops it if the
//! command times out.
//!
//! Held writes outlive the session (plan C7.6h): logout exports them
//! ([`RecordPool::take_held`]) for the host to persist, and the next login
//! of the same identity restores them ([`RecordPool::restore_held`]). The
//! writer is always the record's own lease (every durable write targets a
//! record the session holds writable), so no key is held or persisted.
//!
//! A held write is re-pushed only while it can be written: it carries its own
//! writer ([`RecordPool::set_durable_as`]: a member slot of a record whose
//! sticky writer is another key), or the session holds its record writable.
//! Opened without its writer the record cannot take the write (Veilid:
//! "value is not writable"). A held write's writer is kept in memory only,
//! beside the lease table's, and never persisted: a restored write has none
//! and waits until the session's own open of its record (`acquire` with the
//! writer), which makes it due at once ([`RecordPool::wake_held`]).
//!
//! Every settle is published ([`RecordPool::settled`]): a write that landed,
//! or one the network superseded with a newer value. A writer whose page
//! merges (a channel slot) learns there that its held value was replaced
//! and its entries did not land (plan C7.13).

use rekindle_records::port::OpenIntent;
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use rekindle_records::lease::LeaseId;
use rekindle_records::port::WriterKey;
use tokio::sync::oneshot;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::RecordPool;
use rekindle_records::port::PortError;
use rekindle_records::port::SetOutcome;

/// First and longest wait before re-pushing a held write.
const REPUSH_MIN: Duration = Duration::from_secs(2);
const REPUSH_MAX: Duration = Duration::from_secs(60);

/// A durable write that has not landed yet.
pub(super) struct HeldWrite {
    data: Vec<u8>,
    /// The write's own writer, when not the record's sticky one. In memory
    /// only.
    writer: Option<WriterKey>,
    waiting: Option<WaitingWrite>,
    attempts: u32,
    due: Instant,
}

impl std::fmt::Debug for HeldWrite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("HeldWrite(<redacted>)")
    }
}

/// One due re-push, copied out of the held map.
struct DuePush {
    slot: (String, u32),
    data: Vec<u8>,
    writer: Option<WriterKey>,
    scoped: Option<(LeaseId, CancellationToken)>,
}

type WriteResult = Result<SetOutcome, PortError>;

struct WaitingWrite {
    lease: LeaseId,
    republish: bool,
    stop: CancellationToken,
    result: oneshot::Sender<WriteResult>,
}

struct HeldWait<'a> {
    pool: &'a RecordPool,
    slot: (String, u32),
    result: oneshot::Receiver<WriteResult>,
}

impl Drop for HeldWait<'_> {
    fn drop(&mut self) {
        self.result.close();
        let mut held = self.pool.held.lock();
        if held
            .get(&self.slot)
            .and_then(|write| write.waiting.as_ref())
            .is_some_and(|waiting| waiting.result.is_closed())
        {
            held.remove(&self.slot);
        }
        self.pool.held_changed.notify_one();
    }
}

use rekindle_records::port::{Settled, UnsentWrite};

/// Held writes by (record key, subkey), in key order: re-pushes and the
/// logout export run in one order on every run (the netsim's seed fixes its
/// trace, plan C9.3).
pub(super) type HeldWrites = BTreeMap<(String, u32), HeldWrite>;

fn backoff(attempts: u32) -> Duration {
    REPUSH_MIN
        .saturating_mul(1 << attempts.min(5))
        .min(REPUSH_MAX)
}

impl RecordPool {
    /// [`set`](Self::set) for state that must reach the network eventually
    /// (profile fields, route blobs, the friend list, the account header).
    /// A miss is held and re-pushed until it lands; a newer durable write
    /// to the same subkey replaces it. The outcome returned is this
    /// attempt's.
    ///
    /// # Errors
    /// As [`set`](Self::set).
    pub async fn set_durable(
        &self,
        id: LeaseId,
        subkey: u32,
        data: Vec<u8>,
    ) -> Result<SetOutcome, PortError> {
        self.set_durable_as(id, subkey, data, None).await
    }

    /// [`set_durable`](Self::set_durable) as `writer` when it differs from
    /// the lease's sticky writer (a member slot of a record we created under
    /// its owner key). A held write keeps the writer in memory for its
    /// re-pushes.
    ///
    /// # Errors
    /// As [`set`](Self::set).
    pub async fn set_durable_as(
        &self,
        id: LeaseId,
        subkey: u32,
        data: Vec<u8>,
        writer: Option<WriterKey>,
    ) -> Result<SetOutcome, PortError> {
        let (key, _) = self.lookup(id)?;
        let slot = (key, subkey);
        let outcome = match self.set(id, subkey, data.clone(), writer.clone()).await {
            Ok(outcome) => outcome,
            // Logout released the wait: the write may or may not land, so
            // it is held like a miss (and persisted at logout, C7.6h).
            Err(PortError::Closed) => {
                self.hold(slot, data, writer);
                return Err(PortError::Closed);
            }
            Err(e) => return Err(e),
        };
        match outcome {
            SetOutcome::Offline => {
                self.hold(slot, data, writer);
            }
            // Returned to the caller, whose next write settles the slot
            // (a merging writer's compare-and-swap); published only from a
            // re-push, which has no caller.
            SetOutcome::Superseded(_) => {
                self.held.lock().remove(&slot);
            }
            SetOutcome::Landed | SetOutcome::Unchanged => {
                self.held.lock().remove(&slot);
                self.publish_settled(&slot, &outcome);
                // Stored may be one side of a split: re-sent (OW1).
                self.republish_after(&slot.0, slot.1, data, writer);
            }
        }
        Ok(outcome)
    }

    /// Durable write whose held payload is owned by the caller's wait.
    /// The regular re-push loop settles the wait with the actual result.
    pub(super) async fn set_and_wait(
        &self,
        lease: LeaseId,
        subkey: u32,
        data: Vec<u8>,
        writer: Option<WriterKey>,
        republish: bool,
    ) -> WriteResult {
        let (key, _) = self.lookup(lease)?;
        let slot = (key, subkey);
        let stop = CancellationToken::new();
        let _cancel = stop.clone().drop_guard();
        let written = self
            .set_cancellable(lease, subkey, data.clone(), writer.clone(), Some(&stop))
            .await;
        if !matches!(
            &written,
            Ok(SetOutcome::Offline)
                | Err(PortError::Unreachable(_)
                    | PortError::Timeout(_)
                    | PortError::LocalRouteLost(_))
        ) {
            if let Ok(outcome @ (SetOutcome::Landed | SetOutcome::Unchanged)) = &written {
                self.publish_settled(&slot, outcome);
                if republish {
                    self.republish_after(&slot.0, subkey, data, writer);
                }
            }
            return written;
        }

        tracing::warn!(record = %slot.0, subkey, "initial record write held");
        let (result, receiver) = oneshot::channel();
        let mut wait = HeldWait {
            pool: self,
            slot: slot.clone(),
            result: receiver,
        };
        self.hold_write(
            slot,
            data,
            writer,
            Some(WaitingWrite {
                lease,
                republish,
                stop,
                result,
            }),
        );
        tokio::select! {
            result = &mut wait.result => result.unwrap_or(Err(PortError::Closed)),
            () = self.repush_stop.cancelled() => Err(PortError::Closed),
        }
    }

    /// Writes that settled from now on (plan C7.13). A receiver that lags
    /// past the buffer misses the oldest; its pending entries stay pending
    /// until the slot's next settle.
    #[must_use]
    pub fn settled(&self) -> tokio::sync::broadcast::Receiver<Settled> {
        self.settled.subscribe()
    }

    fn publish_settled(&self, slot: &(String, u32), outcome: &SetOutcome) {
        let _ = self.settled.send(Settled {
            record_key: slot.0.clone(),
            subkey: slot.1,
            landed: !matches!(outcome, SetOutcome::Superseded(_)),
        });
    }

    /// Hold a write as the latest wanted value for its slot, and wake the
    /// re-push task (started on first use; never after drain).
    fn hold(&self, slot: (String, u32), data: Vec<u8>, writer: Option<WriterKey>) {
        self.hold_write(slot, data, writer, None);
    }

    fn hold_write(
        &self,
        slot: (String, u32),
        data: Vec<u8>,
        writer: Option<WriterKey>,
        waiting: Option<WaitingWrite>,
    ) {
        self.held.lock().insert(
            slot,
            HeldWrite {
                data,
                writer,
                waiting,
                attempts: 0,
                due: Instant::now() + REPUSH_MIN,
            },
        );
        self.start_repush();
        self.held_changed.notify_one();
    }

    /// Writes held for re-push, by (record key, subkey).
    #[must_use]
    pub fn held_writes(&self) -> Vec<(String, u32)> {
        self.held.lock().keys().cloned().collect()
    }

    /// Hand every held write to the host and forget it (logout, after
    /// [`drain`](Self::drain) stopped the re-push).
    #[must_use]
    pub fn take_held(&self) -> Vec<UnsentWrite> {
        std::mem::take(&mut *self.held.lock())
            .into_iter()
            .filter(|(_, write)| write.waiting.is_none())
            .map(|((record_key, subkey), write)| UnsentWrite {
                record_key,
                subkey,
                data: write.data,
            })
            .collect()
    }

    /// Hold the writes a previous logout of this identity left unsent, due
    /// after the first backoff step (at once when the network turns ready).
    /// Called before the session writes anything, so its
    /// own newer durable writes replace them slot by slot. A key that does
    /// not parse is logged and dropped.
    pub fn restore_held(&self, writes: Vec<UnsentWrite>) {
        for write in writes {
            if self.backend.check_key(&write.record_key).is_err() {
                tracing::warn!(record = %write.record_key, "dropping an unsent write with a bad key");
                continue;
            }
            self.hold((write.record_key, write.subkey), write.data, None);
        }
    }

    /// Whether the session holds `record` writable (its lease has a writer).
    fn writable(&self, record: &str) -> bool {
        self.table.lock().writer(record).is_some()
    }

    /// The session just opened `record` with its writer: its held writes are
    /// due now.
    pub(super) fn wake_held(&self, record: &str) {
        let now = Instant::now();
        let mut woke = false;
        for ((key, _), write) in self.held.lock().iter_mut() {
            if key == record {
                write.due = now;
                woke = true;
            }
        }
        if woke {
            self.held_changed.notify_one();
        }
    }

    /// Start the re-push task on the pool's scope, once.
    fn start_repush(&self) {
        let Some(pool) = self.this.upgrade() else {
            return;
        };
        if self.repush_stop.is_cancelled() || self.repush_started.swap(true, Ordering::AcqRel) {
            return;
        }
        self.scope
            .spawn_with_token_or_drop("dht write re-push", move |stop| async move {
                pool.repush_loop(stop).await;
            });
    }

    async fn repush_loop(self: Arc<Self>, stop: tokio_util::sync::CancellationToken) {
        let mut ready = self.ready.clone();
        loop {
            // Only writable records' writes can be due; the others wait for
            // `wake_held`.
            let held: Vec<(String, bool, Instant)> = self
                .held
                .lock()
                .iter()
                .map(|((key, _), write)| {
                    (
                        key.clone(),
                        write.writer.is_some() || write.waiting.is_some(),
                        write.due,
                    )
                })
                .collect();
            let next_due = held
                .into_iter()
                .filter(|(key, own_writer, _)| *own_writer || self.writable(key))
                .map(|(_, _, due)| due)
                .min();
            // Biased: the stops first, then readiness, then the due time,
            // and the held set's change last. Every new write notifies
            // `held_changed`, so ahead of the due time a stream of writes
            // would hold re-pushes off; last, it only recomputes `next_due`,
            // which every pass does anyway.
            tokio::select! {
                biased;
                () = stop.cancelled() => return,
                () = self.repush_stop.cancelled() => return,
                changed = ready.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    if *ready.borrow() {
                        // Back online: everything held is due now.
                        let now = Instant::now();
                        for write in self.held.lock().values_mut() {
                            write.due = now;
                        }
                    }
                    continue;
                }
                () = async {
                    match next_due {
                        Some(due) => tokio::time::sleep_until(due).await,
                        None => std::future::pending().await,
                    }
                } => {}
                () = self.held_changed.notified() => continue,
            }
            if self.repush_stop.is_cancelled() {
                return;
            }
            self.repush_due().await;
        }
    }

    /// Re-push every held write that is due, one at a time.
    async fn repush_due(&self) {
        let now = Instant::now();
        let due: Vec<DuePush> = self
            .held
            .lock()
            .iter()
            .filter(|(_, w)| w.due <= now)
            .map(|(slot, w)| DuePush {
                slot: slot.clone(),
                data: w.data.clone(),
                writer: w.writer.clone(),
                scoped: w
                    .waiting
                    .as_ref()
                    .map(|waiting| (waiting.lease, waiting.stop.clone())),
            })
            .collect();
        for DuePush {
            slot,
            data,
            writer,
            scoped,
        } in due
        {
            // Drain stops the re-push before its next write; what is left
            // stays held.
            if self.repush_stop.is_cancelled() {
                return;
            }
            // No writer of its own and not held writable (yet):
            // `wake_held` re-schedules it.
            let lease = scoped.as_ref().map(|(lease, _)| *lease);
            if lease.is_none() && writer.is_none() && !self.writable(&slot.0) {
                continue;
            }
            let current = self.held.lock().get(&slot).is_some_and(|write| {
                write.data == data && write.waiting.as_ref().map(|waiting| waiting.lease) == lease
            });
            if !current {
                continue;
            }
            let pushed = if let Some((lease, stop)) = &scoped {
                tokio::select! {
                    biased;
                    () = stop.cancelled() => continue,
                    pushed = self.set_cancellable(*lease, slot.1, data.clone(), writer.clone(), Some(stop)) => pushed,
                }
            } else {
                self.push_held(&slot, data.clone(), writer.clone()).await
            };
            self.settle_push(&slot, data, writer, lease, pushed);
        }
    }

    async fn push_held(
        &self,
        slot: &(String, u32),
        data: Vec<u8>,
        writer: Option<WriterKey>,
    ) -> WriteResult {
        match self.acquire(&slot.0, None, OpenIntent::Hold).await {
            Ok(lease) => {
                let outcome = self.set(lease, slot.1, data, writer).await;
                self.release(lease).await;
                outcome
            }
            Err(e) => Err(e),
        }
    }

    fn settle_push(
        &self,
        slot: &(String, u32),
        data: Vec<u8>,
        writer: Option<WriterKey>,
        lease: Option<LeaseId>,
        pushed: WriteResult,
    ) {
        let mut held = self.held.lock();
        let Some(entry) = held.get_mut(slot) else {
            return;
        };
        if entry.data != data || entry.waiting.as_ref().map(|waiting| waiting.lease) != lease {
            return;
        }
        let retry = matches!(
            &pushed,
            Ok(SetOutcome::Offline) | Err(PortError::Unreachable(_))
        ) || if lease.is_some() {
            matches!(
                &pushed,
                Err(PortError::Timeout(_) | PortError::LocalRouteLost(_))
            )
        } else {
            matches!(&pushed, Err(PortError::Closed))
        };
        if retry {
            entry.attempts = entry.attempts.saturating_add(1);
            entry.due = Instant::now() + backoff(entry.attempts);
            return;
        }
        let waiting = entry.waiting.take();
        held.remove(slot);
        drop(held);
        match &pushed {
            Err(error) => {
                tracing::warn!(record = %slot.0, subkey = slot.1, %error, "held write refused; dropping it");
                let _ = self.settled.send(Settled {
                    record_key: slot.0.clone(),
                    subkey: slot.1,
                    landed: false,
                });
            }
            Ok(outcome) => {
                tracing::debug!(record = %slot.0, subkey = slot.1, ?outcome, "held write settled");
                self.publish_settled(slot, outcome);
                if matches!(outcome, SetOutcome::Landed | SetOutcome::Unchanged)
                    && waiting
                        .as_ref()
                        .is_none_or(|waiting| waiting.republish && !waiting.result.is_closed())
                {
                    self.republish_after(&slot.0, slot.1, data, writer);
                }
            }
        }
        if let Some(waiting) = waiting {
            let _ = waiting.result.send(pushed);
        }
    }
}

#[cfg(test)]
#[path = "durable_tests.rs"]
mod tests;
