//! Connection I/O: one read task and one write task per connection, each
//! on its own OS thread — io_uring on Linux (`uring_read_task`,
//! `uring_write_task`), blocking reads and writes on every other Unix
//! (`read_task::run`, `write_task`) — and the per-lane tasks they feed.

pub mod lane_channels;
pub mod encode;
pub mod decode;
pub mod epoch_gate;
pub(crate) mod progress;
pub mod read_task;
pub(crate) mod setup;
pub(crate) mod wake;
pub mod control_loop;
pub mod connection;
#[cfg(target_os = "linux")]
pub mod uring_write_task;
#[cfg(target_os = "linux")]
pub mod uring_read_task;
#[cfg(not(target_os = "linux"))]
pub mod write_task;

/// The io_uring of one connection I/O task (`task`, for its messages), with
/// `fd` registered as fixed file 0 and the ring's own fd registered.
///
/// Call it on the thread that will drive the ring, and drive the ring from
/// no other. The ring is single-issuer: the kernel fixes its submitter to
/// the task that creates it and refuses a submit from any other
/// (`EEXIST`). The ring fd registration is kept per task too: the index
/// the ring records is only valid in the registering task's table.
///
/// The ring always has a single issuer, cooperative task running and
/// submit-all. It takes the newest of these the kernel accepts: deferred
/// task running with no SQ array (6.6), deferred task running (6.1),
/// neither. Deferred task running delivers completions only when the task
/// waits for them, which both I/O tasks do on every pass.
///
/// # Panics
///
/// When the ring cannot be set up, the kernel lacks
/// `IORING_FEAT_SUBMIT_STABLE` (before 5.4), or `fd` cannot be registered:
/// the connection cannot run.
#[cfg(target_os = "linux")]
pub(crate) fn connection_ring(task: &str, fd: std::os::unix::io::RawFd, entries: u32, cq_entries: u32) -> io_uring::IoUring {
    let base = || {
        let mut builder = io_uring::IoUring::<io_uring::squeue::Entry, io_uring::cqueue::Entry>::builder();
        builder.setup_cqsize(cq_entries).setup_coop_taskrun().setup_single_issuer().setup_submit_all();
        builder
    };
    // `register_ring_fd` records the registered index in the ring, which
    // passes it on every later enter: the binding is mutable for that.
    let mut ring: io_uring::IoUring = base()
        .setup_defer_taskrun()
        .setup_no_sqarray()
        .build(entries)
        .or_else(|_| base().setup_defer_taskrun().build(entries))
        .or_else(|_| base().build(entries))
        .unwrap_or_else(|error| panic!("io_uring setup failed for the {task}: {error}"));
    assert!(
        ring.params().is_feature_submit_stable(),
        "io_uring: IORING_FEAT_SUBMIT_STABLE required (kernel >= 5.4)"
    );
    ring.submitter()
        .register_files(&[fd])
        .unwrap_or_else(|error| panic!("io_uring register_files failed for the {task}: {error}"));
    if let Err(error) = ring.register_ring_fd() {
        tracing::warn!(task, %error, "io_uring ring fd registration failed — fd table lookup not eliminated");
    }
    ring
}

/// The message a panic carried: its `&str` or `String` payload.
pub(crate) fn panic_message(payload: &(dyn std::any::Any + Send)) -> &str {
    payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("non-string panic payload")
}

/// End the process after a connection I/O thread panicked: its connection's
/// stream is in an unknown state and no other thread can take it over.
pub(crate) fn abort_on_panic(task: &str, payload: &(dyn std::any::Any + Send)) -> ! {
    let message = panic_message(payload);
    let thread = std::thread::current();
    let _ = std::io::Write::write_fmt(
        &mut std::io::stderr(),
        format_args!("FATAL: {task} panicked on thread {:?}: {message}. Aborting.\n", thread.name().unwrap_or("unnamed")),
    );
    std::process::abort()
}
