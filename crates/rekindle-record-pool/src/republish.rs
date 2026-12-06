//! Own-write republish (plan E3.4 LV1, lead decision OW1).
//!
//! A write to one of our own records can come back stored while it reached
//! only one side of a split network: Veilid 0.5.8 ends a set at consensus
//! once `set_value_count` (5) of the nodes its fanout reached accept it,
//! closest or not (`set_value.rs:441`), and also counts one that times out
//! or exhausts with `get_value_count` (3) consensus nodes as landed
//! (`storage_manager/mod.rs:990-1028`), and never re-pushes it; a get after
//! the heal settles on `get_value_count` (3) holders of the newest seq it
//! saw (`get_value.rs:328`, `:498-512`), so readers can settle on the old
//! value. Veilid's own rehydration skips records this node created this
//! session (`open_record.rs:62-81`) and runs only on a `Hold` re-open,
//! which stops when we leave a community (plan, leave3).
//!
//! So after a write that stored (`Landed` or `Unchanged`) through
//! [`RecordPool::set_durable`] or [`RecordPool::set_republished`], the same
//! bytes are checked and, where the network lacks them, re-sent at the same seq: a set whose data and writer equal the
//! local copy keeps its seq and resends the stored bytes
//! (`set_value.rs:353-366`), which a store already holding it takes as
//! nothing new. Re-sends come 60 s after the write, then at doubling waits
//! up to 30 min, until 24 h have passed or a newer value replaced it
//! (a newer write through either call, any other write that changed our
//! local copy, or a newer value the network holds). One entry per (record,
//! subkey); the newest write replaces the older one's entry.
//!
//! Each round is inspect-first (lead decision OW2): the due entries are
//! grouped by record and each record gets one inspect of its due subkeys,
//! the check Veilid's own rehydration makes before it writes (0.5.8
//! `rehydrate.rs:170-215`, `:371-405`). Only a subkey whose network seq is
//! behind ours, or that the network holds none of, is re-sent; one the
//! network holds at our seq costs nothing more, one it holds newer ends
//! the entry. Rehydration also re-sends a seq the network holds with fewer
//! than `set_value_count` consensus nodes (`rehydrate.rs:388-394`), but
//! Veilid's public report carries only the seq the fanout settled on, not
//! its holder count (`dht_record_report.rs:9-20`). So the inspect is in the
//! get scope (`inspect_record.rs:426-450`): it stops, as a reader's get
//! does, at `get_value_count` holders of the first seq they agree on and
//! discards a newer seq answered after (`inspect_record.rs:672-705`), so
//! it reports our seq only when a reader would settle on it, and an older
//! seq whenever `get_value_count` holders of it answer before ours. A set
//! scope inspect waits for `set_value_count` holders, so it reports our
//! seq as held while a reader's get has already settled on the older one
//! (a write that stored on one side of a split, plan E3.4 LV1). An
//! inspect that fails sends nothing and leaves every subkey due for the
//! next round. A fully landed record costs one inspect per round.
//!
//! The republish is also where an identical re-push's landedness is
//! checked (DHT1). Veilid answers `Ok(None)` for a set at consensus and for
//! a fanout below it (fork `e1158844` `set_value.rs:306-308`; the
//! `set_dht_value` doc: "a failed network fanout does not error"), and an
//! identical value keeps its seq (`set_value.rs:353-366`), so the set's return
//! and the local seq say nothing about whether that re-push reached the
//! network; the pool reports it `Unchanged`. Veilid's way to learn what the
//! network holds is a network-scope inspect (`inspect_dht_record`,
//! `routing_context.rs:945`: `SyncSet` "useful for determining if the unchanged
//! local copy should be pushed to the network"; the fanout,
//! `inspect_record.rs`), and every `Unchanged` from [`RecordPool::set_durable`],
//! [`RecordPool::set_republished`] or a held write's re-push enters this
//! schedule exactly as a `Landed` does: 60 s later its record is inspected,
//! and a subkey the network holds behind our seq is re-sent. The inspect is
//! the get scope rather than `SyncSet` for the reason above (a reader's view,
//! not the writer's). No inspect follows the set itself: the bytes were
//! already ours on the network (the local copy is stored only by a landed
//! write or a network read; a missed write stores nothing), so the re-push
//! risks nothing a reader saw, and the first round settles it.
//!
//! Session-scoped: the entries live in the session's pool, not in a
//! community's scope, so a leave's last write is re-sent after the leave
//! shut its community down. Logout's drain stops the task; nothing is
//! persisted. The writer is kept in memory only, like a held write's.
//!
//! Present-tense writes (presence beats, the profile status, registry
//! rows) use plain [`RecordPool::set`] and are never re-sent: their writer
//! rewrites them every beat, and a stale one re-sent would claim a
//! presence we no longer have.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use rekindle_records::lease::LeaseId;
use rekindle_records::port::{
    OpenIntent, PortError, RecordReport, ReportScope, SetOutcome, WriterKey,
};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::{set_failed, write::WriteMode, RecordPool};

