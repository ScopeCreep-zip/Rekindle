//! `VeilidDht`: the record pool's [`DhtBackend`] over one Veilid
//! `RoutingContext` (plan E2.B, seam design 2026-10-21). The only code that
//! makes Veilid DHT record calls (`cargo xtask check-veilid-dht-calls`).
//!
//! It installs the app's safety profile when creating or opening records.
//! Veilid selects a route per operation from that stored profile. Set
//! outcomes and write durability belong to the record pool.

use rekindle_records::port::{
    DhtBackend, DhtCallError, DhtErrorKind, OpenIntent, PortError, RecordDescriptor, RecordReport,
    RecordSchema, RecordValue, ReportScope, ValueChange, WriterKey,
};
use rekindle_secrets::record_writer::RecordWriterSecret;
use rekindle_types::config::{SafetyProfile, SequencingPreference, StabilityPreference};
use veilid_core::{
    AllowOffline, BareMemberId, DHTRecordDescriptor, DHTRecordReport, DHTReportScope, DHTSchema,
    DHTSchemaSMPLMember, KeyPair, OpenDHTRecordOptions, RecordKey, RoutingContext, SafetySelection,
    SafetySpec, Sequencing, SetDHTValueOptions, Stability, Timestamp, ValueData, ValueSeqNum,
    ValueSubkeyRangeSet, VeilidAPI, VeilidAPIError, VeilidValueChange, CRYPTO_KIND_VLD0,
};

/// The one mapping from a data class's profile to a Veilid safety
/// selection (V19). Always Safe, with the app’s effective pool depth.
pub fn safety_selection(profile: &SafetyProfile) -> SafetySelection {
    SafetySelection::Safe(SafetySpec {
        preferred_route: None,
        hop_count: usize::from(rekindle_types::config::SAFETY_ROUTE_HOP_COUNT),
        stability: match profile.stability {
            StabilityPreference::LowLatency => Stability::LowLatency,
            StabilityPreference::Reliable => Stability::Reliable,
        },
        sequencing: match profile.sequencing {
            SequencingPreference::NoPreference => Sequencing::PreferUnordered,
            SequencingPreference::PreferOrdered => Sequencing::PreferOrdered,
            SequencingPreference::EnsureOrdered => Sequencing::EnsureOrdered,
        },
    })
}

/// Construct a routing context for app traffic with explicit safety.
///
/// # Errors
/// The node is unavailable or refuses the safety selection.
pub fn app_routing_context(
    api: &VeilidAPI,
    profile: &SafetyProfile,
) -> Result<RoutingContext, PortError> {
    api.routing_context()
        .map_err(|e| PortError::Node(format!("routing context: {e}")))?
        .with_safety(safety_selection(profile))
        .map_err(|e| PortError::Routing(format!("safety: {e}")))
}

/// A Veilid error as the backend reports it: the same kind, Veilid's text.
#[must_use]
pub fn dht_error(e: &VeilidAPIError) -> DhtCallError {
    let kind = match e {
        VeilidAPIError::NotInitialized => DhtErrorKind::NotInitialized,
        VeilidAPIError::AlreadyInitialized => DhtErrorKind::AlreadyInitialized,
        VeilidAPIError::Timeout => DhtErrorKind::Timeout,
        VeilidAPIError::TryAgain { .. } => DhtErrorKind::TryAgain,
        VeilidAPIError::InvalidTarget { .. } => DhtErrorKind::InvalidTarget,
        VeilidAPIError::NoConnection { .. } => DhtErrorKind::NoConnection,
        VeilidAPIError::Shutdown => DhtErrorKind::Shutdown,
        VeilidAPIError::KeyNotFound { .. } => DhtErrorKind::KeyNotFound,
        VeilidAPIError::Internal { .. } => DhtErrorKind::Internal,
        VeilidAPIError::Unimplemented { .. } => DhtErrorKind::Unimplemented,
        VeilidAPIError::ParseError { .. } => DhtErrorKind::ParseError,
        VeilidAPIError::InvalidArgument { .. } => DhtErrorKind::InvalidArgument,
        VeilidAPIError::MissingArgument { .. } => DhtErrorKind::MissingArgument,
        VeilidAPIError::Generic { .. } => DhtErrorKind::Generic,
        VeilidAPIError::TransactionNotFound { .. } => DhtErrorKind::TransactionNotFound,
    };
    DhtCallError {
        kind,
        message: e.to_string(),
    }
}

