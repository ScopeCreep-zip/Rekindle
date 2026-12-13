//! Rekindle IPC Transport — encrypted, authenticated, multiplexed AF_UNIX protocol.
//!
//! # Architecture
//!
//! Four layers, strict dependency direction (each layer imports only from layers below):
//!
//! ```text
//! handlers → dispatch → codec → wire
//! ```
//!
//! # Quick Start
//!
//! ## Server
//!
//! ```rust,no_run
//! use rekindle_transport_ipc::v4::server::{IpcServer, ConnectionHandle};
//! use rekindle_transport_ipc::v4::router::FrameRouter;
//! use rekindle_transport_ipc::v4::session::handshake::HandshakeConfig;
//! use rekindle_transport_ipc::v4::config::SessionConfig;
//!
//! // `router_factory` builds the application's `FrameRouter` for each
//! // connection from its `ConnectionHandle`.
//! // IpcServer::bind(path, keypair, router_factory, config)?;
//! // server.run().await?; // accept loop — spawns lane tasks per connection
//! ```
//!
//! ## Client
//!
//! ```rust,no_run
//! use rekindle_transport_ipc::v4::client::IpcClient;
//! use std::time::Duration;
//!
//! // let client = IpcClient::connect(path, &server_pub, &keypair, config, hs_config).await?;
//! // client.send_request(b"hello", client.agreed_clearance(), Duration::from_secs(5)).await?;
//! // let transfer = uuid::Uuid::now_v7();
//! // client.send_bulk(0, transfer, payload.into(), Duration::from_secs(30)).await?;
//! // // Interrupted before the peer had all of it: continued from what it holds.
//! // client.resume_bulk(0, transfer, payload.into(), Duration::from_secs(30)).await?;
//! // client.rotate_keys().await?;
//! // client.shutdown().await;
//! ```
//!
//! # Per-Connection Task Architecture
//!
//! Each connection spawns 7 tasks:
//! 1. **Read task** (std::thread, io_uring or blocking reads, `io::backend`) — EMAC verify, replay filter, per-lane demux
//! 2. **Write task** (std::thread, io_uring or blocking writes, `io::backend`) — priority-ordered lane drain, coalescing
//! 3. **Control lane** (tokio task) — Channel + Datagram dispatch, heartbeat, lifecycle
//! 4. **Data lane** (tokio task) — Stream dispatch, bulk decrypt, transfer credit
//! 5. **Audit lane** (tokio task) — Audit dispatch: checkpoints, gaps, replays
//! 6. **Handoff lane** (tokio task) — Streaming dispatch, arena CAS, DMA-BUF
//! 7. **Audit merge** (tokio task) — ordered chain advancement, checkpoint emission
//!
//! # Key Rotation
//!
//! A rotation is an ephemeral key agreement inside the session
//! (`session::rotation`): ROTATE_INIT, answered by ROTATE_COMMIT, after
//! which each end seals under the next epoch's keys
//! (`handlers::channel::rotate`). Every packet names its epoch in its
//! envelope, and a decoder holds the keys of two epochs, so packets in
//! flight across the change still open; an epoch's keys are released when
//! the rotation after the next installs over them.

pub mod clock;
// `wire_enum!`, declared there, is every byte-valued wire enum's one
// declaration: the modules after this one use it.
#[macro_use]
pub mod wire;
pub mod codec;
pub mod dispatch;
pub mod crypto;
pub mod session;
pub mod stream;
pub mod audit;
pub mod config;
pub mod streaming;
pub mod handlers;
pub mod conditions;
pub mod router;
pub mod topics;
#[cfg(unix)]
#[allow(unsafe_code)]
pub mod socket;
pub mod bulk;
pub mod io;
pub mod server;
pub mod client;

