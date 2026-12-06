//! Reads, writes and inspects on leased records.

use rekindle_records::lease::{LeaseId, SubkeySet};
use rekindle_records::port::{
    DhtCallError, DhtErrorKind, OpenIntent, RecordReport, RecordValue, ReportScope, SetOutcome,
    WriterKey,
};

use super::{
    durable::WriteBudget,
    range, to_port,
    write::{Request, WriteHistory, WriteMode},
    RecordPool,
};
use rekindle_records::port::PortError;

/// How the pool reports a set that failed: `TryAgain` is a write short of consensus that Veilid
/// errors on (offline before the fanout, an outbound error, or a fanout below consensus at the max
/// seq: stock 0.5.8 `set_value.rs:248-255,276-290,306-308`); nothing was stored locally or
/// queued. A fanout below consensus otherwise answers `Ok(None)` ([`RecordPool::set`]).
///
/// # Errors
/// Every kind but `TryAgain`, as [`to_port`](crate::to_port).
pub fn set_failed(e: &DhtCallError) -> Result<SetOutcome, PortError> {
    match e.kind {
        DhtErrorKind::TryAgain => Ok(SetOutcome::Offline),
        _ => Err(to_port(e)),
    }
}

/// How many times a set whose value settled contested is written above the
/// contested seq before the pool reports what it stored: once is enough
/// unless another holder of the writer key keeps writing at the new seq.
const CONTESTED_ROUNDS: u32 = 2;

impl RecordPool {
    /// Read a subkey. Even with `force_refresh`, a cached value or `None`
    /// can come back without a network answer. Use [`Self::read_newest`]
    /// for a transactional freshness check, or network inspection to
    /// verify a known sequence. If freshness cannot be established,
    /// treat the result as unconfirmed.
    ///
    /// # Errors
    /// The lease is not held, or the read failed within the retry budget.
    ///
    /// A read of a watched subkey that answered a seq past every seq handed
    /// to a consumer publishes the change it absorbed (`changed.rs`, lead
    /// decisions 57 and 61).
    pub async fn get(
        &self,
        id: LeaseId,
        subkey: u32,
        force_refresh: bool,
    ) -> Result<Option<RecordValue>, PortError> {
        self.get_publishing(id, subkey, force_refresh, true).await
    }

    /// [`get`](Self::get); `publish` is false only for a hinted read, the
    /// handler of the change that named the subkey.
    pub(crate) async fn get_publishing(
        &self,
        id: LeaseId,
        subkey: u32,
        force_refresh: bool,
        publish: bool,
    ) -> Result<Option<RecordValue>, PortError> {
        self.get_with_publish_floor(id, subkey, force_refresh, publish, None)
            .await
    }

    /// Apply the local sequence captured by a stalled watch inspection
    /// before publishing. Its unauthenticated claim can overstate the seq
    /// the signed read actually returns.
    pub(super) async fn get_with_publish_floor(
        &self,
        id: LeaseId,
        subkey: u32,
        force_refresh: bool,
        publish: bool,
        local: Option<u32>,
    ) -> Result<Option<RecordValue>, PortError> {
        let (key, _) = self.lookup(id)?;
        let k = key.clone();
        let value = self
            .run_retrying("dht get", move |backend| {
                let k = k.clone();
                async move { backend.get(&k, subkey, force_refresh).await }
            })
            .await
            .map_err(|e| to_port(&e))?;
        if let Some(value) = value.as_ref().filter(|value| Some(value.seq) > local) {
            self.hand_read(&key, subkey, value, publish);
        }
        Ok(value)
    }

    /// Read a subkey through a read-only DHT transaction: the newest value
    /// a transaction's node set holds (a gap read,
    /// [`DhtBackend::get_newest`](rekindle_records::port::DhtBackend::get_newest)).
    ///
    /// # Errors
    /// The lease is not held, or the read failed within the retry budget.
    pub async fn read_newest(
        &self,
        id: LeaseId,
        subkey: u32,
    ) -> Result<Option<RecordValue>, PortError> {
        let (key, _) = self.lookup(id)?;
        self.run_retrying("dht transaction get", move |backend| {
            let k = key.clone();
            async move { backend.get_newest(&k, subkey).await }
        })
        .await
        .map_err(|e| to_port(&e))
    }

