//! IPC message envelope.
//!
//! The `Message<T>` type wraps any payload with routing metadata, security
//! classification, and agent identity. The bus server stamps `verified_sender_name`
//! after Noise handshake verification — clients can never forge this field.
//!
//! [RC-16] `Debug` impl redacts payload for messages that may contain secrets.

use std::fmt;
use std::sync::Arc;
use std::time::Instant;

use parking_lot::Mutex;
use rekindle_types::epoch::Epoch;
use rekindle_utils::Clock;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Current wire format version. Increment on any field change.
///
/// Postcard encoding is positional, so a field change makes old and new
/// frames mutually unreadable. The bus server drops a frame whose
/// `wire_version` is not this one; the Noise prologue
/// (`REKINDLE-IPC-v5`) already refuses a mismatched peer at handshake.
pub const WIRE_VERSION: u8 = 5;

/// This build's protocol id (`build.rs`: a hash of the sources that shape a
/// frame). Both ends send it in the Noise handshake and refuse a peer whose
/// id differs (plan D3.2), with [`crate::error::IpcError::BuildMismatch`].
pub const BUILD_ID: &str = env!("REKINDLE_IPC_BUILD_ID");

/// Security level classification for IPC messages.
///
/// Ordered by privilege: higher discriminant = more privileged.
/// Sender's clearance must be ≥ message's level. [RC-6]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum SecurityLevel {
    /// Ephemeral CLI clients, unregistered keys.
    Open = 0,
    /// Human frontends after passphrase unlock.
    Authenticated = 1,
    /// Registered agents within capability scope.
    Agent = 2,
    /// Trusted system daemons, relay bridges.
    Internal = 3,
    /// Multi-factor ceremony, time-limited TTL.
    Admin = 4,
}

/// Agent type classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AgentType {
    /// Human user operating CLI, TUI, or Tauri.
    Human,
    /// Autonomous AI/LLM agent.
    AiLlm,
    /// Scheduled automation bot.
    Bot,
    /// Content filter (automod, spam, NSFW).
    Filter,
    /// Analysis service (metrics, sentiment).
    Analyzer,
    /// Protocol bridge (Matrix, IRC, Slack).
    Bridge,
    /// Internal system service (the daemon itself).
    System,
}

/// The node's time: monotonic (which of two frames of one run is newer) and
/// wall (what ages, dates and expiry are shown against). Only the node gives
/// one out; every client takes its time from the frames it receives
/// ([`NodeTime`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Timestamp {
    /// The run of the node this was given out in. `monotonic_ms` begins again
    /// with each one, so it says nothing beside another epoch's.
    pub epoch: Epoch,
    /// Milliseconds since the epoch began.
    pub monotonic_ms: u64,
    /// Milliseconds since the Unix epoch, from the node's time authority.
    pub wall_ms: u64,
}

