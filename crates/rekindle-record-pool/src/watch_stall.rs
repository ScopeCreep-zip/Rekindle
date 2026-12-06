//! Recover a missed notification after an armed watch has gone quiet.

use std::collections::HashMap;
use std::time::Duration;

use rekindle_records::port::ReportScope;
use tokio::sync::watch;
use tokio::time::Instant;

use super::{range, watch::Mutability, RecordPool};

/// Veilid's fallback watch inspection backs off to five minutes.
const WATCH_SILENCE: Duration = Duration::from_secs(300);

pub(super) type WatchActivity = HashMap<String, watch::Sender<Instant>>;

impl RecordPool {
    pub(super) fn start_watch_inspect(&self, key: &str) {
        let (activity, mut changes) = watch::channel(Instant::now());
        {
            let records = self.records.lock();
            if !records
                .get(key)
                .is_some_and(|record| record.mutability == Mutability::Mutable)
            {
                return;
            }
            self.watch_activity.lock().insert(key.to_owned(), activity);
        }
        let pool = self.this.clone();
        let drain = self.repush_stop.clone();
        let key = key.to_owned();
        self.scope
            .spawn_with_token_or_drop("dht stalled watch", move |stop| async move {
                loop {
                    tokio::select! {
                        biased;
                        () = stop.cancelled() => return,
                        () = drain.cancelled() => return,
                        changed = changes.changed() => {
                            if changed.is_err() {
                                return;
                            }
                        }
                        () = tokio::time::sleep(WATCH_SILENCE) => {
                            let Some(pool) = pool.upgrade() else { return };
                            pool.inspect_stalled_watch(&key).await;
                        }
                    }
                }
            });
    }

    pub(super) fn note_watch_activity(&self, key: &str) {
        if let Some(activity) = self.watch_activity.lock().get(key) {
            activity.send_replace(Instant::now());
        }
    }

    pub(super) fn stalled_watch(
        &self,
        key: &str,
    ) -> Option<(rekindle_records::lease::LeaseId, Vec<u32>)> {
        let stalled = self
            .watch_activity
            .lock()
            .get(key)
            .is_some_and(|activity| activity.borrow().elapsed() >= WATCH_SILENCE);
        if !stalled || self.unarmed.lock().contains(key) {
            return None;
        }
        let table = self.table.lock();
        let lease = table.holder(key)?;
        let subkeys = table.watched(key);
        (!subkeys.is_empty()).then(|| (lease, range(&subkeys)))
    }

    async fn inspect_stalled_watch(&self, key: &str) {
        // A record with scheduled republishing checks its watch in that
        // round, using the same network report as the resend decision.
        if self.has_republish(key) {
            return;
        }
        let Some((lease, set)) = self.stalled_watch(key) else {
            return;
        };
        let key = key.to_owned();
        let inspected = set.clone();
        let report = self
            .run("dht stalled watch inspect", move |backend| async move {
                backend
                    .inspect(&key, Some(&set), ReportScope::UpdateGet)
                    .await
            })
            .await;
        if let Ok(report) = report {
            // Reuse the normal read's cap on unconfirmed inspect claims and
            // its sequence ledger for publishing each fetched change.
            self.read_inspected(lease, &report, Some(&inspected)).await;
        }
    }
}
