//! The record port our chain writes go through (decision 67 item 2,
//! defect 53): each write to one conversation's chain takes that
//! conversation's [`ParticipantGate`], reads under it that the conversation
//! goes on with this very record, writes once, and releases. An ending
//! (removal, block, cancel, expiry, re-key, leave) commits under the same
//! gate, so it waits for at most the one write in flight, and every write
//! after it is refused. Reads pass through ungated.
//!
//! Every write of a chain goes through it: a sealed page, a `HEAD`, a
//! retirement mark, the empty `HEAD` a record is published with. So do the
//! steps before a write: a page's creation and a writable open (finding 1
//! of the fourth #113 review), so nothing is made or opened to write after
//! an ending. A page a refused `HEAD` never names is never read (readers
//! start from `HEAD`). Read-only opens pass through.

use std::sync::Arc;

use rekindle_records::lease::LeaseId;
use rekindle_records::port::{
    OpenIntent, PortError, RecordPort, RecordReport, RecordSchema, RecordValue, ReportScope,
    SetOutcome, Settled, UnsentWrite, ValueChange, ValueChangeReport,
};

use super::error::FriendError;
use super::host::FriendHost;
use super::{state, ParticipantGate};

/// Whose chain a write is to.
#[derive(Debug, Clone)]
pub enum WrittenChain {
    /// Our dm chain to this peer (64 hex).
    Peer(String),
    /// Our chain in this group (32 hex).
    Group(String),
}

impl WrittenChain {
    /// The key of its gate.
    #[must_use]
    pub fn gate_key(&self) -> &str {
        match self {
            Self::Peer(key) | Self::Group(key) => key,
        }
    }
}

/// The records pool, its writes gated to `chain`'s record `record_key`.
///
/// # Errors
/// The node or its pool is not up.
pub(crate) fn gated(
    host: &dyn FriendHost,
    chain: WrittenChain,
    record_key: &str,
) -> Result<Arc<dyn RecordPort>, FriendError> {
    Ok(Arc::new(GatedPort {
        host: host.owned(),
        inner: super::inbox::records(host)?,
        chain,
        record_key: record_key.to_string(),
    }))
}

/// Whether `chain`'s record `record_key` may still be written: for a peer,
/// a sent request or an accepted friend, not blocked, whose stored record
/// is this one; for a group, one we hold whose saved chain is this one.
/// Read with the chain's gate held by the caller.
///
/// # Errors
/// The read failed.
pub(super) async fn goes_on(
    host: &dyn FriendHost,
    chain: &WrittenChain,
    record_key: &str,
) -> Result<bool, FriendError> {
    match chain {
        WrittenChain::Peer(peer) => {
            let (owner, peer, key) = (state::owner(host)?, peer.clone(), record_key.to_string());
            state::db_call!(host, "read friendship", move |conn| {
                rekindle_db::repo::friends::writes_participant_record(conn, &owner, &peer, &key)
            })
            .await
        }
        WrittenChain::Group(group_id) => {
            let id = crate::operations::group_dm::parse_group_id(group_id)?;
            let held = host
                .group_dm()?
                .group(&id)
                .await
                .map_err(|e| crate::operations::group_dm::friend_error(&e))?
                .is_some();
            Ok(held
                && host
                    .held_group_chain_writer(group_id)
                    .await?
                    .is_some_and(|ours| ours.record_key == record_key))
        }
    }
}

struct GatedPort {
    host: Arc<dyn FriendHost>,
    inner: Arc<dyn RecordPort>,
    chain: WrittenChain,
    record_key: String,
}

impl GatedPort {
    /// The gate, held, once the conversation is read to go on.
    async fn hold(&self) -> Result<ParticipantGate, PortError> {
        let host = self.host.as_ref();
        let gate = ParticipantGate::lock(host, self.chain.gate_key()).await;
        match goes_on(host, &self.chain, &self.record_key).await {
            Ok(true) => Ok(gate),
            Ok(false) => Err(PortError::NotWritable(
                "the chain's conversation ended".into(),
            )),
            Err(e) => Err(PortError::NotWritable(format!(
                "the chain's conversation could not be read: {e}"
            ))),
        }
    }
}

#[async_trait::async_trait]
impl RecordPort for GatedPort {
    async fn acquire(
        &self,
        key: &str,
        writer: Option<&str>,
        intent: OpenIntent,
    ) -> Result<LeaseId, PortError> {
        if writer.is_none() {
            return self.inner.acquire(key, None, intent).await;
        }
        let _gate = self.hold().await?;
        self.inner.acquire(key, writer, intent).await
    }

    async fn create(
        &self,
        schema: &RecordSchema,
        owner: Option<&str>,
    ) -> Result<(LeaseId, String, zeroize::Zeroizing<String>), PortError> {
        let _gate = self.hold().await?;
        self.inner.create(schema, owner).await
    }