/// The first re-send's wait after the write.
const FIRST: Duration = Duration::from_secs(60);
/// The longest wait between two re-sends.
const CAP: Duration = Duration::from_secs(30 * 60);
/// How far ahead a due record's other entries join its round.
const JOIN: Duration = Duration::from_secs(60);
/// How long after the write re-sends go on.
const WINDOW: Duration = Duration::from_secs(24 * 60 * 60);

/// The wait before re-send `sent + 1`, after `sent` re-sends: 60 s,
/// doubling, capped at 30 min.
fn wait_after(sent: u32) -> Duration {
    FIRST.saturating_mul(1 << sent.min(5)).min(CAP)
}

/// When re-send `sent + 1` falls due, the last one having gone at `last`;
/// `None` once that is past the window that opened at `since`.
fn next_due(since: Instant, sent: u32, last: Instant) -> Option<Instant> {
    let due = last + wait_after(sent);
    (due <= since + WINDOW).then_some(due)
}

/// One own write being re-sent.
struct Entry {
    data: Vec<u8>,
    writer: WriterKey,
    since: Instant,
    sent: u32,
    due: Instant,
}

/// The pool's own-write republish state.
#[derive(Default)]
pub(super) struct Republish {
    entries: Mutex<BTreeMap<(String, u32), Entry>>,
    cancelled: Arc<Mutex<BTreeSet<(String, u32)>>>,
    changed: tokio::sync::Notify,
    started: AtomicBool,
}

/// What one re-send found.
#[derive(Debug, Clone, Copy)]
enum Resent {
    /// Sent at the same seq; the network holds ours.
    Sent,
    /// Not sent, or the network holds a newer value: a newer write won.
    Superseded,
    /// The network already holds ours at its seq: nothing was sent.
    Held,
    /// Not stored this time (offline, unreachable, or the inspect
    /// failed): the next round tries.
    Missed,
    /// Veilid refused the write itself: no re-send can land it.
    Refused,
}

impl RecordPool {
    /// [`set`](Self::set) for a value of our own record that every reader
    /// must reach (a member record's card, routes, op-log head and
    /// frontier): once stored, it is re-sent (OW1, this module). A miss is
    /// returned to the caller, which owns its retry.
    ///
    /// # Errors
    /// As [`set`](Self::set).
    pub async fn set_republished(
        &self,
        id: LeaseId,
        subkey: u32,
        data: Vec<u8>,
        writer: Option<WriterKey>,
    ) -> Result<SetOutcome, PortError> {
        self.submit_write(id, subkey, data, writer, WriteMode::Republished)
            .await
    }

    /// Re-send `data`, which just stored on `key`'s `subkey`, from 60 s on.
    pub(super) fn republish_after(
        &self,
        key: &str,
        subkey: u32,
        data: Vec<u8>,
        writer: Option<WriterKey>,
    ) {
        let Some(writer) = writer.or_else(|| self.table.lock().writer(key).cloned()) else {
            return;
        };
        if self.repush_stop.is_cancelled() {
            return;
        }
        let now = Instant::now();
        let slot = (key.to_owned(), subkey);
        {
            let mut entries = self.republish.entries.lock();
            if self.republish.cancelled.lock().contains(&slot) {
                return;
            }
            entries.insert(
                slot,
                Entry {
                    data,
                    writer,
                    since: now,
                    sent: 0,
                    due: now + wait_after(0),
                },
            );
        }
        self.start_republish();
        self.republish.changed.notify_one();
    }

    pub(super) fn has_republish(&self, key: &str) -> bool {
        self.republish
            .entries
            .lock()
            .range((key.to_owned(), 0)..)
            .next()
            .is_some_and(|((record, _), _)| record == key)
    }

    /// Own writes being re-sent, by (record key, subkey).
    #[must_use]
    pub fn republishing(&self) -> Vec<(String, u32)> {
        self.republish.entries.lock().keys().cloned().collect()
    }

    /// Retire queued re-sends for this record. A write that finishes
    /// concurrently cannot re-register them.
    pub fn cancel_republish(&self, record: &str, subkeys: &[u32]) {
        let mut entries = self.republish.entries.lock();
        let mut cancelled = self.republish.cancelled.lock();
        for &subkey in subkeys {
            let slot = (record.to_owned(), subkey);
            entries.remove(&slot);
            cancelled.insert(slot);
        }
        self.republish.changed.notify_one();
    }

    fn start_republish(&self) {
        let Some(pool) = self.this.upgrade() else {
            return;
        };
        if self.republish.started.swap(true, Ordering::AcqRel) {
            return;
        }
        self.scope
            .spawn_with_token_or_drop("own write republish", move |stop| async move {
                pool.republish_loop(stop).await;
            });
    }

