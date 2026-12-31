//! Exhaustive error taxonomy for all transport operations.
//!
//! Every variant is specific, actionable, and carries enough context to
//! diagnose without a debugger. No `String`-only catch-all variants.

use thiserror::Error;

/// Transport-layer error covering every failure mode across node lifecycle,
/// routing, send/receive, DHT, crypto, and gossip operations.
#[derive(Debug, Error)]
pub enum TransportError {
    // ── Node lifecycle ───────────────────────────────────────────────
    /// The transport node has not been started yet.
    #[error("transport node not started")]
    NotStarted,

    /// Attempted to start a node that is already running.
    #[error("transport node already started")]
    AlreadyStarted,

    /// Failed to attach to the Veilid network.
    #[error("attach failed: {reason}")]
    AttachFailed { reason: String },

    /// The network was started by someone else, who alone attaches and
    /// detaches it.
    #[error("this node's network is another program's to attach and detach")]
    NetworkNotOwned,

    /// The node refused to leave the network.
    #[error("detach failed: {reason}")]
    DetachFailed { reason: String },

    /// Failed to shut down the transport node gracefully.
    #[error("shutdown failed: {reason}")]
    ShutdownFailed { reason: String },

    /// The network is not yet ready for operations (public_internet_ready = false).
    #[error("network not ready")]
    NetworkNotReady,

    // ── Routing ──────────────────────────────────────────────────────
    /// No route available for the target peer.
    #[error("no route for peer {peer}")]
    NoRoute { peer: String },

    /// Failed to import a remote peer's private route blob.
    #[error("route import failed for {peer}: {reason}")]
    RouteImportFailed { peer: String, reason: String },

    /// The route for this peer has expired or been reported dead.
    #[error("route expired for peer {peer}")]
    RouteExpired { peer: String },

    /// Circuit breaker is open — too many consecutive failures for this peer.
    #[error("circuit open for peer {peer} (failures: {failures}, cooldown remaining)")]
    CircuitOpen { peer: String, failures: u32 },

    /// Failed to allocate a private route for receiving messages.
    #[error("route allocation failed: {reason}")]
    RouteAllocationFailed { reason: String },

    // ── Send ─────────────────────────────────────────────────────────
    /// The serialized payload exceeds the Veilid maximum (32,764 bytes with frame header).
    #[error("payload too large: {size} bytes (max {max})")]
    PayloadTooLarge { size: usize, max: usize },

    /// The underlying Veilid send operation failed.
    #[error("send to {target} failed: {reason}")]
    SendFailed { target: String, reason: String },

    /// The target route has no connection or is invalid: the route port
    /// forgets it, and the next send imports the peer's current blob.
    #[error("route to {target} unusable: {reason}")]
    RouteUnusable { target: String, reason: String },

    /// An `app_call` to the target timed out waiting for its answer
    /// (`PortError::Timeout`): the outcome is unknown, and a call into a
    /// route its owner released ends this way (Veilid 0.5.8 never tells
    /// an importer of the release).
    #[error("call to {target} timed out: {reason}")]
    Timeout { target: String, reason: String },

    // ── Receive ──────────────────────────────────────────────────────
    /// The inbound frame header is invalid (too short, corrupt).
    #[error("invalid frame: {reason}")]
    InvalidFrame { reason: String },

    /// The frame version byte is not recognized by this build.
    #[error("unknown protocol version {version}")]
    UnknownVersion { version: u8 },

    /// The frame type ID is not recognized by this build.
    #[error("unknown frame type 0x{type_id:02x}")]
    UnknownType { type_id: u8 },

    /// Ed25519 signature verification failed on an inbound message.
    #[error("signature verification failed for sender {sender}")]
    SignatureVerificationFailed { sender: String },

    /// Decryption of an inbound payload failed (wrong key, corrupt data).
    #[error("decryption failed: {reason}")]
    DecryptionFailed { reason: String },