/// The system calls a session makes on Linux, stated as data.
///
/// The transport never confines the process it runs in. A host that
/// confines itself (a seccomp filter) adds these names to its own list,
/// which is how they are stated: by name, as a filter is written, each
/// architecture's form of a call beside the others, resolved by whoever
/// loads the filter on the architecture it runs on (as systemd's
/// `SystemCallFilter=` sets are, `src/shared/seccomp-util.c`).
///
/// They are what a session was counted making, from its listener's bind
/// to its goodbye, on x86_64: both ends in one process, a request and its
/// answer, a notification, a subscription and an event, a transfer each
/// way, a key rotation (`tests/v4/socket_e2e/lifecycle.rs`, which also
/// runs that session confined to exactly these and its own process's
/// exit, on io_uring and, with the io_uring calls refused, on blocking
/// reads and writes). [`syscalls::ALLOCATOR`] states the allocator's
/// calls from source. A read of the monotonic or calendar clock on a
/// machine whose clock source the vDSO does not answer is not stated.
///
/// A host that refuses io_uring with its own filter answers
/// `io_uring_setup` with `ENOSYS` or `EPERM`, as podman's and Docker's
/// default profiles do: the session then runs on blocking reads and
/// writes (`io::backend`). A filter that traps or kills on it ends the
/// process at the transport's probe.
#[cfg(target_os = "linux")]
pub mod syscalls {
    /// What either end of a session calls.
    pub const SESSION: &[&str] = &[
        // Memory: buffers, thread stacks, the shared arena.
        "mmap", "munmap", "mprotect", "madvise", "memfd_create", "ftruncate",
        // Threads: the I/O threads and the bulk workers, their start,
        // their placement, their waits and their end.
        "clone3", "set_robust_list", "rseq", "sigaltstack", "rt_sigprocmask", "prctl", "gettid",
        "sched_getaffinity", "sched_setaffinity", "sched_yield", "futex", "restart_syscall", "exit",
        // I/O: io_uring for the session's socket where the kernel admits a
        // ring, and its probe everywhere (`io::backend`); blocking reads,
        // writes and vectored writes where it refuses one; the runtime's
        // poller for the handshake and the timers.
        "io_uring_setup", "io_uring_register", "io_uring_enter", "epoll_ctl", "epoll_wait", "poll", "pipe2",
        "read", "write", "writev", "close", "fcntl",
        // The socket and the sidechannel: the handshake, the peer's
        // credentials, descriptors passed, the end.
        "socket", "sendto", "recvfrom", "sendmsg", "recvmsg", "socketpair", "getsockopt", "setsockopt", "shutdown",
        // Who this process is (the prologue), and randomness (keys,
        // nonces).
        "getpid", "getuid", "getrandom",
        // The process's processor time, read at the start and the end of
        // each connection's setup (`clock::process_cpu_now`): the vDSO
        // does not answer that clock.
        "clock_gettime",
        // Files read: the machine's processor topology, for the workers.
        "openat", "statx", "fstat", "newfstatat",
    ];

    /// What a listener calls beside [`SESSION`]: its socket's path made
    /// ready, bound, accepted on, and removed.
    pub const LISTENER: &[&str] = &["bind", "listen", "accept4", "chmod", "unlink", "connect"];

    /// What a dialler calls beside [`SESSION`].
    pub const DIALLER: &[&str] = &["connect"];

    /// Calls the same code makes that the counted session did not: the
    /// form another architecture has of a call above (`epoll_pwait` for
    /// `epoll_wait`, `ppoll` for `poll`, `fchmodat` for `chmod`,
    /// `unlinkat` for `unlink`), and a listener creating the directory
    /// its socket is bound in (`mkdir`, `mkdirat`). Stated from source,
    /// not counted.
    pub const UNCOUNTED: &[&str] = &["epoll_pwait", "ppoll", "fchmodat", "unlinkat", "mkdir", "mkdirat"];

    /// What the C library's allocator calls beside [`SESSION`]: `brk`
    /// grows and trims the main arena, `mremap` resizes a mapped block.
    /// Stated from glibc `malloc/malloc.c`, not counted.
    pub const ALLOCATOR: &[&str] = &["brk", "mremap"];

    /// The directories a session reads files under, beside its own socket:
    /// what a host that confines its file access (Landlock) allows
    /// reading, or the session does without. Without the first, the
    /// machine's cores are assumed, at most four (`crypto::pool`
    /// `assumed_cores`); without the second, a missed heartbeat is
    /// reported without what the I/O threads were doing (`io::progress`).
    pub const READS: &[&str] = &["/sys/devices/system/cpu", "/proc/self/task"];