    async fn republish_loop(self: Arc<Self>, stop: CancellationToken) {
        loop {
            let next = self.republish.entries.lock().values().map(|e| e.due).min();
            tokio::select! {
                biased;
                () = stop.cancelled() => return,
                () = self.repush_stop.cancelled() => return,
                () = async {
                    match next {
                        Some(due) => tokio::time::sleep_until(due).await,
                        None => std::future::pending().await,
                    }
                } => {}
                () = self.republish.changed.notified() => continue,
            }
            self.republish_due().await;
        }
    }

    /// One round: the due entries grouped by record, one inspect per
    /// record, and a re-send of only the subkeys the network holds behind
    /// ours (OW2).
    async fn republish_due(&self) {
        let now = Instant::now();
        let by_record = {
            let entries = self.republish.entries.lock();
            let records: BTreeSet<&str> = entries
                .iter()
                .filter(|(_, e)| e.due <= now)
                .map(|((key, _), _)| key.as_str())
                .collect();
            // A due record's other entries falling due within [`JOIN`] join
            // its round: a record written in batches (the prekey record's
            // slots) costs one inspect per round, not one per batch.
            let mut by_record: BTreeMap<String, Vec<Due>> = BTreeMap::new();
            for ((key, subkey), e) in entries.iter() {
                if records.contains(key.as_str()) && e.due <= now + JOIN {
                    by_record.entry(key.clone()).or_default().push(Due {
                        subkey: *subkey,
                        data: e.data.clone(),
                        writer: e.writer.clone(),
                    });
                }
            }
            by_record
        };
        let (mut records, mut resent) = (0usize, 0usize);
        for (key, due) in by_record {
            if self.repush_stop.is_cancelled() {
                return;
            }
            records += 1;
            for (d, found) in self.republish_record(&key, due).await {
                resent += usize::from(d.sent);
                self.settle(&key, &d, found);
            }
        }
        tracing::info!(records, resent, "own write republish round");
    }

    /// Advance or drop `key`'s entry for `d.subkey` after this round found
    /// `found`.
    fn settle(&self, key: &str, d: &Done, found: Resent) {
        let slot = (key.to_owned(), d.subkey);
        let mut entries = self.republish.entries.lock();
        // A newer write replaced the entry meanwhile: it starts its own
        // schedule.
        let Some(entry) = entries.get_mut(&slot) else {
            return;
        };
        if entry.data != d.data {
            return;
        }
        let attempt = entry.sent.saturating_add(1);
        let next = match found {
            Resent::Sent | Resent::Held | Resent::Missed => {
                next_due(entry.since, attempt, Instant::now())
            }
            Resent::Superseded | Resent::Refused => None,
        };
        match next {
            Some(due) => {
                entry.sent = attempt;
                entry.due = due;
            }
            None => {
                entries.remove(&slot);
            }
        }
        tracing::debug!(
            kind = "own record subkey",
            subkey = slot.1,
            attempt,
            outcome = ?found,
            last = next.is_none(),
            "own write republish checked"
        );
    }

    /// Inspect `key` once for its due subkeys and re-send those the network
    /// holds behind our seq. An inspect that fails sends nothing: every
    /// subkey stays due for the next round.
    async fn republish_record(&self, key: &str, due: Vec<Due>) -> Vec<(Done, Resent)> {
        let lease = match self.acquire(key, None, OpenIntent::Check).await {
            Ok(lease) => Ok(lease),
            Err(PortError::Unreachable(_) | PortError::Closed) => Err(Resent::Missed),
            Err(_) => Err(Resent::Refused),
        };
        let lease = match lease {
            Ok(lease) => lease,
            Err(found) => return due.into_iter().map(|d| (d.done(false), found)).collect(),
        };
        let mut subkeys: Vec<u32> = due.iter().map(|d| d.subkey).collect();
        let stalled = self.stalled_watch(key);
        if let Some((_, watched)) = &stalled {
            subkeys.extend(watched);
            subkeys.sort_unstable();
            subkeys.dedup();
        }
        let k = key.to_owned();
        // Get scope: the fanout a reader's get uses, counting
        // `get_value_count` holders, starting from nothing local (0.5.8
        // `inspect_record.rs:322-330`, `:438-449`; see the module notes).
        let report = self
            .run("dht republish inspect", move |backend| async move {
                backend
                    .inspect(&k, Some(&subkeys), ReportScope::SyncGet)
                    .await
            })
            .await;
        if let (Ok(report), Some((watch_lease, watched))) = (&report, stalled) {
            self.note_watch_activity(key);
            self.read_inspected(watch_lease, report, Some(&watched))
                .await;
        }
        let mut out = Vec::with_capacity(due.len());
        for d in due {
            let found = match &report {
                Err(_) => Resent::Missed,
                Ok(report) => match standing(report, d.subkey) {
                    Standing::Newer => Resent::Superseded,
                    Standing::Held => Resent::Held,
                    Standing::Behind => {
                        let found = self
                            .resend(key, d.subkey, d.data.clone(), d.writer.clone())
                            .await;
                        out.push((d.done(true), found));
                        continue;
                    }
                },
            };
            out.push((d.done(false), found));
        }
        self.release(lease).await;
        out
    }