    /// Inspect the leased record.
    ///
    /// # Errors
    /// The lease is not held, or the inspect failed within the retry budget.
    pub async fn inspect(
        &self,
        id: LeaseId,
        subkeys: Option<SubkeySet>,
        scope: ReportScope,
    ) -> Result<RecordReport, PortError> {
        let (key, _) = self.lookup(id)?;
        self.run_retrying("dht inspect", move |backend| {
            let (k, s) = (key.clone(), subkeys.as_ref().map(range));
            async move { backend.inspect(&k, s.as_deref(), scope).await }
        })
        .await
        .map_err(|e| to_port(&e))
    }

    async fn local_seq(&self, key: &str, subkey: u32) -> Result<Option<u32>, DhtCallError> {
        let report = self
            .backend
            .inspect(key, Some(&[subkey]), ReportScope::Local)
            .await?;
        Ok(report.local_seqs.first().copied().flatten())
    }

    /// The public key a write would sign with: the explicit writer, else
    /// the lease's.
    fn signer(&self, key: &str, writer: Option<&WriterKey>) -> Option<String> {
        match writer {
            Some(w) => Some(w.public.clone()),
            None => self.table.lock().writer(key).map(|w| w.public.clone()),
        }
    }

    /// Whether the local copy of `subkey` already holds `data` from
    /// `signer`. Veilid does not advance the seq for such a write.
    async fn is_local_copy(
        &self,
        key: &str,
        subkey: u32,
        data: &[u8],
        signer: Option<&str>,
    ) -> Result<bool, DhtCallError> {
        let Some(signer) = signer else {
            return Ok(false);
        };
        let local = self.backend.get(key, subkey, false).await?;
        Ok(local.is_some_and(|v| v.data == data && v.writer == signer))
    }

    /// Write a subkey, with `writer` when it differs from the lease's.
    /// The size is checked before Veilid sees the value (R8). Writes to
    /// distinct subkeys can run concurrently. A newer pending write to the
    /// same subkey replaces the older one.
    ///
    /// # Errors
    /// The lease is not held, the value is too large, or Veilid failed in a
    /// way that is not a network outcome. A replaced write returns
    /// [`PortError::NotStored`].
    pub async fn set(
        &self,
        id: LeaseId,
        subkey: u32,
        data: Vec<u8>,
        writer: Option<WriterKey>,
    ) -> Result<SetOutcome, PortError> {
        self.submit_write(id, subkey, data, writer, WriteMode::Plain)
            .await
    }

    pub(super) async fn submit_write(
        &self,
        id: LeaseId,
        subkey: u32,
        data: Vec<u8>,
        writer: Option<WriterKey>,
        mode: WriteMode,
    ) -> Result<SetOutcome, PortError> {
        let (key, opened) = self.lookup(id)?;
        if writer.is_none() && self.table.lock().writer(&key).is_none() {
            return Err(PortError::NotWritable(key));
        }
        if data.len() > opened.key_cap {
            return Err(PortError::SubkeyTooLarge {
                subkey,
                len: data.len(),
                cap: opened.key_cap,
            });
        }
        self.queue_write(key, id, subkey, data, writer, mode).await
    }