/// The error from a DHT read, inspect or open.
#[must_use]
pub fn read_error(error: &VeilidAPIError) -> DhtCallError {
    if crate::ports::local_route_lost(error) {
        return DhtCallError {
            kind: DhtErrorKind::LocalRouteLost,
            message: error.to_string(),
        };
    }
    dht_error(error)
}

fn parse_error(message: String) -> DhtCallError {
    DhtCallError {
        kind: DhtErrorKind::ParseError,
        message,
    }
}

/// A keypair from its text.
///
/// # Errors
/// The text is not a keypair.
pub fn parse_keypair(text: &str) -> Result<KeyPair, PortError> {
    text.parse::<KeyPair>()
        .map_err(|_| PortError::KeyText("invalid record keypair".into()))
}

fn keypair(writer: &WriterKey) -> Result<KeyPair, DhtCallError> {
    parse_keypair(writer.keypair().expose()).map_err(|e| parse_error(e.to_string()))
}

fn record_key(key: &str) -> Result<RecordKey, DhtCallError> {
    crate::dht::parse_record_key(key).map_err(|e| parse_error(e.to_string()))
}

fn writer_key(keypair: &KeyPair) -> WriterKey {
    let public = keypair.key().to_string();
    let secret = RecordWriterSecret::from_parts(&public, &keypair.ref_bare_secret().bytes());
    WriterKey::new(public, secret)
}

/// The Veilid schema for `schema`.
///
/// # Errors
/// Veilid refuses it (no subkeys, or too many).
pub fn dht_schema(schema: &RecordSchema) -> Result<DHTSchema, PortError> {
    veilid_schema(schema).map_err(|e| PortError::Dht(e.message))
}

fn veilid_schema(schema: &RecordSchema) -> Result<DHTSchema, DhtCallError> {
    let built = match schema {
        RecordSchema::Dflt { owner_subkeys } => DHTSchema::dflt(*owner_subkeys),
        RecordSchema::Smpl {
            owner_subkeys,
            members,
        } => DHTSchema::smpl(
            *owner_subkeys,
            members
                .iter()
                .map(|m| DHTSchemaSMPLMember {
                    m_key: BareMemberId::new(&m.key),
                    m_cnt: m.subkeys,
                })
                .collect(),
        ),
    };
    built.map_err(|e| DhtCallError {
        message: format!("schema: {e}"),
        ..dht_error(&e)
    })
}

fn descriptor(descriptor: &DHTRecordDescriptor) -> RecordDescriptor {
    RecordDescriptor {
        key: descriptor.key().to_string(),
        // As Veilid builds it from the descriptor's owner and secret.
        owner: descriptor
            .owner_secret()
            .map(|secret| writer_key(&KeyPair::new_from_parts(descriptor.owner(), secret.value()))),
        owner_public: descriptor.owner().to_string(),
        subkey_count: u32::try_from(descriptor.schema().subkey_count()).unwrap_or(u32::MAX),
    }
}

fn scope(scope: ReportScope) -> DHTReportScope {
    match scope {
        ReportScope::Local => DHTReportScope::Local,
        ReportScope::SyncGet => DHTReportScope::SyncGet,
        ReportScope::UpdateGet => DHTReportScope::UpdateGet,
        ReportScope::SyncSet => DHTReportScope::SyncSet,
        ReportScope::UpdateSet => DHTReportScope::UpdateSet,
    }
}

