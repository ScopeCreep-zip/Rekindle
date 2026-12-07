//! Durable own-record retries with bounded foreground confirmation.
//!
//! The pool owns each payload from admission through settlement. Callers
//! can stop waiting without dropping a backend operation or its retries.
//! Drain preserves unfinished payloads for the next login.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use rekindle_records::lease::LeaseId;
use rekindle_records::port::{OpenIntent, PortError, SetOutcome, Settled, UnsentWrite, WriterKey};
use tokio::sync::watch;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::{write::WriteMode, RecordPool};

/// First and longest wait before re-pushing a held write.
const REPUSH_MIN: Duration = Duration::from_secs(2);
const REPUSH_MAX: Duration = Duration::from_secs(60);

const DURABLE_ATTEMPTS: u32 = 4;
const DURABLE_ELAPSED: Duration = Duration::from_secs(60);

pub(super) struct WriteBudget {
    pub(super) deadline: Instant,
    remaining: AtomicU32,
    background: AtomicBool,
    pub(super) scoped: Option<Arc<ScopedWrite>>,
}

impl WriteBudget {
    fn new(scoped: Option<Arc<ScopedWrite>>) -> Arc<Self> {
        Arc::new(Self {
            deadline: Instant::now() + DURABLE_ELAPSED,
            remaining: AtomicU32::new(DURABLE_ATTEMPTS),
            background: AtomicBool::new(false),
            scoped,
        })
    }

    pub(super) fn background(&self) -> bool {
        self.background.load(Ordering::Relaxed)
    }

    pub(super) fn expired(&self) -> bool {
        !self.background() && Instant::now() >= self.deadline
    }

    fn exhausted(&self) -> bool {
        !self.background() && (self.expired() || self.remaining.load(Ordering::Relaxed) == 0)
    }

    fn start_attempt(&self) -> bool {
        self.background()
            || !self.expired()
                && self
                    .remaining
                    .try_update(Ordering::Relaxed, Ordering::Relaxed, |left| {
                        left.checked_sub(1)
                    })
                    .is_ok()
    }
}

type Outcome = Result<SetOutcome, PortError>;
type Completion = watch::Sender<Option<Outcome>>;
pub(super) type DurableWait = watch::Receiver<Option<Outcome>>;

pub(super) struct ScopedWrite {
    lease: LeaseId,
    pub(super) stop: CancellationToken,
    republish: bool,
}

struct HeldWait<'a> {
    pool: &'a RecordPool,
    slot: (String, u32),
    scoped: Arc<ScopedWrite>,
}

impl Drop for HeldWait<'_> {
    fn drop(&mut self) {
        self.scoped.stop.cancel();
        let mut held = self.pool.held.lock();
        if held
            .get(&self.slot)
            .and_then(|entry| entry.budget.scoped.as_ref())
            .is_some_and(|scoped| Arc::ptr_eq(scoped, &self.scoped))
        {
            held.remove(&self.slot);
            // A waiter on the held writes wakes on `settled` alone
            // (`settled`'s doc): a write that leaves unlanded is settled
            // too, under the lock, as `finish_durable` does.
            self.pool.publish_settled(&self.slot, false);
        }
        self.pool.held_changed.notify_one();
    }
}

