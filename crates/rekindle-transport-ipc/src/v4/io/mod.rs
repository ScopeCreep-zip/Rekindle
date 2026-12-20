//! Connection I/O: one read task and one write task per connection, each
//! on its own OS thread, and the per-lane tasks they feed. The tasks run
//! on io_uring (`uring_read_task`, `uring_write_task`) where the kernel
//! admits a ring, and on blocking reads and writes (`read_task::run`,
//! `write_task`) on every other Unix and wherever the kernel refuses one
//! (`backend`).

pub mod backend;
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
pub mod write_task;

/// The io_uring of one connection I/O task (`task`, for its messages), with
/// `fd` registered as fixed file 0, the ring's own fd registered, the
/// task's io-wq worker bounds set to `max_workers` when given, and the ring
/// restricted to what the transport states it submits
/// (`crate::v4::syscalls::io_uring`).
///
/// Call it on the thread that will drive the ring, and drive the ring from
/// no other. The ring is single-issuer: the kernel fixes its submitter to
/// the task that enables it and refuses a submit from any other
/// (`EEXIST`). The ring fd registration is kept per task too: the index
/// the ring records is only valid in the registering task's table.
///
/// The ring is created disabled (`IORING_SETUP_R_DISABLED`, 5.10): every
/// registration is made, then the restriction, then the ring is enabled.
/// A restriction takes effect only on a disabled ring and is registered
/// once (`io_uring/register.c` `io_register_restrictions`); a ring created
/// by a task that holds a restriction of its own (Linux 7.0) already
/// carries that one, and the kernel refuses a second (`EBUSY`).
///
/// The ring always has a single issuer, cooperative task running and
/// submit-all. It takes the newest of these the kernel accepts: deferred
/// task running with no SQ array (6.6), deferred task running (6.1),
/// neither. Deferred task running delivers completions only when the task
/// waits for them, which both I/O tasks do on every pass.
///
/// # Errors
///
/// The step that failed, named with the task: the ring is not created,
/// the kernel lacks `IORING_FEAT_SUBMIT_STABLE` (before 5.4), `fd` is not
/// registered, the ring is not restricted, or it is not enabled. The
/// connection then ends, and never runs on an unrestricted ring.
#[cfg(target_os = "linux")]
pub(crate) fn connection_ring(
    task: &str,
    fd: std::os::unix::io::RawFd,
    entries: u32,
    cq_entries: u32,
    max_workers: Option<[u32; 2]>,
) -> std::io::Result<io_uring::IoUring> {
    let failed = |step: &'static str| {
        let task = task.to_owned();
        move |error: std::io::Error| std::io::Error::new(error.kind(), format!("io_uring {step} failed for the {task}: {error}"))
    };
    let base = || {
        let mut builder = io_uring::IoUring::<io_uring::squeue::Entry, io_uring::cqueue::Entry>::builder();
        builder
            .setup_cqsize(cq_entries)
            .setup_coop_taskrun()
            .setup_single_issuer()
            .setup_submit_all()
            .setup_r_disabled();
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
        .map_err(failed("setup"))?;
    if !ring.params().is_feature_submit_stable() {
        return Err(failed("setup")(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "the kernel lacks IORING_FEAT_SUBMIT_STABLE (Linux 5.4)",
        )));
    }
    ring.submitter().register_files(&[fd]).map_err(failed("register_files"))?;
    if let Some(mut bounds) = max_workers {
        if let Err(error) = ring.submitter().register_iowq_max_workers(&mut bounds) {
            tracing::warn!(task, %error, "io_uring worker bounds not set — the kernel's defaults apply");
        }
    }
    if let Err(error) = ring.register_ring_fd() {
        tracing::warn!(task, %error, "io_uring ring fd registration failed — fd table lookup not eliminated");
    }
    // Each I/O task waits on its ring with a receive or send in flight for
    // as long as the connection is quiet. The kernel marks such a waiter as
    // in iowait (`io_uring/wait.c` `__io_cqring_wait_schedule`), so an idle
    // connection reads as a continuous I/O stall in the process's
    // pressure-stall information. `IORING_ENTER_NO_IOWAIT` keeps the waits
    // out of it where the kernel advertises the flag.
    if !ring.set_no_iowait() {
        tracing::debug!(task, "io_uring waits are accounted as iowait — the kernel lacks IORING_FEAT_NO_IOWAIT");
    }
    restrict(&ring, task).map_err(failed("restriction"))?;
    ring.submitter().register_enable_rings().map_err(failed("enable"))?;
    Ok(ring)
}