    /// Re-send `data` to `key`'s `subkey` at its seq, if our local copy
    /// still holds it from `writer`. The record is leased by the caller.
    async fn resend(&self, key: &str, subkey: u32, data: Vec<u8>, writer: WriterKey) -> Resent {
        let key = key.to_owned();
        let cancelled = Arc::clone(&self.republish.cancelled);
        let (Ok(stop), Some(pool)) = (self.write_stop(), self.this.upgrade()) else {
            return Resent::Missed;
        };
        let state = self.record_writes(&key, subkey);
        let result = self
            .run("dht republish", move |backend| async move {
                let mut history = state.history.lock().await;
                history.wait(&stop).await?;
                // Only resend the current local copy, after waiting for any
                // active write that could replace it.
                let local = backend.get(&key, subkey, false).await?;
                let Some(local) = local.filter(|v| v.data == data && v.writer == writer.public)
                else {
                    return Ok(Resent::Superseded);
                };
                if cancelled.lock().contains(&(key.clone(), subkey)) {
                    return Ok(Resent::Superseded);
                }
                let signer = Some(writer.public.as_str());
                match history
                    .confirm_timeout(&pool, &key, subkey, &data, signer)
                    .await
                {
                    Ok(Some(outcome)) => {
                        history.record_result(false, pool.write_random.as_ref());
                        return Ok(if matches!(outcome, SetOutcome::Superseded(_)) {
                            Resent::Superseded
                        } else {
                            Resent::Sent
                        });
                    }
                    Ok(None) => {}
                    Err(_) => {
                        history.record_result(true, pool.write_random.as_ref());
                        return Ok(Resent::Missed);
                    }
                }
                if stop.is_cancelled() {
                    return Ok(Resent::Missed);
                }
                history.forget_timeout(subkey);
                let settled = backend.set(&key, subkey, data.clone(), Some(&writer)).await;
                history.record_result(settled.is_err(), pool.write_random.as_ref());
                if let Err(error) = &settled {
                    if error.kind == rekindle_records::port::DhtErrorKind::Timeout {
                        history.note_timeout(subkey, &data, signer, local.seq);
                    }
                }
                Ok(match settled? {
                    Some(v) if v.data != data || v.writer != writer.public => Resent::Superseded,
                    _ => Resent::Sent,
                })
            })
            .await;
        match result {
            Ok(resent) => resent,
            Err(e) if e.kind == rekindle_records::port::DhtErrorKind::Timeout => Resent::Missed,
            Err(e) => match set_failed(&e) {
                Ok(_) | Err(PortError::Unreachable(_) | PortError::Closed) => Resent::Missed,
                Err(_) => Resent::Refused,
            },
        }
    }
}

/// One due entry of a round.
struct Due {
    subkey: u32,
    data: Vec<u8>,
    writer: WriterKey,
}

impl Due {
    fn done(self, sent: bool) -> Done {
        Done {
            subkey: self.subkey,
            data: self.data,
            sent,
        }
    }
}

/// A due entry after its round: whether a set went out for it.
struct Done {
    subkey: u32,
    data: Vec<u8>,
    sent: bool,
}

/// Where the network stands on one of our subkeys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Standing {
    /// The network's seq is ours: landed, nothing to send.
    Held,
    /// The network's seq is behind ours, or it holds none.
    Behind,
    /// The network holds a newer seq: a newer write won.
    Newer,
}

/// `subkey`'s standing in an inspect `report`. Veilid reports, per subkey,
/// the seq the get-scope fanout settled on: the first seq
/// `get_value_count` holders agreed on, a newer one seen after that
/// discarded (0.5.8 `inspect_record.rs:672-705`). A subkey the report
/// leaves out is behind (a re-send checks the local copy first).
fn standing(report: &RecordReport, subkey: u32) -> Standing {
    let Some(i) = report.subkeys.iter().position(|s| *s == subkey) else {
        return Standing::Behind;
    };
    let local = report.local_seqs.get(i).copied().flatten();
    let network = report.network_seqs.get(i).copied().flatten();
    match (local, network) {
        (Some(l), Some(n)) if n == l => Standing::Held,
        (Some(l), Some(n)) if n > l => Standing::Newer,
        (None, Some(_)) => Standing::Newer,
        _ => Standing::Behind,
    }
}

#[cfg(test)]
mod tests;