    /// Deserialization of a typed payload failed after successful decryption.
    #[error("deserialization failed for type 0x{type_id:02x}: {reason}")]
    DeserializationFailed { type_id: u8, reason: String },

    /// Duplicate message detected by the dedup cache.
    #[error("duplicate message (dedup key: {dedup_key})")]
    DuplicateMessage { dedup_key: String },

    // ── DHT ──────────────────────────────────────────────────────────
    /// Attempted an operation on a DHT record that is not open.
    #[error("DHT record not open: {key}")]
    RecordNotOpen { key: String },

    /// Failed to create a new DHT record.
    #[error("DHT record creation failed: {reason}")]
    RecordCreateFailed { reason: String },

    /// The data being written to a subkey exceeds ValueData::MAX_LEN (32,768).
    #[error("subkey {subkey} data too large: {size} bytes (max {max})")]
    SubkeyTooLarge {
        subkey: u32,
        size: usize,
        max: usize,
    },

    /// A write was rejected because the network has a newer sequence number.
    #[error("stale write on subkey {subkey}: local seq {local_seq}, network seq {network_seq}")]
    StaleWrite {
        subkey: u32,
        local_seq: u32,
        network_seq: u32,
    },

    /// A generic DHT operation failed.
    #[error("DHT error: {reason}")]
    DhtError { reason: String },

    // ── Crypto ────────────────────────────────────────────────────────
    /// No MEK available for encrypting/decrypting a channel message.
    #[error("no MEK for {community_id}/{channel_id}")]
    NoMekForChannel {
        community_id: String,
        channel_id: String,
    },

    /// The MEK generation on a received message does not match any cached generation.
    #[error("MEK generation mismatch: expected {expected}, got {got}")]
    MekGenerationMismatch { expected: u64, got: u64 },

    /// No Signal Protocol session exists for the target peer.
    #[error("no Signal session for peer {peer}")]
    SignalSessionNotFound { peer: String },

    /// MEK unwrap (ECDH + AES-GCM decryption) failed.
    #[error("MEK unwrap failed: {reason}")]
    MekUnwrapFailed { reason: String },

    /// Encryption failed.
    #[error("encryption failed: {reason}")]
    EncryptionFailed { reason: String },

    /// A Signal Protocol operation in the shared crypto core failed —
    /// PQXDH handshake, Double Ratchet step, or key-store access
    /// (`rekindle_crypto::signal`). The reason carries the core's own
    /// typed message (e.g. "invalid key material: …").
    #[error("signal protocol error: {reason}")]
    SignalProtocol { reason: String },

    // ── Serialization ────────────────────────────────────────────────
    /// Serialization of an outbound payload failed.
    #[error("serialization failed: {reason}")]
    SerializationFailed { reason: String },

    /// A value exceeds the serializer's representable range.
    #[error("too large to encode: {0}")]
    TooLargeToEncode(usize),

    // ── Operations (high-level orchestrators) ─────────────────────────
    /// Community creation failed.
    #[error("community creation failed: {reason}")]
    CommunityCreationFailed { reason: String },

    /// MEK not available for the requested channel and generation.
    #[error("MEK generation {generation} not cached for {community}/{channel}")]
    MekNotCached {
        community: String,
        channel: String,
        generation: u64,
    },

    /// Friend request could not be delivered.
    #[error("friend request to {target} failed: {reason}")]
    FriendRequestFailed { target: String, reason: String },

    /// Friend-accept notification could not be delivered to the
    /// requester's inbox — they will not learn they were accepted.
    #[error("friend accept notification to {requester} failed: {reason}")]
    FriendAcceptFailed { requester: String, reason: String },

    /// Friend-reject notification could not be delivered to the
    /// requester's inbox — they will keep re-sending the request.
    #[error("friend reject notification to {requester} failed: {reason}")]
    FriendRejectFailed { requester: String, reason: String },