/// Restrict the disabled `ring` to what the transport states it submits
/// and registers (`crate::v4::syscalls::io_uring`), or confirm that the
/// kernel already holds a restriction for it: one its creating task holds
/// (`EBUSY`, the kernel's copy of the task's restriction).
///
/// # Errors
///
/// The kernel refuses the restriction otherwise. The caller does not
/// enable the ring.
#[cfg(target_os = "linux")]
fn restrict(ring: &io_uring::IoUring, task: &str) -> std::io::Result<()> {
    use crate::v4::syscalls::io_uring::{FLAGS, OPERATIONS, REGISTRATIONS};
    use io_uring::register::Restriction;

    // A fieldless `repr(u8)` enum's value is its discriminant, which `as`
    // reads exactly; no conversion trait exists for it.
    let mut restrictions: Vec<Restriction> = OPERATIONS
        .iter()
        .map(|&operation| Restriction::sqe_op(operation as u8))
        .chain(REGISTRATIONS.iter().map(|&registration| Restriction::register_op(registration as u8)))
        .chain(std::iter::once(Restriction::sqe_flags_allowed(FLAGS.bits())))
        .collect();
    match ring.submitter().register_restrictions(&mut restrictions) {
        Ok(()) => Ok(()),
        Err(error) if error.raw_os_error() == Some(libc::EBUSY) => {
            tracing::debug!(task, "io_uring ring restricted by its task's restriction");
            Ok(())
        }
        Err(error) => Err(error),
    }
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

/// A connection's ring takes the operations the transport states
/// (`crate::v4::syscalls::io_uring`) and refuses every other.
#[cfg(all(test, target_os = "linux"))]
mod ring_tests {
    use std::io::{Read, Write};
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
    use std::os::unix::net::UnixStream;

    use io_uring::{opcode, types};

    /// `entry` submitted on `ring`, and its completion's result.
    ///
    /// # Safety
    ///
    /// Whatever memory and descriptors `entry` names stay valid until this
    /// returns: it returns once the entry's completion is reaped.
    #[expect(unsafe_code, reason = "a submission names memory the kernel uses until its completion")]
    unsafe fn completed(ring: &mut io_uring::IoUring, entry: &io_uring::squeue::Entry) -> i32 {
        // SAFETY: the caller's, above.
        unsafe { ring.submission().push(entry) }.expect("the submission queue has room");
        ring.submit_and_wait(1).expect("the ring takes the entry");
        ring.completion().next().expect("the entry's completion").result()
    }

    /// A connection's ring over one end of a socket pair, and both ends.
    fn connected() -> (io_uring::IoUring, UnixStream, UnixStream) {
        let (ours, peer) = UnixStream::pair().expect("a socket pair");
        let ring = super::connection_ring("test ring", ours.as_raw_fd(), 4, 8, Some([0, 2])).expect("the test ring is set up");
        (ring, ours, peer)
    }

    #[test]
    #[expect(unsafe_code, reason = "each entry names nothing, or a descriptor the kernel made for it")]
    fn a_connection_ring_refuses_every_operation_the_transport_does_not_state() {
        let (mut ring, _ours, _peer) = connected();
        let socket = opcode::Socket::new(libc::AF_INET, libc::SOCK_STREAM, 0).build();
        // SAFETY: the entry names no memory.
        let created = unsafe { completed(&mut ring, &socket) };
        if created >= 0 {
            let descriptor: RawFd = created;
            // SAFETY: the socket the kernel created for this entry, owned
            // here alone and closed by the drop.
            drop(unsafe { OwnedFd::from_raw_fd(descriptor) });
        }
        assert_eq!(created, -libc::EACCES, "no ring of the transport's creates a socket");
        // SAFETY: the entry names no memory.
        assert_eq!(unsafe { completed(&mut ring, &opcode::Nop::new().build()) }, -libc::EACCES);
        let mut probe = io_uring::Probe::new();
        assert_eq!(
            ring.submitter().register_probe(&mut probe).map_err(|error| error.raw_os_error()),
            Err(Some(libc::EACCES)),
            "nothing is registered on an enabled ring"
        );
    }

    #[test]
    #[expect(unsafe_code, reason = "each entry names a buffer or a socket held across its completion")]
    fn a_connection_ring_carries_what_the_transport_states() {
        let (mut ring, ours, mut peer) = connected();
        let sent = *b"sent";
        let send = opcode::Send::new(types::Fixed(0), sent.as_ptr(), 4).flags(libc::MSG_NOSIGNAL).build();
        // SAFETY: `sent` outlives the entry's completion.
        assert_eq!(unsafe { completed(&mut ring, &send) }, 4);
        let mut read = [0u8; 4];
        peer.read_exact(&mut read).expect("the peer reads what the ring sent");
        assert_eq!(read, sent);

        peer.write_all(b"back").expect("the peer writes");
        let mut received = [0u8; 4];
        let recv = opcode::Recv::new(types::Fixed(0), received.as_mut_ptr(), 4).build();
        // SAFETY: `received` outlives the entry's completion.
        assert_eq!(unsafe { completed(&mut ring, &recv) }, 4);
        assert_eq!(&received, b"back");

        peer.write_all(b"x").expect("the peer writes");
        let readable = u32::try_from(libc::POLLIN).expect("POLLIN is a small positive flag");
        let poll = opcode::PollAdd::new(types::Fd(ours.as_raw_fd()), readable).build();
        // SAFETY: the entry names no memory; the socket outlives it.
        let ready = unsafe { completed(&mut ring, &poll) };
        assert_eq!(ready & i32::from(libc::POLLIN), i32::from(libc::POLLIN), "{ready}");
    }
}