fn elapsed_ms(since: Instant) -> u64 {
    u64::try_from(since.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// The node's side: stamps what it sends its frontends, on the bus and in the
/// desktop's windows alike, from its one clock and in the epoch of its run.
pub struct NodeClock {
    epoch: Epoch,
    began: Instant,
    wall: Arc<dyn Clock>,
}

impl NodeClock {
    /// The clock of a run that begins now. The node's time authority, which is
    /// `wall`, began `epoch` for it and has stored it.
    #[must_use]
    pub fn new(epoch: Epoch, wall: Arc<dyn Clock>) -> Self {
        Self {
            epoch,
            began: Instant::now(),
            wall,
        }
    }

    /// A run on this machine's clock, for a test that does not look at it.
    #[cfg(test)]
    pub(crate) fn of_test() -> Arc<Self> {
        let clock = Arc::new(rekindle_utils::SystemClock);
        Arc::new(Self::new(Epoch::restored(1), clock))
    }

    /// The node's time now.
    #[must_use]
    pub fn now(&self) -> Timestamp {
        Timestamp {
            epoch: self.epoch,
            monotonic_ms: elapsed_ms(self.began),
            wall_ms: self.wall.now_ms(),
        }
    }
}

/// A client's side: the node's time as of now, from the newest frame it sent
/// and how long ago that came. The client's own clock is never read, so every
/// frontend of a node agrees on what time it is, whatever its machine says.
#[derive(Debug, Default)]
pub struct NodeTime(Mutex<Option<(Timestamp, Instant)>>);

impl NodeTime {
    /// Take in the time a frame carried. One older than what is held changes
    /// nothing: the epoch is compared first, then the count within it. A later
    /// run always has the later epoch, also when the machine's clock was set
    /// back in between, since the node stores each one before it uses it.
    pub(crate) fn observe(&self, sent: Timestamp) {
        let mut held = self.0.lock();
        let newer = held.is_none_or(|(newest, _)| {
            (newest.epoch, newest.monotonic_ms) <= (sent.epoch, sent.monotonic_ms)
        });
        if newer {
            *held = Some((sent, Instant::now()));
        }
    }

    /// The node's time now; `None` until its first frame.
    #[must_use]
    pub fn now(&self) -> Option<Timestamp> {
        let (sent, arrived) = (*self.0.lock())?;
        let since = elapsed_ms(arrived);
        Some(Timestamp {
            epoch: sent.epoch,
            monotonic_ms: sent.monotonic_ms.saturating_add(since),
            wall_ms: sent.wall_ms.saturating_add(since),
        })
    }
}

/// A fresh random id, for a message or a client. It says nothing about when.
#[must_use]
pub fn fresh_id() -> Uuid {
    uuid::Builder::from_random_bytes(rekindle_utils::random::id_bytes_16()).into_uuid()
}

/// The IPC bus message envelope wrapping any payload type.
#[derive(Clone, Serialize, Deserialize)]
pub struct Message<T> {
    /// Wire format version. Always serialized first.
    pub wire_version: u8,
    /// Unique message identifier. Random: `timestamp` says which is newer.
    pub msg_id: Uuid,
    /// Correlation ID for request-response patterns.
    pub correlation_id: Option<Uuid>,
    /// Sender's agent identity.
    pub sender: Uuid,
    /// Server-stamped: when the node sent or passed this on. NEVER set by
    /// clients: the server overwrites it on every routed frame.
    pub timestamp: Option<Timestamp>,
    /// The application payload.
    pub payload: T,
    /// Access control classification.
    pub security_level: SecurityLevel,
    /// Server-stamped verified sender name. NEVER set by clients.
    pub verified_sender_name: Option<String>,
    /// Server-stamped Noise static key of the sending connection. NEVER
    /// set by clients: the server overwrites it on every routed frame.
    pub verified_sender_key: Option<[u8; 32]>,
    /// Server-stamped id of the sending connection. NEVER set by clients: the
    /// host keys a connection's held intents by it (plan D3.3).
    pub verified_sender_conn: Option<u64>,
    /// Agent type classification.
    pub agent_type: Option<AgentType>,
    /// Community scope for event routing (anchor key, or None for global).
    pub community_scope: Option<String>,
}

/// Context for constructing outbound messages.
#[derive(Debug, Clone)]
pub struct MessageContext {
    pub sender: Uuid,
    pub agent_type: Option<AgentType>,
}

impl MessageContext {
    /// Create a context with just a sender ID.
    #[must_use]
    pub fn new(sender: Uuid) -> Self {
        Self {
            sender,
            agent_type: None,
        }
    }

    /// Create a context with sender ID and agent type.
    #[must_use]
    pub fn with_type(sender: Uuid, agent_type: AgentType) -> Self {
        Self {
            sender,
            agent_type: Some(agent_type),
        }
    }
}

impl<T: Serialize> Message<T> {
    /// Create a new message with a fresh id. The server fills what it stamps.
    #[must_use]
    pub fn new(ctx: &MessageContext, payload: T, level: SecurityLevel) -> Self {
        Self {
            wire_version: WIRE_VERSION,
            msg_id: fresh_id(),
            correlation_id: None,
            sender: ctx.sender,
            timestamp: None, // Server fills this
            payload,
            security_level: level,
            verified_sender_name: None, // Server fills this
            verified_sender_key: None,  // Server fills this
            verified_sender_conn: None, // Server fills this
            agent_type: ctx.agent_type,
            community_scope: None,
        }
    }

    /// Set a correlation ID for request-response linking.
    #[must_use]
    pub fn with_correlation(mut self, id: Uuid) -> Self {
        self.correlation_id = Some(id);
        self
    }

    /// Set community scope for targeted routing.
    #[must_use]
    pub fn with_community(mut self, gov_key: String) -> Self {
        self.community_scope = Some(gov_key);
        self
    }
}

/// [RC-16] Custom Debug that redacts payload for secret-bearing messages.
/// Delegates to T's Debug — T must implement Debug with secret redaction.
impl<T: fmt::Debug> fmt::Debug for Message<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Message")
            .field("wire_version", &self.wire_version)
            .field("msg_id", &self.msg_id)
            .field("correlation_id", &self.correlation_id)
            .field("sender", &self.sender)
            .field("timestamp", &self.timestamp)
            .field("security_level", &self.security_level)
            .field("verified_sender_name", &self.verified_sender_name)
            .field("verified_sender_key", &self.verified_sender_key.is_some())
            .field("verified_sender_conn", &self.verified_sender_conn)
            .field("agent_type", &self.agent_type)
            .field("community_scope", &self.community_scope)
            .field("payload", &self.payload)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
#[path = "message_tests.rs"]
mod tests;
