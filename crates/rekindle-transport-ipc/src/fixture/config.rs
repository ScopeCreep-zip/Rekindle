//! Fixture configuration presets for test and bench execution contexts.

use std::time::Duration;

use crate::v4::config::{ServerConfig, SessionConfig};
use crate::v4::session::handshake::HandshakeConfig;
use crate::v4::wire::capability::CapabilityBits;
use crate::v4::wire::clearance::Clearance;

/// Timeout for bench operations — generous to survive sustained iteration load.
pub const BENCH_TIMEOUT: Duration = Duration::from_secs(60);

/// Timeout for test operations — tight to catch actual failures quickly.
pub const TEST_TIMEOUT: Duration = Duration::from_secs(5);

/// Configuration for an IPC fixture connection.
///
/// Parameterizes the connection lifecycle so tests and benches share
/// the same factory with different tuning. Use `for_test()` or
/// `for_bench()` presets, or override individual fields.
#[derive(Debug, Clone)]
pub struct IpcFixtureConfig {
    pub heartbeat_interval_ms: u64,
    pub heartbeat_miss_limit: u32,
    pub heartbeat_response_timeout_ms: u64,
    /// Most connections the server holds at once
    /// (`SessionConfig::max_connections`); `None` for the transport's
    /// default.
    pub max_connections: Option<u32>,
    pub max_connections_per_uid: Option<u32>,
    pub worker_threads: usize,
    pub warmup_count: usize,
    /// Most requests either end holds taken and unanswered; `None` for the
    /// transport's default.
    pub max_pending_requests: Option<usize>,
    /// Most subscriptions either end registers for its peer; `None` for
    /// the transport's default.
    pub max_subscriptions: Option<usize>,
    /// The bulk workers and buffers both ends run on; `None` for the
    /// process's own.
    pub bulk: Option<std::sync::Arc<crate::v4::bulk::BulkResources>>,
    /// The receive windows of both ends (`SessionConfig::receive_windows`);
    /// `None` for those derived from the receive buffers.
    pub receive_windows: Option<crate::v4::stream::flow_control::Windows>,
    /// How both ends keep the transfers interrupted on them
    /// (`stream::resume`), with RESUME negotiated; `None` for sessions
    /// that do not negotiate it and keep none.
    pub resume: Option<crate::v4::stream::resume::ResumeConfig>,
}

impl IpcFixtureConfig {
    /// Preset for correctness tests: fast heartbeat, tight miss limit,
    /// few connections. Catches failures quickly.
    pub fn for_test() -> Self {
        Self {
            heartbeat_interval_ms: 1_000,
            heartbeat_miss_limit: 3,
            heartbeat_response_timeout_ms: 500,
            max_connections: Some(16),
            max_connections_per_uid: None,
            worker_threads: 4,
            warmup_count: 0,
            max_pending_requests: None,
            max_subscriptions: None,
            bulk: None,
            receive_windows: None,
            resume: None,
        }
    }

    /// Preset for benchmarks: long heartbeat, high miss tolerance,
    /// many connections, physical-core worker count. Survives sustained
    /// criterion iteration load without false failures.
    pub fn for_bench() -> Self {
        Self {
            heartbeat_interval_ms: 60_000,
            heartbeat_miss_limit: 100,
            heartbeat_response_timeout_ms: 60_000,
            max_connections: Some(65536),
            max_connections_per_uid: None,
            worker_threads: super::phys_cores(),
            warmup_count: 5,
            max_pending_requests: None,
            max_subscriptions: None,
            bulk: None,
            receive_windows: None,
            resume: None,
        }
    }

    /// Convert to ServerConfig for IpcServer::bind(), with the server's
    /// default admission (any key of the same user).
    pub fn to_server_config(&self) -> ServerConfig {
        let mut config = ServerConfig::new();
        config.session = self.to_session_config();
        config.handshake = self.to_handshake_config();
        config
    }

    /// What either end of a fixture's sessions proposes at its handshake:
    /// the capabilities every test and bench runs with, and RESUME when
    /// the fixture keeps interrupted transfers.
    pub fn to_handshake_config(&self) -> HandshakeConfig {
        let mut capabilities = CapabilityBits::MANDATORY_V1 | CapabilityBits::AEAD_AEGIS128L | CapabilityBits::SHARED_ARENA;
        if self.resume.is_some() {
            capabilities |= CapabilityBits::RESUME;
        }
        HandshakeConfig::new(capabilities, Clearance::Internal)
    }

    /// Convert to the transport's SessionConfig, counting into a set of
    /// its own: what a test waits on in it is its own sessions' doing,
    /// whatever else runs in the process.
    pub fn to_session_config(&self) -> SessionConfig {
        let mut c = SessionConfig {
            counters: crate::v4::bulk::counters::BulkCounters::new(),
            heartbeat_interval_ms: self.heartbeat_interval_ms,
            heartbeat_miss_limit: self.heartbeat_miss_limit,
            heartbeat_response_timeout_ms: self.heartbeat_response_timeout_ms,
            max_connections_per_uid: self.max_connections_per_uid,
            receive_windows: self.receive_windows,
            ..SessionConfig::default()
        };
        if let Some(max_connections) = self.max_connections {
            c.max_connections = max_connections;
        }
        if let Some(max_pending) = self.max_pending_requests {
            c.max_pending_requests = max_pending;
        }
        if let Some(max_subscriptions) = self.max_subscriptions {
            c.max_subscriptions = max_subscriptions;
        }
        if let Some(bulk) = &self.bulk {
            c.bulk = std::sync::Arc::clone(bulk);
        }
        if let Some(resume) = self.resume {
            c.suspended = crate::v4::stream::resume::Suspended::new(resume);
        }
        c
    }
}
