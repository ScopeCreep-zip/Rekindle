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

/// Tell the Control lane its connection's write task failed with `error`,
/// for both write tasks. A write task reports once and ends, and the
/// channel holds one report (`connection::WRITE_ERRORS`), so the report is
/// refused only when the lanes are already gone: the session has ended and
/// nobody is left to tell.
pub(crate) fn report_write_error(errors: &tokio::sync::mpsc::Sender<control_loop::WriteError>, error: std::io::Error) {
    if let Err(unreported) = errors.try_send(control_loop::WriteError::Io(error)) {
        tracing::debug!(%unreported, "write task: its failure has nobody left to tell");
    }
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

/// The library's unit tests run on an allocator that counts, per thread,
/// the allocations it is asked for: a test of a path that must not
/// allocate (what an I/O task does for every packet) measures it
/// ([`allocations::during`]) and requires none.
#[cfg(test)]
pub(crate) mod allocations {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    thread_local! {
        /// This thread's allocations so far. Initialised without code and
        /// dropped without any, so the allocator may touch it at any time
        /// in a thread's life.
        static MADE: Cell<u64> = const { Cell::new(0) };
    }

    fn count() {
        // A thread whose locals are gone is past anything a test measures.
        let _ = MADE.try_with(|made| made.set(made.get() + 1));
    }

    /// The system allocator, counting what it is asked to allocate.
    pub(crate) struct Counting;

    // SAFETY: every request goes to the system allocator unchanged, which
    // upholds the trait's contract; the count touches no memory of the
    // allocator's and allocates nothing.
    #[allow(unsafe_code)]
    unsafe impl GlobalAlloc for Counting {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            count();
            // SAFETY: the caller's contract, passed on.
            unsafe { System.alloc(layout) }
        }

        unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
            count();
            // SAFETY: the caller's contract, passed on.
            unsafe { System.alloc_zeroed(layout) }
        }

        unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
            count();
            // SAFETY: the caller's contract, passed on.
            unsafe { System.realloc(ptr, layout, new_size) }
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            // SAFETY: the caller's contract, passed on.
            unsafe { System.dealloc(ptr, layout) }
        }
    }

    #[global_allocator]
    static ALLOCATOR: Counting = Counting;

    /// Run `work` and say how many allocations this thread made while it
    /// ran, with what it returned.
    pub(crate) fn during<R>(work: impl FnOnce() -> R) -> (u64, R) {
        let before = MADE.get();
        let returned = work();
        (MADE.get() - before, returned)
    }

    #[test]
    fn an_allocation_is_counted_on_the_thread_that_makes_it_and_nothing_else_is() {
        let (made, kept) = during(|| Vec::<u8>::with_capacity(64));
        assert_eq!(made, 1);
        let (made, ()) = during(|| drop(kept));
        assert_eq!(made, 0, "a release is not an allocation");
        let (made, ()) = during(|| std::thread::spawn(|| drop(vec![0u8; 64])).join().expect("the thread ran"));
        // Spawning allocates here; what the other thread allocated is its own.
        let (again, sum) = during(|| (0..64u64).sum::<u64>());
        assert!(made >= 1 && again == 0 && sum == 2016);
    }
}
