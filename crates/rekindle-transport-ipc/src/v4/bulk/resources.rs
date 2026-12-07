//! What bulk transfers run on: one set of workers that seal and open
//! chunks, and the buffers chunks are sent from and received into.
//!
//! A process holds one set, shared by its server and every client
//! connection in it ([`BulkResources::process`]): workers and buffers are
//! the process's capacity for bulk data, and a second set would only
//! compete with the first for the same processors and memory.
//!
//! Sessions of different classes share them by the policies of
//! [`BulkConfig`] ([`super::class`]).

use std::sync::{Arc, OnceLock};

use super::class::{Policy, PolicyError};
use super::pool::{PoolError, PoolShape, PoolStats, WireBufPool};
use super::workers::Workers;
use crate::v4::wire::constants::{ENVELOPE_LEN, MAX_BODY_LEN_DATA};

/// The size of every bulk buffer: the largest packet the Data lane
/// carries, envelope included.
pub const BUFFER_LEN: usize = ENVELOPE_LEN + MAX_BODY_LEN_DATA as usize;

/// How much a process gives to bulk transfers, and how its sessions share
/// it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BulkConfig {
    /// Workers that seal and open chunks; 0 for the machine's physical
    /// cores less two (`crypto::pool`).
    pub workers: usize,
    /// How the workers are divided among the classes of the sessions
    /// they work for.
    pub worker_policy: Policy,
    /// The most chunks being sent at once, across every connection: in the
    /// workers, on the wire, or retained until the peer acknowledges them.
    pub send_buffers: usize,
    /// The most chunks received and not yet let go of by the application,
    /// across every connection.
    pub recv_buffers: usize,
    /// How the buffers of each pool are divided among the classes of the
    /// sessions that take them.
    pub buffer_policy: Policy,
    /// How many buffers of each pool are made at once, by the thread that
    /// builds the resources; the rest are made on a worker as they are
    /// first needed. A process that never moves bulk data and makes none
    /// at once holds none.
    pub resident_at_start: usize,
}

impl Default for BulkConfig {
    fn default() -> Self {
        Self {
            workers: 0,
            worker_policy: Policy::default(),
            send_buffers: 8,
            recv_buffers: 8,
            buffer_policy: Policy::default(),
            resident_at_start: 0,
        }
    }
}

/// Why a process's bulk resources cannot be built as configured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BulkError {
    /// The worker policy cannot divide the workers.
    Workers(PolicyError),
    SendBuffers(PoolError),
    RecvBuffers(PoolError),
}

impl std::fmt::Display for BulkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Workers(error) => write!(f, "bulk workers: {error}"),
            Self::SendBuffers(error) => write!(f, "bulk send buffers: {error}"),
            Self::RecvBuffers(error) => write!(f, "bulk receive buffers: {error}"),
        }
    }
}

impl std::error::Error for BulkError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Workers(error) => Some(error),
            Self::SendBuffers(error) | Self::RecvBuffers(error) => Some(error),
        }
    }
}

/// The use of a process's bulk buffers so far ([`BulkResources::stats`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct BulkStats {
    pub send: PoolStats,
    pub recv: PoolStats,
}

/// A process's workers and buffers for bulk transfers.
pub struct BulkResources {
    pub(crate) workers: Workers,
    pub(crate) send: WireBufPool,
    pub(crate) recv: WireBufPool,
}

impl BulkResources {
    /// Build workers and buffer pools as `config` says. Call it at
    /// startup, from a thread that may wait on the allocator.
    ///
    /// # Errors
    ///
    /// When `config` names no send or no receive buffer, or a policy that
    /// cannot divide what it is given ([`BulkError`]).
    ///
    /// # Panics
    ///
    /// When the workers' threads cannot be started.
    pub fn new(config: &BulkConfig) -> Result<Arc<Self>, BulkError> {
        let threads = crate::v4::crypto::pool::build_encrypt_pool(config.workers);
        let workers = Workers::new(threads, config.worker_policy).map_err(BulkError::Workers)?;
        let pool = |count, wipe| {
            let shape = PoolShape { count, capacity: BUFFER_LEN, resident_at_start: config.resident_at_start, wipe };
            WireBufPool::new(workers.clone(), shape, config.buffer_policy)
        };
        Ok(Arc::new(Self {
            // A sent buffer holds ciphertext; a received one is opened in
            // place and holds plaintext until it returns.
            send: pool(config.send_buffers, false).map_err(BulkError::SendBuffers)?,
            recv: pool(config.recv_buffers, true).map_err(BulkError::RecvBuffers)?,
            workers,
        }))
    }

    /// The pools' use so far.
    #[must_use]
    pub fn stats(&self) -> BulkStats {
        BulkStats { send: self.send.stats(), recv: self.recv.stats() }
    }

    /// The process's one set, built with the default [`BulkConfig`] the
    /// first time anything asks for it.
    #[must_use]
    pub fn process() -> Arc<Self> {
        static PROCESS: OnceLock<Arc<BulkResources>> = OnceLock::new();
        let build = || Self::new(&BulkConfig::default()).expect("the default configuration divides any number of workers");
        Arc::clone(PROCESS.get_or_init(build))
    }
}

impl std::fmt::Debug for BulkResources {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BulkResources")
            .field("workers", &self.workers)
            .field("send", &self.send)
            .field("recv", &self.recv)
            .finish()
    }
}