    pub(super) async fn write_value(
        &self,
        key: &str,
        request: &Request,
        history: &mut WriteHistory,
        budget: Option<&WriteBudget>,
    ) -> Result<SetOutcome, PortError> {
        let Request {
            subkey,
            data,
            writer,
            stop,
            ..
        } = request;
        let subkey = *subkey;
        if budget.is_some_and(|budget| !self.start_durable_attempt(key, subkey, budget)) {
            return Ok(SetOutcome::Unconfirmed);
        }
        let signer = self.signer(key, writer.as_ref());
        match history
            .confirm_timeout(self, key, subkey, data, signer.as_deref())
            .await
        {
            Ok(Some(outcome)) => return Ok(outcome),
            Ok(None) => {}
            Err(error) if error.kind == DhtErrorKind::Timeout && budget.is_some() => {}
            Err(_) => return Ok(SetOutcome::Unconfirmed),
        }
        let before = self.local_seq(key, subkey).await.map_err(|e| to_port(&e))?;
        // Only a subkey with a local copy is compared: veilid-core's get
        // with no local value goes to the network even without
        // `force_refresh` (0.5.8 `get_value.rs:159-171`), a full fanout online and
        // `TryAgain` offline.
        let identical = before.is_some()
            && self
                .is_local_copy(key, subkey, data, signer.as_deref())
                .await
                .map_err(|e| to_port(&e))?;
        let mut above: Option<u32> = None;
        for round in 0..=CONTESTED_ROUNDS {
            if stop.is_cancelled() {
                return Err(PortError::Closed);
            }
            if budget.is_some_and(|budget| {
                budget.expired() || (round > 0 && !self.start_durable_attempt(key, subkey, budget))
            }) {
                return Ok(SetOutcome::Unconfirmed);
            }
            let (write_key, payload, write_as, write_stop) =
                (key.to_owned(), data.clone(), writer.clone(), stop.clone());
            let result = self
                .run("dht set", move |backend| async move {
                    if write_stop.is_cancelled() {
                        return Err(DhtCallError::shutdown());
                    }
                    match above {
                        None => {
                            backend
                                .set(&write_key, subkey, payload, write_as.as_ref())
                                .await
                        }
                        Some(min) => {
                            backend
                                .set_above(&write_key, subkey, payload, write_as.as_ref(), min)
                                .await
                        }
                    }
                })
                .await;
            if !matches!(&result, Err(error) if error.kind == DhtErrorKind::Timeout) {
                history.forget_timeout(subkey);
            }
            return match result {
                // Veilid 0.5.8 returns the value the set settled on whenever it
                // differs from ours *or* some node holds a rival at its seq
                // (`set_value.rs:753-760`). Ours settling over a rival is not
                // one value for every reader: a get at that seq settles a split
                // by its own tally (`get_value.rs:49-88`), and a watcher holding
                // the rival sees no newer seq. Ours is written again above it
                // (`min_seqnum`, `set_value.rs:383-386`), so every reader moves
                // to it: a restored backup's write over its own earlier one is
                // a visible fork, never a silent one (D15, register S7d).
                Ok(Some(settled))
                    if signer.as_deref() == Some(settled.writer.as_str())
                        && settled.data == *data =>
                {
                    if round < CONTESTED_ROUNDS {
                        tracing::debug!(
                            key,
                            subkey,
                            seq = settled.seq,
                            "dht set: our value settled; the subkey is contested, writing above it"
                        );
                        above = Some(settled.seq.saturating_add(1));
                        continue;
                    }
                    tracing::warn!(
                        key,
                        subkey,
                        seq = settled.seq,
                        "dht set: our value is still contested after writing above it"
                    );
                    self.moved(key, subkey, before).await
                }
                Ok(Some(rival)) => Ok(SetOutcome::Superseded(rival)),
                // `None` is ours at consensus *or* a fanout that ended below
                // it: under `AllowOffline(false)` the offline handler bails
                // `TryAgain` before writing or queuing, and `set_value` turns
                // that into `Ok(None)` unless the write closes the subkey (stock
                // 0.5.8 `set_value.rs:731-738` →
                // `local_record_store_interface.rs:61-62`, then
                // `set_value.rs:306-308`). Only a landing writes the local copy
                // (`set_value.rs:741-746`), so the local seq tells them apart.
                // An identical value re-sent the stored bytes at their seq
                // (`set_value.rs:353-366`), so its seq cannot move either way:
                // the local copy is already ours, stored only by a landed write
                // or a network read (a missed write stores nothing), and it
                // stays `Unchanged`, never `Landed`.
                Ok(None) if identical && above.is_none() => Ok(SetOutcome::Unchanged),
                Ok(None) => self.landed_or_missed(key, subkey, before).await,
                Err(e) if e.kind == DhtErrorKind::Timeout => {
                    let seq = before.map_or(0, |seq| {
                        if identical {
                            seq
                        } else {
                            seq.saturating_add(1)
                        }
                    });
                    history.note_timeout(
                        subkey,
                        data,
                        signer.as_deref(),
                        seq.max(above.unwrap_or(0)),
                    );
                    if stop.is_cancelled() {
                        return Err(PortError::Closed);
                    }
                    if budget.is_some_and(WriteBudget::expired) {
                        return Ok(SetOutcome::Unconfirmed);
                    }
                    match history
                        .confirm_timeout(self, key, subkey, data, signer.as_deref())
                        .await
                    {
                        Ok(Some(outcome)) => Ok(outcome),
                        _ if budget.is_some_and(|budget| budget.scoped.is_some()) => {
                            Err(PortError::Timeout(e.to_string()))
                        }
                        _ if budget.is_some() => Ok(SetOutcome::Unconfirmed),
                        _ => Err(to_port(&e)),
                    }
                }
                Err(e) => set_failed(&e),
            };
        }
        self.moved(key, subkey, before).await
    }

