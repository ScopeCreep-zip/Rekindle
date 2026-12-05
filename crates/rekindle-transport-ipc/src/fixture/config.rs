//! Fixture configuration presets for test and bench execution contexts.

use std::time::Duration;

use crate::v4::config::{ServerConfig, SessionConfig};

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
    pub max_connections: Option<usize>,
    pub max_connections_per_uid: Option<u32>,
    pub worker_threads: usize,
    pub warmup_count: usize,
    pub retention_max_bytes: Option<usize>,
    pub retention_max_frames: Option<usize>,
    /// Most requests either end holds taken and unanswered; `None` for the
    /// transport's default.
    pub max_pending_requests: Option<usize>,
    /// The bulk workers and buffers both ends run on; `None` for the
    /// process's own.
    pub bulk: Option<std::sync::Arc<crate::v4::bulk::BulkResources>>,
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
            retention_max_bytes: None,
            retention_max_frames: None,
            max_pending_requests: None,
            bulk: None,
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
            retention_max_bytes: None,
            retention_max_frames: None,
            max_pending_requests: None,
            bulk: None,
        }
    }

    /// Convert to ServerConfig for IpcServer::bind(), with the server's
    /// default admission (any key of the same user).
    pub fn to_server_config(&self) -> ServerConfig {
        let mut config = ServerConfig::new();
        config.session = self.to_session_config();
        config.handshake = super::handshake_config();
        config
    }

    /// Convert to the transport's SessionConfig, counting into a set of
    /// its own: what a test waits on in it is its own sessions' doing,
    /// whatever else runs in the process.
    pub fn to_session_config(&self) -> SessionConfig {
        let mut c = SessionConfig::default();
        c.counters = crate::v4::bulk::counters::BulkCounters::new();
        c.heartbeat_interval_ms = self.heartbeat_interval_ms;
        c.heartbeat_miss_limit = self.heartbeat_miss_limit;
        c.heartbeat_response_timeout_ms = self.heartbeat_response_timeout_ms;
        if let Some(max_connections) = self.max_connections {
            c.max_connections = u32::try_from(max_connections).unwrap_or(u32::MAX);
        }
        c.max_connections_per_uid = self.max_connections_per_uid;
        if let Some(max_bytes) = self.retention_max_bytes {
            c.retention_config.max_bytes = max_bytes;
        }
        if let Some(max_frames) = self.retention_max_frames {
            c.retention_config.max_frames = max_frames;
        }
        if let Some(max_pending) = self.max_pending_requests {
            c.max_pending_requests = max_pending;
        }
        if let Some(bulk) = &self.bulk {
            c.bulk = std::sync::Arc::clone(bulk);
        }
        c
    }
}
