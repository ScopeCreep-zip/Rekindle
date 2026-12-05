//! `VeilidDht`: the record pool's [`DhtBackend`] over one Veilid
//! `RoutingContext` (plan E2.B, seam design 2026-10-21). The only code that
//! makes Veilid DHT record calls (`cargo xtask check-veilid-dht-calls`).
//!
//! It converts types, binds writes to a session-owned safety route, and
//! leaves interpretation of set results and write durability to the pool.

use std::collections::HashMap;
use std::sync::Arc;

use parking_lot::Mutex;
use rekindle_records::port::{
    DhtBackend, DhtCallError, DhtErrorKind, OpenIntent, PortError, RecordDescriptor, RecordReport,
    RecordSchema, RecordValue, ReportScope, ValueChange, WriterKey,
};
use rekindle_secrets::record_writer::RecordWriterSecret;
use rekindle_types::config::{SafetyProfile, SequencingPreference, StabilityPreference};
use tokio::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};
use veilid_core::{
    AllowOffline, BareMemberId, DHTRecordDescriptor, DHTRecordReport, DHTReportScope, DHTSchema,
    DHTSchemaSMPLMember, KeyPair, OpenDHTRecordOptions, RecordKey, RouteId, RoutingContext,
    SafetySelection, SafetySpec, Sequencing, SetDHTValueOptions, Stability, Timestamp, ValueData,
    ValueSeqNum, ValueSubkeyRangeSet, VeilidAPI, VeilidAPIError, VeilidValueChange,
    CRYPTO_KIND_VLD0,
};

mod safety_route;
pub(crate) use safety_route::Deaths as DhtRouteDeaths;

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