    /// What a listener does in the directory its socket is bound in, as
    /// Landlock names the rights (`LANDLOCK_ACCESS_FS_*`,
    /// `include/uapi/linux/landlock.h`): the socket made there and removed
    /// when the listener ends. A dialler needs none: connecting to a
    /// socket's path is no right Landlock handles before its ninth
    /// version, which handles it only for a socket bound outside the
    /// dialler's own domain (`LANDLOCK_ACCESS_FS_RESOLVE_UNIX`), and that
    /// right is then the dialler's to hold on the directory too.
    pub const SOCKET_DIRECTORY: &[&str] = &["MAKE_SOCK", "REMOVE_FILE"];

    /// Every call stated, each once.
    pub fn stated() -> impl Iterator<Item = &'static str> {
        let mut seen = std::collections::BTreeSet::new();
        [SESSION, LISTENER, DIALLER, UNCOUNTED, ALLOCATOR].into_iter().flatten().copied().filter(move |name| seen.insert(*name))
    }

    /// What a session submits to and registers on its io_uring rings, as
    /// the kernel's ring restrictions name them
    /// (`IORING_RESTRICTION_*`, `include/uapi/linux/io_uring.h`).
    ///
    /// A seccomp filter sees `io_uring_enter`, never the operations a ring
    /// runs: an operation creates a socket of any family through the
    /// kernel's own path (`IORING_OP_SOCKET`, `io_uring/net.c` `io_socket`),
    /// which no filter on `socket(2)`'s arguments reaches. A host that
    /// admits the io_uring calls restricts its rings to these: on Linux 7.0
    /// and later by a restriction its task holds, which the kernel copies
    /// onto every ring the task and its threads create afterwards
    /// (`IORING_REGISTER_RESTRICTIONS` with no ring, under
    /// `no_new_privs`; `io_uring/register.c` `io_register_restrictions_task`,
    /// `io_uring/io_uring.c` `io_uring_create`).
    ///
    /// Every ring of the transport is restricted to these itself
    /// (`io::connection_ring`), so a session that submits anything else
    /// fails in the transport's own tests.
    pub mod io_uring {
        use rustix::io_uring::{IoringOp, IoringRegisterOp, IoringSqeFlags};

        /// The submission operations: a receive and a send on the
        /// session's socket, and a poll of the read task's wake.
        pub const OPERATIONS: &[IoringOp] = &[IoringOp::Recv, IoringOp::Send, IoringOp::PollAdd];

        /// The submission flags an operation may carry: the session's
        /// socket is the ring's fixed file 0.
        pub const FLAGS: IoringSqeFlags = IoringSqeFlags::FIXED_FILE;

        /// The registrations a connection makes on its ring, which is
        /// created disabled: its socket as fixed file 0, the read task's
        /// worker bounds, the ring's own descriptor, the ring's
        /// restriction, and the enable. A disabled ring is exempt from a
        /// restriction registered on it, but not from one it inherits from
        /// its task, which holds every registration to this list before
        /// the enable as after it (`io_uring/register.c`
        /// `__io_uring_register`, `IO_RING_F_RESTRICT_INHERITED`).
        pub const REGISTRATIONS: &[IoringRegisterOp] = &[
            IoringRegisterOp::RegisterFiles,
            IoringRegisterOp::RegisterIowqMaxWorkers,
            IoringRegisterOp::RegisterRingFds,
            IoringRegisterOp::RegisterRestrictions,
            IoringRegisterOp::RegisterEnableRings,
        ];

        #[cfg(test)]
        mod tests {
            use super::*;

            /// The operations stated are the ones the I/O tasks build
            /// their entries with.
            #[test]
            fn the_operations_stated_are_the_ones_the_io_tasks_submit() {
                let codes: Vec<u8> = OPERATIONS.iter().map(|&operation| operation as u8).collect();
                assert_eq!(
                    codes,
                    [::io_uring::opcode::Recv::CODE, ::io_uring::opcode::Send::CODE, ::io_uring::opcode::PollAdd::CODE]
                );
                assert_eq!(FLAGS.bits(), ::io_uring::squeue::Flags::FIXED_FILE.bits());
            }
        }
    }
}