    fn key_of(&self, lease: LeaseId) -> Option<String> {
        self.inner.key_of(lease)
    }

    fn owner_of(&self, lease: LeaseId) -> Result<String, PortError> {
        self.inner.owner_of(lease)
    }

    async fn release(&self, lease: LeaseId) {
        self.inner.release(lease).await;
    }

    async fn get(
        &self,
        lease: LeaseId,
        subkey: u32,
        force_refresh: bool,
    ) -> Result<Option<RecordValue>, PortError> {
        self.inner.get(lease, subkey, force_refresh).await
    }

    async fn set(
        &self,
        lease: LeaseId,
        subkey: u32,
        data: Vec<u8>,
        writer: Option<&str>,
    ) -> Result<SetOutcome, PortError> {
        let _gate = self.hold().await?;
        self.inner.set(lease, subkey, data, writer).await
    }

    async fn set_durable(
        &self,
        lease: LeaseId,
        subkey: u32,
        data: Vec<u8>,
        writer: Option<&str>,
    ) -> Result<SetOutcome, PortError> {
        let _gate = self.hold().await?;
        self.inner.set_durable(lease, subkey, data, writer).await
    }

    async fn set_and_wait(
        &self,
        lease: LeaseId,
        subkey: u32,
        data: Vec<u8>,
        writer: Option<&str>,
        republish: bool,
    ) -> Result<SetOutcome, PortError> {
        let _gate = self.hold().await?;
        self.inner
            .set_and_wait(lease, subkey, data, writer, republish)
            .await
    }

    async fn set_republished(
        &self,
        lease: LeaseId,
        subkey: u32,
        data: Vec<u8>,
        writer: Option<&str>,
    ) -> Result<SetOutcome, PortError> {
        let _gate = self.hold().await?;
        self.inner
            .set_republished(lease, subkey, data, writer)
            .await
    }

    fn cancel_republish(&self, record: &str, subkeys: &[u32]) {
        self.inner.cancel_republish(record, subkeys);
    }

    async fn inspect(
        &self,
        lease: LeaseId,
        subkeys: Option<&[u32]>,
        scope: ReportScope,
    ) -> Result<RecordReport, PortError> {
        self.inner.inspect(lease, subkeys, scope).await
    }

    async fn read_changed(
        &self,
        lease: LeaseId,
        subkeys: &[u32],
    ) -> Result<Vec<(u32, RecordValue)>, PortError> {
        self.inner.read_changed(lease, subkeys).await
    }

    async fn refetch_hinted(
        &self,
        lease: LeaseId,
        subkey: u32,
        claimed: u64,
    ) -> Result<Option<RecordValue>, PortError> {
        self.inner.refetch_hinted(lease, subkey, claimed).await
    }

    async fn read_hinted(
        &self,
        lease: LeaseId,
        subkeys: &[u32],
    ) -> Result<Vec<(u32, RecordValue)>, PortError> {
        self.inner.read_hinted(lease, subkeys).await
    }

    async fn read_newest(
        &self,
        lease: LeaseId,
        subkey: u32,
    ) -> Result<Option<RecordValue>, PortError> {
        self.inner.read_newest(lease, subkey).await
    }

    async fn watch(&self, lease: LeaseId, subkeys: &[u32]) -> Result<(), PortError> {
        self.inner.watch(lease, subkeys).await
    }

    async fn watch_all(&self, lease: LeaseId) -> Result<(), PortError> {
        self.inner.watch_all(lease).await
    }

    fn subkey_cap(&self, lease: LeaseId) -> Result<usize, PortError> {
        self.inner.subkey_cap(lease)
    }

    fn mark_immutable(&self, lease: LeaseId) -> Result<(), PortError> {
        self.inner.mark_immutable(lease)
    }

    async fn rehydrate(&self, lease: LeaseId) -> Result<(), PortError> {
        self.inner.rehydrate(lease).await
    }

    fn on_value_change(&self, change: &ValueChange) -> ValueChangeReport {
        self.inner.on_value_change(change)
    }

    fn settled(&self) -> tokio::sync::broadcast::Receiver<Settled> {
        self.inner.settled()
    }

    fn held_writes(&self) -> Vec<(String, u32)> {
        self.inner.held_writes()
    }

    fn take_held(&self) -> Vec<UnsentWrite> {
        self.inner.take_held()
    }

    fn restore_held(&self, writes: Vec<UnsentWrite>) {
        self.inner.restore_held(writes);
    }

    fn drain(&self) {
        self.inner.drain();
    }

    fn admit_teardown(&self) {
        self.inner.admit_teardown();
    }

    fn end(&self) -> usize {
        self.inner.end()
    }
}