fn range(subkeys: Option<&[u32]>) -> Option<ValueSubkeyRangeSet> {
    subkeys.map(|s| s.iter().copied().collect())
}

/// A Veilid inspect report as the port carries it.
#[must_use]
pub fn record_report(report: &DHTRecordReport) -> RecordReport {
    RecordReport {
        subkeys: report.subkeys().iter().collect(),
        local_seqs: report
            .local_seqs()
            .iter()
            .map(ValueSeqNum::to_option)
            .collect(),
        network_seqs: report
            .network_seqs()
            .iter()
            .map(ValueSeqNum::to_option)
            .collect(),
        offline_subkeys: report.offline_subkeys().iter().collect(),
    }
}

/// A Veilid value as the port carries it.
#[must_use]
pub fn record_value(value: &ValueData) -> RecordValue {
    RecordValue {
        seq: u32::from(value.seq()),
        data: value.data().to_vec(),
        writer: value.writer().to_string(),
    }
}

/// A Veilid value change as the port carries it.
#[must_use]
pub fn value_change(change: &VeilidValueChange) -> ValueChange {
    ValueChange {
        key: change.key.to_string(),
        subkeys: change.subkeys.iter().collect(),
        count: change.count,
        value: change.value.as_ref().map(record_value),
    }
}

/// The open options for `intent`. Hold asks a re-open of a stored record to
/// rehydrate, Check never does (plan VU decision 1); Veilid still skips a
/// record created this session or rehydrated within 300 s
/// (0.5.8 `open_record.rs:62-81`). Public for the contract tests
/// (`contract/veilid/`): Veilid's mock API ignores the option, so the
/// mapping is checked here, not through an open.
pub fn open_options(intent: OpenIntent) -> OpenDHTRecordOptions {
    OpenDHTRecordOptions {
        rehydrate: Some(intent.rehydrates()),
    }
}

/// The pool's DHT backend: one routing context, its safety selection pinned.
pub struct VeilidDht {
    rc: RoutingContext,
}

impl VeilidDht {
    /// Open and create records with the app safety profile, including for
    /// Veilid's record rehydration and background writes. Leave the route
    /// ID unset so the selector can reuse a matching pool route without
    /// waiting for a custom allocation and test.
    ///
    /// # Errors
    /// The routing context cannot take the safety selection.
    pub fn new(api: &VeilidAPI, profile: &SafetyProfile) -> Result<Self, PortError> {
        let rc = app_routing_context(api, profile)?;
        Ok(Self { rc })
    }
}

impl VeilidDht {
    /// A set, never offline, at a seq of at least `min_seq` when given.
    async fn write(
        &self,
        key: &str,
        subkey: u32,
        data: Vec<u8>,
        writer: Option<&WriterKey>,
        min_seq: Option<u32>,
    ) -> Result<Option<RecordValue>, DhtCallError> {
        let writer = writer.map(keypair).transpose()?;
        self.rc
            .set_dht_value(
                record_key(key)?,
                subkey,
                data,
                Some(SetDHTValueOptions {
                    writer,
                    allow_offline: Some(AllowOffline(false)),
                    min_seqnum: min_seq.map(ValueSeqNum::from),
                }),
            )
            .await
            .map(|v| v.as_ref().map(record_value))
            .map_err(|e| dht_error(&e))
    }
}

#[async_trait::async_trait]
impl DhtBackend for VeilidDht {
    fn parse_writer(&self, text: &str) -> Result<WriterKey, DhtCallError> {
        let parsed = parse_keypair(text).map_err(|e| match e {
            PortError::KeyText(m) => parse_error(m),
            other => parse_error(other.to_string()),
        })?;
        Ok(writer_key(&parsed))
    }

    fn check_key(&self, key: &str) -> Result<String, DhtCallError> {
        Ok(record_key(key)?.to_string())
    }