fn preferred_routing_context(
    base: &RoutingContext,
    mut spec: SafetySpec,
    route: RouteId,
) -> Result<RoutingContext, VeilidAPIError> {
    spec.preferred_route = Some(route);
    base.clone().with_safety(SafetySelection::Safe(spec))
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

/// The pool's DHT backend, holding a base context and a preferred route for writes.
pub struct VeilidDht {
    rc: RoutingContext,
    safety_route: safety_route::SafetyRoute,
    bindings: Mutex<HashMap<RecordKey, OpenRecord>>,
}

type OpenRecord = Arc<RwLock<Option<RecordBinding>>>;

struct RecordBinding {
    default_writer: Option<WriterKey>,
    route: Option<RouteId>,
}

fn route_unavailable(message: &str) -> DhtCallError {
    tracing::debug!(reason = message, "DHT write route unavailable");
    DhtCallError {
        kind: DhtErrorKind::TryAgain,
        message: message.into(),
    }
}

impl VeilidDht {
    /// A backend with the app safety selection pinned from `profile`,
    /// including for Veilid's record rehydration and background writes.
    ///
    /// # Errors
    /// The routing context cannot take the safety selection.
    pub fn new(api: &VeilidAPI, profile: &SafetyProfile) -> Result<Self, PortError> {
        let rc = app_routing_context(api, profile)?;
        Ok(Self {
            safety_route: safety_route::SafetyRoute::new(rc.clone()),
            rc,
            bindings: Mutex::default(),
        })
    }

    pub(crate) fn subscribe_to_route_deaths(&self, deaths: &DhtRouteDeaths) {
        deaths.subscribe(&self.safety_route);
    }

    /// The tested route currently preferred for DHT writes, if allocated.
    #[must_use]
    pub fn preferred_write_route(&self) -> Option<RouteId> {
        self.safety_route.id()
    }

    /// Forward local route deaths when constructing a backend outside of
    /// [`crate::ports::VeilidPorts`], which subscribes automatically.
    pub fn on_dead_routes(&self, dead: &[RouteId]) {
        self.safety_route.on_dead(dead);
    }

    fn binding(&self, key: &RecordKey) -> Option<OpenRecord> {
        self.bindings.lock().get(key).cloned()
    }

    fn remember(&self, key: RecordKey, default_writer: Option<WriterKey>, route: Option<RouteId>) {
        self.bindings.lock().insert(
            key,
            Arc::new(RwLock::new(Some(RecordBinding {
                default_writer,
                route,
            }))),
        );
    }
}

fn record_not_open(key: &RecordKey) -> DhtCallError {
    dht_error(&VeilidAPIError::invalid_argument(
        "record not open",
        "record_key",
        key.opaque(),
    ))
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
        let key = record_key(key)?;
        let options = SetDHTValueOptions {
            writer: writer.map(keypair).transpose()?,
            allow_offline: Some(AllowOffline(false)),
            min_seqnum: min_seq.map(ValueSeqNum::from),
        };
        let binding = self.binding(&key).ok_or_else(|| record_not_open(&key))?;
        // Reads of the binding run concurrently. A reopen or close must
        // wait until Veilid has finished using this record's settings.
        let _bound = self.bind_write_route(&key, &binding).await?;
        self.set_on_open_record(key, subkey, data, options).await
    }

    /// Stock set reads safety from the opened record, not the context on
    /// which set is called. Reopen locally with the original default writer
    /// when the route changes. Reopen preserves watches.
    async fn bind_write_route<'a>(
        &self,
        key: &RecordKey,
        record: &'a RwLock<Option<RecordBinding>>,
    ) -> Result<RwLockReadGuard<'a, Option<RecordBinding>>, DhtCallError> {
        let (route, context) = self.safety_route.context().await?;
        let bound = record.read().await;
        let current = bound
            .as_ref()
            .ok_or_else(|| record_not_open(key))?
            .route
            .as_ref();
        if current == Some(&route) && self.safety_route.is_current(&route) {
            return Ok(bound);
        }
        drop(bound);
        let mut bound = record.write().await;
        if !self.safety_route.is_current(&route) {
            return Err(route_unavailable("DHT safety route died before binding"));
        }
        let binding = bound.as_mut().ok_or_else(|| record_not_open(key))?;
        if binding.route.as_ref() != Some(&route) {
            let writer = binding.default_writer.as_ref().map(keypair).transpose()?;
            let _ = context
                .open_dht_record(key.clone(), writer, Some(open_options(OpenIntent::Check)))
                .await
                .map_err(|e| dht_error(&e))?;
            binding.route = Some(route.clone());
            if !self.safety_route.is_current(&route) {
                return Err(route_unavailable("DHT safety route died during binding"));
            }
        }
        Ok(RwLockWriteGuard::downgrade(bound))
    }

    async fn open_record(
        &self,
        key: RecordKey,
        writer: Option<KeyPair>,
        intent: OpenIntent,
    ) -> Result<(RecordDescriptor, Option<RouteId>), DhtCallError> {
        let preferred = self.safety_route.current();
        let context = preferred.as_ref().map_or(&self.rc, |(_, context)| context);
        let opened = context
            .open_dht_record(key, writer, Some(open_options(intent)))
            .await
            .map_err(|error| dht_error(&error))?;
        Ok((descriptor(&opened), preferred.map(|(id, _)| id)))
    }

    async fn set_on_open_record(
        &self,
        key: RecordKey,
        subkey: u32,
        data: Vec<u8>,
        options: SetDHTValueOptions,
    ) -> Result<Option<RecordValue>, DhtCallError> {
        self.rc
            .set_dht_value(key.clone(), subkey, data, Some(options))
            .await
            .map(|v| v.as_ref().map(record_value))
            .map_err(|error| {
                let error_kind = dht_error(&error);
                if matches!(error, VeilidAPIError::TryAgain { .. }) {
                    tracing::debug!(record = %key, subkey, ?error, "Veilid DHT set asked to retry");
                } else {
                    tracing::debug!(record = %key, subkey, kind = ?error_kind.kind, "Veilid DHT set failed");
                }
                error_kind
            })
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
        let preferred = self.safety_route.current();
        let context = preferred.as_ref().map_or(&self.rc, |(_, context)| context);
        let opened = context
            .create_dht_record(CRYPTO_KIND_VLD0, schema, owner)
            .await
            .map_err(|e| dht_error(&e))?;
        let key = opened.key();
        let opened = descriptor(&opened);
        self.remember(key, opened.owner.clone(), preferred.map(|(id, _)| id));
        Ok(opened)
    }

    async fn open(
        &self,
        key: &str,
        writer: Option<&WriterKey>,
        intent: OpenIntent,
    ) -> Result<RecordDescriptor, DhtCallError> {
        let key = record_key(key)?;
        let default_writer = writer.cloned();
        let writer = writer.map(keypair).transpose()?;
        if let Some(binding) = self.binding(&key) {
            // Already local. Serialize changes to the writer and safety
            // selection with the local reopen a write may need.
            let mut binding = binding.write().await;
            let (opened, route) = self.open_record(key, writer, intent).await?;
            *binding = Some(RecordBinding {
                default_writer,
                route,
            });
            return Ok(opened);
        }
        // A first open can go to the network. The record pool serializes
        // its open/close lifecycle without blocking opens of other keys.
        let (opened, route) = self.open_record(key.clone(), writer, intent).await?;
        self.remember(key, default_writer, route);
        Ok(opened)
    }

    async fn close(&self, key: &str) -> Result<(), DhtCallError> {
        let key = record_key(key)?;
        let binding = self.binding(&key);
        let mut binding = match &binding {
            Some(binding) => Some(binding.write().await),
            None => None,
        };
        self.rc
            .close_dht_record(key.clone())
            .await
            .map_err(|e| dht_error(&e))?;
        if let Some(binding) = &mut binding {
            **binding = None;
        }
        self.bindings.lock().remove(&key);
        Ok(())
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
            .map_err(|e| dht_error(&e))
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
            .map_err(|e| dht_error(&e))?;
        let read = tx.get(key, subkey).await;
        // Read-only: nothing to commit (0.5.8 `dht_transaction.rs:169`).
        let rolled_back = tx.rollback().await;
        let value = read.map_err(|e| dht_error(&e))?;
        rolled_back.map_err(|e| dht_error(&e))?;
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
            .map_err(|e| dht_error(&e))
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
