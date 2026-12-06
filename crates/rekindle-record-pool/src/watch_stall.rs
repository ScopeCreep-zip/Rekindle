//! Recover a missed notification after an armed watch has gone quiet.

use std::collections::HashMap;
use std::time::Duration;

use rekindle_records::port::ReportScope;
use tokio::sync::watch;

use super::{range, watch::Mutability, RecordPool};

/// Veilid's fallback watch inspection backs off to five minutes.
const WATCH_SILENCE: Duration = Duration::from_secs(300);

pub(super) type WatchActivity = HashMap<String, watch::Sender<()>>;

impl RecordPool {
    pub(super) fn start_watch_inspect(&self, key: &str) {
        let (activity, mut changes) = watch::channel(());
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
            activity.send_replace(());
        }
    }

    async fn inspect_stalled_watch(&self, key: &str) {
        let (lease, subkeys) = {
            let table = self.table.lock();
            (table.holder(key), table.watched(key))
        };
        let Some(lease) = lease else { return };
        if subkeys.is_empty()
            || self.unarmed.lock().contains(key)
            || !self
                .lookup(lease)
                .is_ok_and(|(_, opened)| opened.mutability == Mutability::Mutable)
        {
            return;
        }
        let key = key.to_owned();
        let set = range(&subkeys);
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
            self.read_inspected(lease, &report, true).await;
        }
    }
}