/// A durable write that has not landed yet.
pub(super) struct HeldWrite {
    data: Vec<u8>,
    /// The write's own writer, when not the record's sticky one. In memory
    /// only.
    writer: Option<WriterKey>,
    retries: u32,
    due: Option<Instant>,
    budget: Arc<WriteBudget>,
    done: Completion,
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
    budget: Arc<WriteBudget>,
}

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
    /// Write own-record state with a bounded wait for confirmation. A newer durable write
    /// to the same slot replaces the old payload.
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
        self.submit_write(id, subkey, data, writer, WriteMode::Durable)
            .await
    }

    /// Hold the caller's lease through settlement. The caller bounds this
    /// wait with its command deadline. Dropping it cancels further sends and
    /// removes only this write from the held queue.
    pub(super) async fn set_and_wait(
        &self,
        lease: LeaseId,
        subkey: u32,
        data: Vec<u8>,
        writer: Option<WriterKey>,
        republish: bool,
    ) -> Outcome {
        let (key, _) = self.lookup(lease)?;
        let scoped = Arc::new(ScopedWrite {
            lease,
            stop: self.write_stop()?.child_token(),
            republish,
        });
        let _wait = HeldWait {
            pool: self,
            slot: (key, subkey),
            scoped: Arc::clone(&scoped),
        };
        self.submit_write(lease, subkey, data, writer, WriteMode::Scoped(scoped))
            .await
    }

    pub(super) fn begin_durable(
        &self,
        slot: (String, u32),
        data: Vec<u8>,
        writer: Option<WriterKey>,
        scoped: Option<Arc<ScopedWrite>>,
    ) -> (Arc<WriteBudget>, DurableWait, bool) {
        let mut held = self.held.lock();
        if let Some(entry) = held.get(&slot).filter(|entry| {
            scoped.is_none()
                && entry.budget.scoped.is_none()
                && entry.data == data
                && entry.writer == writer
        }) {
            return (Arc::clone(&entry.budget), entry.done.subscribe(), false);
        }
        let budget = WriteBudget::new(scoped);
        let (done, result) = watch::channel(None);
        let entry = HeldWrite {
            data,
            writer,
            retries: 0,
            due: None,
            budget: Arc::clone(&budget),
            done,
        };
        let subkey = slot.1;
        if let Some(old) = held.insert(slot, entry) {
            old.done.send_replace(Some(Err(PortError::NotStored {
                subkey,
                outcome: "replaced by a newer durable write".into(),
            })));
        }
        drop(held);
        self.start_repush();
        self.held_changed.notify_one();
        (budget, result, true)
    }

    pub(super) fn finish_durable(
        &self,
        slot: &(String, u32),
        budget: &Arc<WriteBudget>,
        result: Result<SetOutcome, PortError>,
    ) {
        let mut held = self.held.lock();
        let Some(entry) = held
            .get_mut(slot)
            .filter(|e| Arc::ptr_eq(&e.budget, budget))
        else {
            return;
        };
        let result = match result {
            Err(PortError::Timeout(_) | PortError::LocalRouteLost(_))
                if budget.scoped.is_some() =>
            {
                Ok(SetOutcome::Unconfirmed)
            }
            result => result,
        };
        match &result {
            Err(PortError::Closed) if self.repush_stop.is_cancelled() => return,
            Ok(SetOutcome::Offline | SetOutcome::Unconfirmed) | Err(PortError::Unreachable(_)) => {
                let handoff = match result {
                    Ok(SetOutcome::Offline) => Some(SetOutcome::Offline),
                    _ if budget.exhausted() => Some(SetOutcome::Unconfirmed),
                    _ => None,
                };
                if let Some(outcome) = handoff {
                    budget.background.store(true, Ordering::Relaxed);
                    entry.done.send_replace(Some(Ok(outcome)));
                }
                if budget.scoped.is_some() && entry.due.is_none() {
                    tracing::warn!(record = %slot.0, subkey = slot.1, "initial record write held");
                }
                entry.due = Some(Instant::now() + backoff(entry.retries));
                entry.retries = entry.retries.saturating_add(1);
                self.held_changed.notify_one();
                return;
            }
            _ => {}
        }
        let entry = held.remove(slot).expect("current durable write");
        let landed = matches!(result, Ok(SetOutcome::Landed | SetOutcome::Unchanged));
        // Keep the slot locked through publication so a replacement cannot
        // get ahead of this write's settlement. Every write that leaves
        // the held set settles, a first attempt's hard failure too: a
        // waiter on the held writes wakes on `settled` alone. Only a
        // replacement (`begin_durable`) settles nothing, as the slot stays
        // held by the newer write.
        self.publish_settled(slot, landed);
        if landed
            && budget
                .scoped
                .as_ref()
                .is_none_or(|write| write.republish && !write.stop.is_cancelled())
        {
            self.republish_after(&slot.0, slot.1, entry.data, entry.writer);
        }
        entry.done.send_replace(Some(result));
    }

    /// Writes that settled from now on (plan C7.13). A receiver that lags
    /// past the buffer misses the oldest; its pending entries stay pending
    /// until the slot's next settle.
    #[must_use]
    pub fn settled(&self) -> tokio::sync::broadcast::Receiver<Settled> {
        self.settled.subscribe()
    }

    fn publish_settled(&self, slot: &(String, u32), landed: bool) {
        let _ = self.settled.send(Settled {
            record_key: slot.0.clone(),
            subkey: slot.1,
            landed,
        });
    }

    pub(super) fn durable_is_current(&self, key: &str, subkey: u32, budget: &WriteBudget) -> bool {
        self.held
            .lock()
            .get(&(key.to_owned(), subkey))
            .is_some_and(|entry| std::ptr::eq(entry.budget.as_ref(), budget))
    }

    pub(super) fn start_durable_attempt(
        &self,
        key: &str,
        subkey: u32,
        budget: &WriteBudget,
    ) -> bool {
        let held = self.held.lock();
        held.get(&(key.to_owned(), subkey)).is_some_and(|entry| {
            std::ptr::eq(entry.budget.as_ref(), budget) && budget.start_attempt()
        })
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
            .filter(|(_, write)| write.budget.scoped.is_none())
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
            let budget = WriteBudget::new(None);
            budget.background.store(true, Ordering::Relaxed);
            self.held
                .lock()
                .entry((write.record_key, write.subkey))
                .or_insert_with(|| HeldWrite {
                    data: write.data,
                    writer: None,
                    retries: 0,
                    due: Some(Instant::now() + REPUSH_MIN),
                    budget,
                    done: watch::channel(None).0,
                });
        }
        self.start_repush();
        self.held_changed.notify_one();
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
            if key == record && write.due.is_some() {
                write.due = Some(now);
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
            let held: Vec<_> = self
                .held
                .lock()
                .iter()
                .filter_map(|((key, _), write)| {
                    Some((
                        key.clone(),
                        write.writer.is_some() || write.budget.scoped.is_some(),
                        write.due?,
                        (!write.budget.background()).then_some(write.budget.deadline),
                    ))
                })
                .collect();
            // Before the node is ready a held write is never sent (it would
            // only miss): only a budget's deadline is due, and the ready
            // edge below makes everything held due at once.
            let network_ready = *ready.borrow();
            let next_due = held
                .into_iter()
                .filter_map(|(key, own_writer, due, deadline)| {
                    if network_ready && (own_writer || self.writable(&key)) {
                        deadline.map_or(Some(due), |deadline| Some(due.min(deadline)))
                    } else {
                        deadline
                    }
                })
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
                            if write.due.is_some() {
                                write.due = Some(now);
                            }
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

    /// Re-push every held write that is due, the slots side by side: at
    /// the ready edge everything held is due at once, and one slot's set
    /// never waits behind another's (each slot keeps its own queue; Veilid
    /// bounds the sets in flight, `acquire_gated_set`).
    async fn repush_due(&self) {
        let now = Instant::now();
        let due: Vec<DuePush> = self
            .held
            .lock()
            .iter()
            .filter(|(_, w)| w.due.is_some_and(|due| due <= now || w.budget.expired()))
            .map(|(slot, w)| DuePush {
                slot: slot.clone(),
                data: w.data.clone(),
                writer: w.writer.clone(),
                budget: Arc::clone(&w.budget),
            })
            .collect();
        let mut pushes: futures::stream::FuturesUnordered<_> =
            due.into_iter().map(|due| self.repush_one(due)).collect();
        while futures::StreamExt::next(&mut pushes).await.is_some() {}
    }

    async fn repush_one(
        &self,
        DuePush {
            slot,
            data,
            writer,
            budget,
        }: DuePush,
    ) {
        // Drain stops the re-push before a write starts; what is left stays
        // held.
        if self.repush_stop.is_cancelled() {
            return;
        }
        if budget.exhausted() {
            self.finish_durable(&slot, &budget, Ok(SetOutcome::Unconfirmed));
            return;
        }
        if !self.durable_is_current(&slot.0, slot.1, &budget) {
            return;
        }
        // No writer of its own and not held writable (yet): `wake_held`
        // re-schedules it.
        if budget.scoped.is_none() && writer.is_none() && !self.writable(&slot.0) {
            return;
        }
        let mode = WriteMode::Repush(Arc::clone(&budget));
        let pushed = if let Some(scoped) = &budget.scoped {
            self.submit_write(scoped.lease, slot.1, data, writer, mode)
                .await
        } else {
            self.push_held(&slot, data, writer, mode).await
        };
        self.finish_durable(&slot, &budget, pushed);
    }

    async fn push_held(
        &self,
        slot: &(String, u32),
        data: Vec<u8>,
        writer: Option<WriterKey>,
        mode: WriteMode,
    ) -> Outcome {
        match self.acquire(&slot.0, None, OpenIntent::Hold).await {
            Ok(lease) => {
                let outcome = self.submit_write(lease, slot.1, data, writer, mode).await;
                self.release(lease).await;
                outcome
            }
            Err(error) => Err(error),
        }
    }
}

#[cfg(test)]
#[path = "durable_tests.rs"]
mod tests;