    /// For a set Veilid answered `Ok(None)`: `Landed` when the local seq
    /// moved past `before` (a landing writes it, `set_value.rs:741-746`),
    /// else `Offline`, a fanout below consensus that stored nothing.
    async fn landed_or_missed(
        &self,
        key: &str,
        subkey: u32,
        before: Option<u32>,
    ) -> Result<SetOutcome, PortError> {
        let after = self.local_seq(key, subkey).await.map_err(|e| to_port(&e))?;
        Ok(if after.is_some() && after != before {
            SetOutcome::Landed
        } else {
            tracing::debug!(key, subkey, "dht set: the fanout ended below consensus");
            SetOutcome::Offline
        })
    }

    /// `Landed` when the local seq moved past `before`, else `Unchanged`.
    async fn moved(
        &self,
        key: &str,
        subkey: u32,
        before: Option<u32>,
    ) -> Result<SetOutcome, PortError> {
        let after = self.local_seq(key, subkey).await.map_err(|e| to_port(&e))?;
        Ok(if after.is_some() && after != before {
            SetOutcome::Landed
        } else {
            SetOutcome::Unchanged
        })
    }

    /// Re-open the leased record with its sticky writer, as
    /// [`OpenIntent::Hold`], so nothing is downgraded and the watch
    /// survives. A re-open is the only app-side trigger of Veilid's
    /// rehydration (the others are debug, the `TryAgain` retry and a
    /// transaction commit), and 0.5.8 queues one only when the open asks
    /// for it, the record was not created by this node this session, and
    /// the last rehydration of it finished at least 60 RPC timeouts (300 s)
    /// ago (`storage_manager/open_record.rs:62-81`, `mod.rs:178-198`,
    /// `tasks/rehydrate_records.rs:50-52`). The port's `rehydrate` then
    /// pulls what the network holds newer, whether or not one was queued.
    ///
    /// # Errors
    /// The lease is not held, or the open failed within the retry budget.
    pub(super) async fn reopen_with_writer(&self, id: LeaseId) -> Result<(), PortError> {
        let (key, _) = self.lookup(id)?;
        let writer = self.table.lock().writer(&key).cloned();
        let serial = self.key_lock(&key).lock_owned().await;
        self.run_retrying_with(
            "dht rehydrate open",
            move |backend| {
                let (k, w) = (key.clone(), writer.clone());
                async move { backend.open(&k, w.as_ref(), OpenIntent::Hold).await }
            },
            None,
            &crate::retry::ReadBudget {
                deadline: tokio::time::Instant::now() + crate::RETRY_BUDGET,
                serial: Some(std::sync::Arc::new(serial)),
            },
        )
        .await
        .map(drop)
        .map_err(|e| to_port(&e))
    }
}