    async fn create(
        &self,
        schema: &RecordSchema,
        owner: Option<&WriterKey>,
    ) -> Result<RecordDescriptor, DhtCallError> {
        let schema = veilid_schema(schema)?;
        let owner = owner.map(keypair).transpose()?;
        self.rc
            .create_dht_record(CRYPTO_KIND_VLD0, schema, owner)
            .await
            .map(|d| descriptor(&d))
            .map_err(|e| dht_error(&e))
    }

    async fn open(
        &self,
        key: &str,
        writer: Option<&WriterKey>,
        intent: OpenIntent,
    ) -> Result<RecordDescriptor, DhtCallError> {
        let writer = writer.map(keypair).transpose()?;
        self.rc
            .open_dht_record(record_key(key)?, writer, Some(open_options(intent)))
            .await
            .map(|d| descriptor(&d))
            .map_err(|e| read_error(&e))
    }

    async fn close(&self, key: &str) -> Result<(), DhtCallError> {
        self.rc
            .close_dht_record(record_key(key)?)
            .await
            .map_err(|e| dht_error(&e))
    }

    async fn get(
        &self,
        key: &str,
        subkey: u32,
        force_refresh: bool,
    ) -> Result<Option<RecordValue>, DhtCallError> {
        self.rc
            .get_dht_value(record_key(key)?, subkey, force_refresh)
            .await
            .map(|v| v.as_ref().map(record_value))
            .map_err(|e| read_error(&e))
    }

    async fn get_newest(
        &self,
        key: &str,
        subkey: u32,
    ) -> Result<Option<RecordValue>, DhtCallError> {
        let key = record_key(key)?;
        let tx = self
            .rc
            .api()
            .transact_dht_records(vec![key.clone()], None)
            .await
            .map_err(|e| read_error(&e))?;
        let read = tx.get(key, subkey).await;
        // Read-only: nothing to commit (0.5.8 `dht_transaction.rs:169`).
        let rolled_back = tx.rollback().await;
        let value = read.map_err(|e| read_error(&e))?;
        rolled_back.map_err(|e| read_error(&e))?;
        Ok(value.as_ref().map(record_value))
    }

    async fn set(
        &self,
        key: &str,
        subkey: u32,
        data: Vec<u8>,
        writer: Option<&WriterKey>,
    ) -> Result<Option<RecordValue>, DhtCallError> {
        self.write(key, subkey, data, writer, None).await
    }

    async fn set_above(
        &self,
        key: &str,
        subkey: u32,
        data: Vec<u8>,
        writer: Option<&WriterKey>,
        min_seq: u32,
    ) -> Result<Option<RecordValue>, DhtCallError> {
        self.write(key, subkey, data, writer, Some(min_seq)).await
    }

    async fn inspect(
        &self,
        key: &str,
        subkeys: Option<&[u32]>,
        report_scope: ReportScope,
    ) -> Result<RecordReport, DhtCallError> {
        self.rc
            .inspect_dht_record(record_key(key)?, range(subkeys), scope(report_scope))
            .await
            .map(|r| record_report(&r))
            .map_err(|e| read_error(&e))
    }

    async fn watch(
        &self,
        key: &str,
        subkeys: Option<&[u32]>,
        expiration_us: Option<u64>,
        count: Option<u32>,
    ) -> Result<bool, DhtCallError> {
        self.rc
            .watch_dht_values(
                record_key(key)?,
                range(subkeys),
                expiration_us.map(Timestamp::new),
                count,
            )
            .await
            .map_err(|e| dht_error(&e))
    }

    async fn cancel_watch(&self, key: &str, subkeys: Option<&[u32]>) -> Result<bool, DhtCallError> {
        self.rc
            .cancel_dht_watch(record_key(key)?, range(subkeys))
            .await
            .map_err(|e| dht_error(&e))
    }
}

#[cfg(test)]
mod tests;