    /// Voice session could not be established.
    #[error("voice join failed for {channel}: {reason}")]
    VoiceJoinFailed { channel: String, reason: String },

    // ── Internal ─────────────────────────────────────────────────────
    /// An internal invariant was violated. Should never happen in production.
    #[error("internal error: {0}")]
    Internal(String),
}

/// Boundary conversion for the shared Signal core: the storage traits
/// and Double Ratchet live in `rekindle-crypto` (one implementation for
/// every track), and this crate's `?` operator converts their
/// `CryptoError` here. Each variant maps to its specific transport
/// counterpart — never a blanket stringify into `Internal`, which is
/// reserved for genuine invariant violations.
/// The seven primitive crypto failures Tier 1 owns.
///
/// Needed directly because the canonical `MediaEncryptionKey` lives in
/// `rekindle-secrets` and returns this type — so `mek.encrypt(..)?`
/// inside this crate converts through here rather than through the
/// `rekindle-crypto` wrapper.
impl TransportError {
    /// What failed, by kind and without the error's text, for a trace: the
    /// text of a send or call failure names its route target.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Timeout { .. } => "timed out",
            Self::RouteUnusable { .. } => "route unusable",
            Self::RouteImportFailed { .. } => "route import failed",
            Self::NetworkNotReady | Self::NotStarted => "network not ready",
            _ => "transport failure",
        }
    }
}

impl From<rekindle_crypto::error::CoreCryptoError> for TransportError {
    fn from(e: rekindle_crypto::error::CoreCryptoError) -> Self {
        use rekindle_crypto::error::CoreCryptoError as Core;
        match e {
            Core::Encryption(reason) => Self::EncryptionFailed { reason },
            Core::Decryption(reason) => Self::DecryptionFailed { reason },
            // Key-material and key-store failures. The Display already
            // prefixes its own kind ("invalid key material: …").
            // Enumerated rather than caught by `_` so a new Tier 1
            // variant fails to compile here and gets a deliberate
            // answer instead of a silent stringify.
            other @ (Core::KeyGeneration(_)
            | Core::Signing(_)
            | Core::Verification(_)
            | Core::InvalidKey(_)
            | Core::Storage(_)) => Self::SignalProtocol {
                reason: other.to_string(),
            },
        }
    }
}

impl From<rekindle_crypto::error::CryptoError> for TransportError {
    fn from(e: rekindle_crypto::error::CryptoError) -> Self {
        use rekindle_crypto::error::CryptoError as C;
        match e {
            // Delegate the primitives rather than restating them — the
            // two impls used to carry the same seven-arm mapping.
            C::Core(core) => core.into(),
            C::NoSession(peer) => Self::SignalSessionNotFound { peer },
            other @ (C::SessionError(_)
            | C::VaultLocked
            | C::WrongPassphrase
            | C::IdentityAddressMismatch { .. }
            | C::StalePrekeys { .. }
            | C::DuplicateMessage) => Self::SignalProtocol {
                reason: other.to_string(),
            },
        }
    }
}

/// Converts `rekindle-protocol` failures into their transport
/// counterparts.
///
/// The transport calls `rekindle-protocol`'s record and profile helpers
/// (the record pool, profile reads), so this crate's `?` operator needs to
/// lift `ProtocolError`. As with `CryptoError` above,
/// each variant maps to its specific counterpart — `Internal` is
/// reserved for genuine invariant violations, not used as a dumping
/// ground.
impl From<rekindle_protocol::error::ProtocolError> for TransportError {
    fn from(e: rekindle_protocol::error::ProtocolError) -> Self {
        use rekindle_protocol::error::ProtocolError as P;
        match e {
            P::DhtError(reason) => Self::DhtError { reason },
            P::DhtRecordUnreachable(key) => Self::RecordNotOpen { key },
            P::Serialization(reason) => Self::SerializationFailed { reason },
            P::TooLargeToEncode(len) => Self::TooLargeToEncode(len),
            P::Deserialization(reason) => Self::DeserializationFailed {
                // The protocol layer reports failures on already-framed
                // bytes, so there is no payload type tag to carry.
                type_id: 0,
                reason,
            },
            // The transport uses one startup error for initialization,
            // recovery, and attach failures.
            P::AttachFailed(reason) | P::NodeStartup(reason) => Self::AttachFailed { reason },
            error @ P::OwnRouteRecovery(_) => Self::AttachFailed {
                reason: error.to_string(),
            },
            // Not started, or the pool's session ended (logout or lock).
            P::NodeNotInitialized | P::PoolClosed => Self::NotStarted,
            P::PeerNotFound(peer) => Self::NoRoute { peer },
            P::CryptoError(reason) => Self::DecryptionFailed { reason },
            P::Verification(sender) => Self::SignatureVerificationFailed { sender },
            P::UnknownVariant(reason) => Self::InvalidFrame { reason },
            P::SendFailed(reason) => Self::SendFailed {
                target: "<protocol>".into(),
                reason,
            },
            P::RouteUnusable(reason) => Self::RouteUnusable {
                target: "<protocol>".into(),
                reason,
            },
            // Routing, receive and network failures share no narrower
            // transport variant; their Display already names the kind.
            other @ (P::RoutingError(_)
            | P::ReceiveFailed(_)
            | P::Network(_)
            | P::NotStored { .. }
            | P::NotWritable(_)) => Self::DhtError {
                reason: other.to_string(),
            },
            P::Internal(reason) => Self::Internal(reason),
            P::SubkeyTooLarge { subkey, len, cap } => Self::SubkeyTooLarge {
                subkey,
                size: len,
                max: cap,
            },
            P::MessageTooLarge { len, max } => Self::PayloadTooLarge { size: len, max },
            P::LeaseNotHeld(lease) => Self::RecordNotOpen {
                key: format!("<lease {lease}>"),
            },
        }
    }
}

/// Converts the record, route and message ports' failures (plan C9.1) into
/// their transport counterparts, each to its specific variant.
impl From<rekindle_records::port::PortError> for TransportError {
    fn from(e: rekindle_records::port::PortError) -> Self {
        use rekindle_records::port::PortError as P;
        match e {
            P::Dht(reason)
            | P::NotStored {
                outcome: reason, ..
            } => Self::DhtError { reason },
            P::NotWritable(key) => Self::DhtError {
                reason: format!("record {key} is not held writable"),
            },
            P::Unreachable(key) => Self::RecordNotOpen { key },
            P::LeaseNotHeld(lease) => Self::RecordNotOpen {
                key: format!("<lease {lease}>"),
            },
            P::Routing(reason) => Self::RouteImportFailed {
                peer: "<port>".into(),
                reason,
            },
            P::Send(reason) | P::LocalRouteLost(reason) => Self::SendFailed {
                target: "<port>".into(),
                reason,
            },
            P::RouteUnusable(reason) => Self::RouteUnusable {
                target: "<port>".into(),
                reason,
            },
            P::Timeout(reason) => Self::Timeout {
                target: "<port>".into(),
                reason,
            },
            P::MessageTooLarge { len, max } => Self::PayloadTooLarge { size: len, max },
            P::SubkeyTooLarge { subkey, len, cap } => Self::SubkeyTooLarge {
                subkey,
                size: len,
                max: cap,
            },
            P::Closed => Self::NotStarted,
            P::KeyText(reason) => Self::DhtError {
                reason: format!("bad key text: {reason}"),
            },
            P::Node(reason) => Self::AttachFailed { reason },
            P::Codec(reason) => Self::DeserializationFailed { type_id: 0, reason },
            P::TooLargeToEncode(len) => Self::TooLargeToEncode(len),
            P::Crypto(reason) => Self::SignalProtocol { reason },
        }
    }
}

/// Convenience alias used throughout this crate.
pub type Result<T> = std::result::Result<T, TransportError>;
