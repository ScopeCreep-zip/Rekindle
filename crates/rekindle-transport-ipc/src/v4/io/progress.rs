//! What one connection's I/O tasks have done and are in the middle of.
//!
//! The read task and the write task each run on their own thread and
//! record their progress here as they make it; the Control lane's heartbeat
//! reads it. It answers two things the heartbeat cannot know otherwise:
//! when the peer last sent anything (its liveness), and, when a PONG is
//! late, where the delay is — a packet half received, a send the peer has
//! not taken, a read task waiting on this end's own pipeline — so that a
//! late PONG is reported with its cause.
//!
//! Each field has one writer, the task it describes, and is written with a
//! single atomic store or add; the two tasks' fields are kept on separate
//! cache lines. A [`Snapshot`] reads the fields one by one: it is for a
//! person to diagnose with, and for the liveness decision only through
//! [`IoProgress::since_received`], a single field.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use crate::v4::clock::Instant;

use crossbeam_utils::CachePadded;

/// A time that has not happened: no packet is arriving, no send is in
/// flight, the read task is not waiting.
const NEVER: u64 = u64::MAX;

#[derive(Clone)]
pub(crate) struct IoProgress(Arc<Shared>);

struct Shared {
    /// When the connection was set up. Every time below is an instant's
    /// nanosecond count (`clock::Instant`).
    since: Instant,
    rx: CachePadded<Received>,
    tx: CachePadded<Sent>,
    /// The kernel's ids of the threads the read and write tasks run on
    /// (0 until each starts), for [`Thread::of`].
    reader: AtomicU64,
    writer: AtomicU64,
    /// When each task began running on its thread (`NEVER` until it does).
    reader_started: AtomicU64,
    writer_started: AtomicU64,
}

/// What the kernel says of one of the I/O threads, when a snapshot is
/// taken. A read that returns nothing for a long time is the peer's doing
/// only if the thread is asleep waiting for it: a thread held in the
/// kernel, or runnable and not run, is this end's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Thread {
    /// The scheduler's state letter: `S` asleep and wakeable (waiting for
    /// input), `D` held in the kernel uninterruptibly (a lock, a page
    /// fault), `R` running or waiting for a CPU.
    pub state: char,
    /// The kernel function it sleeps in, where the kernel names it to
    /// this process; `None` for a thread that is not asleep or a kernel
    /// that withholds it.
    pub waiting_in: Option<String>,
    /// Page faults it has taken that needed no I/O.
    pub minor_faults: u64,
    /// How long it has run, and how long it has waited, runnable, for a
    /// CPU.
    pub on_cpu: Duration,
    pub waited_for_cpu: Duration,
}

impl Thread {
    /// The state of thread `tid` of this process; `None` when the kernel
    /// does not say (no such thread, another platform).
    #[cfg(target_os = "linux")]
    fn of(tid: u64) -> Option<Self> {
        if tid == 0 {
            return None;
        }
        let stat = std::fs::read_to_string(format!("/proc/self/task/{tid}/stat")).ok()?;
        // The fields after the parenthesised thread name, which may itself
        // hold spaces and parentheses: state, then six ids and flags, then
        // the minor fault count.
        let mut fields = stat.rsplit_once(')')?.1.split_ascii_whitespace();
        let state = fields.next()?.chars().next()?;
        let minor_faults = fields.nth(6)?.parse().ok()?;
        let schedstat = std::fs::read_to_string(format!("/proc/self/task/{tid}/schedstat")).ok()?;
        let mut times = schedstat.split_ascii_whitespace().map(|ns| ns.parse().map(Duration::from_nanos));
        let on_cpu = times.next()?.ok()?;
        let waited_for_cpu = times.next()?.ok()?;
        // "0" for a thread that is not asleep, or when the kernel does
        // not show its symbols to this process.
        let waiting_in = std::fs::read_to_string(format!("/proc/self/task/{tid}/wchan"))
            .ok()
            .map(|symbol| symbol.trim().to_owned())
            .filter(|symbol| !symbol.is_empty() && symbol != "0");
        Some(Self { state, waiting_in, minor_faults, on_cpu, waited_for_cpu })
    }

    #[cfg(not(target_os = "linux"))]
    fn of(_: u64) -> Option<Self> {
        None
    }
}

/// The kernel's id of the calling thread; 0 where it has none to give.
fn current_thread() -> u64 {
    #[cfg(target_os = "linux")]
    {
        u64::from(rustix::thread::gettid().as_raw_nonzero().get().unsigned_abs())
    }
    #[cfg(not(target_os = "linux"))]
    {
        0
    }
}

/// Written by the read task.
struct Received {
    /// Reads that returned bytes, and the bytes.
    reads: AtomicU64,
    bytes: AtomicU64,
    /// When the last of them returned.
    last_read: AtomicU64,
    /// Whole packets handed on.
    packets: AtomicU64,
    /// The packet arriving: its sequence, the length of its body, when its
    /// envelope verified (`NEVER` between packets) and `bytes` then.
    packet_seq: AtomicU64,
    packet_body_len: AtomicU64,
    packet_started: AtomicU64,
    packet_started_at_bytes: AtomicU64,
    /// When the buffer its body is received into was obtained (`NEVER`
    /// until it is).
    packet_buffer_ready: AtomicU64,
    /// Since when the read task has been waiting for this end's bulk
    /// pipeline to admit a packet already read (`NEVER` while it is not).
    admission_wait: AtomicU64,
}

/// Written by the write task.
struct Sent {
    /// Sends that completed, how many of them took less than was offered,
    /// and the bytes taken.
    sends: AtomicU64,
    short_sends: AtomicU64,
    bytes: AtomicU64,
    /// Whole buffers written (a bulk packet, or small frames coalesced).
    buffers: AtomicU64,
    /// The buffer being written: its length, how much of it the socket has
    /// taken, when its first send was submitted (`NEVER` between buffers)
    /// and when the socket last took any of it.
    buffer_len: AtomicU64,
    buffer_taken: AtomicU64,
    buffer_started: AtomicU64,
    last_send: AtomicU64,
}

impl IoProgress {
    /// For a connection set up at `now`: the peer counts as heard from
    /// then.
    #[must_use]
    pub fn new(now: Instant) -> Self {
        let zero = || AtomicU64::new(0);
        let never = || AtomicU64::new(NEVER);
        // Nothing read or sent yet counts as read and sent at the setup.
        let at_setup = || AtomicU64::new(now.as_nanos());
        Self(Arc::new(Shared {
            since: now,
            rx: CachePadded::new(Received {
                reads: zero(),
                bytes: zero(),
                last_read: at_setup(),
                packets: zero(),
                packet_seq: zero(),
                packet_body_len: zero(),
                packet_started: never(),
                packet_started_at_bytes: zero(),
                packet_buffer_ready: never(),
                admission_wait: never(),
            }),
            tx: CachePadded::new(Sent {
                sends: zero(),
                short_sends: zero(),
                bytes: zero(),
                buffers: zero(),
                buffer_len: zero(),
                buffer_taken: zero(),
                buffer_started: never(),
                last_send: at_setup(),
            }),
            reader: zero(),
            writer: zero(),
            reader_started: never(),
            writer_started: never(),
        }))
    }

    /// The read task runs on the calling thread, from now.
    pub fn reading_on_this_thread(&self) {
        self.0.reader.store(current_thread(), Ordering::Release);
        self.0.reader_started.store(Self::now(), Ordering::Release);
    }

    /// The write task runs on the calling thread, from now.
    pub fn writing_on_this_thread(&self) {
        self.0.writer.store(current_thread(), Ordering::Release);
        self.0.writer_started.store(Self::now(), Ordering::Release);
    }

    /// `at` as the fields hold an instant: its nanosecond count, below the
    /// value that stands for a time that has not happened.
    fn at(at: Instant) -> u64 {
        at.as_nanos().min(NEVER - 1)
    }

    /// The instant a task records its own progress at: the I/O tasks are
    /// where this connection meets the clock.
    fn now() -> u64 {
        Self::at(crate::v4::clock::now())
    }

    /// How long ago `at` was; `None` for a time that has not happened.
    fn ago(now: u64, at: &AtomicU64) -> Option<Duration> {
        match at.load(Ordering::Acquire) {
            NEVER => None,
            at => Some(Duration::from_nanos(now.saturating_sub(at))),
        }
    }

    // ── The read task ───────────────────────────────────────────────

    /// A read returned `bytes` (more than none): the peer is alive.
    pub fn received(&self, bytes: usize) {
        let rx = &self.0.rx;
        rx.reads.fetch_add(1, Ordering::Relaxed);
        rx.bytes.fetch_add(bytes as u64, Ordering::Relaxed);
        rx.last_read.store(Self::now(), Ordering::Release);
    }

    /// The envelope of packet `session_seq` verified; its body of
    /// `body_len` bytes is next on the wire.
    pub fn packet_arriving(&self, session_seq: u64, body_len: u32) {
        let rx = &self.0.rx;
        rx.packet_seq.store(session_seq, Ordering::Relaxed);
        rx.packet_body_len.store(u64::from(body_len), Ordering::Relaxed);
        rx.packet_started_at_bytes.store(rx.bytes.load(Ordering::Relaxed), Ordering::Relaxed);
        rx.packet_buffer_ready.store(NEVER, Ordering::Relaxed);
        rx.packet_started.store(Self::now(), Ordering::Release);
    }

    /// The buffer the arriving packet's body is received into has been
    /// obtained: what follows is waiting on the socket.
    pub fn body_buffer_ready(&self) {
        self.0.rx.packet_buffer_ready.store(Self::now(), Ordering::Release);
    }

    /// The packet that was arriving is whole and handed on.
    pub fn packet_taken(&self) {
        let rx = &self.0.rx;
        rx.packets.fetch_add(1, Ordering::Relaxed);
        rx.packet_started.store(NEVER, Ordering::Release);
    }

    /// The read task starts (`true`) or stops waiting for the bulk
    /// pipeline to admit a packet it has read.
    pub fn waiting_for_admission(&self, waiting: bool) {
        let at = if waiting { Self::now() } else { NEVER };
        self.0.rx.admission_wait.store(at, Ordering::Release);
    }

    // ── The write task ──────────────────────────────────────────────

    /// A buffer of `len` bytes is about to be written.
    pub fn buffer_started(&self, len: usize) {
        let tx = &self.0.tx;
        tx.buffer_len.store(len as u64, Ordering::Relaxed);
        tx.buffer_taken.store(0, Ordering::Relaxed);
        tx.buffer_started.store(Self::now(), Ordering::Release);
    }

    /// A send that offered `offered` bytes of the buffer completed, and
    /// the socket took `taken` of them.
    pub fn sent(&self, offered: usize, taken: usize) {
        let tx = &self.0.tx;
        tx.sends.fetch_add(1, Ordering::Relaxed);
        if taken < offered {
            tx.short_sends.fetch_add(1, Ordering::Relaxed);
        }
        tx.bytes.fetch_add(taken as u64, Ordering::Relaxed);
        tx.buffer_taken.fetch_add(taken as u64, Ordering::Relaxed);
        tx.last_send.store(Self::now(), Ordering::Release);
    }

    /// The buffer being written is all written.
    pub fn buffer_written(&self) {
        let tx = &self.0.tx;
        tx.buffers.fetch_add(1, Ordering::Relaxed);
        tx.buffer_started.store(NEVER, Ordering::Release);
    }

    // ── The heartbeat ───────────────────────────────────────────────

    /// How long before `now` the connection was set up.
    #[must_use]
    pub fn age(&self, now: Instant) -> Duration {
        now.saturating_duration_since(self.0.since)
    }

    /// How long before `now` the peer last sent anything.
    #[must_use]
    pub fn since_received(&self, now: Instant) -> Duration {
        Duration::from_nanos(Self::at(now).saturating_sub(self.0.rx.last_read.load(Ordering::Acquire)))
    }

    /// Everything recorded, as of `now`.
    #[must_use]
    pub fn snapshot(&self, at: Instant) -> Snapshot {
        let since_received = self.since_received(at);
        let now = Self::at(at);
        let (rx, tx) = (&self.0.rx, &self.0.tx);
        let load = |field: &AtomicU64| field.load(Ordering::Relaxed);
        let rx_bytes = load(&rx.bytes);
        let started_after = |at: &AtomicU64| match at.load(Ordering::Acquire) {
            NEVER => None,
            at => Some(Instant::from_nanos(at).saturating_duration_since(self.0.since)),
        };
        Snapshot {
            age: self.age(at),
            reader_started_after: started_after(&self.0.reader_started),
            writer_started_after: started_after(&self.0.writer_started),
            since_received,
            reads: load(&rx.reads),
            bytes_received: rx_bytes,
            packets_received: load(&rx.packets),
            arriving: Self::ago(now, &rx.packet_started).map(|for_| Arriving {
                session_seq: load(&rx.packet_seq),
                body_len: load(&rx.packet_body_len),
                received: rx_bytes.saturating_sub(load(&rx.packet_started_at_bytes)),
                buffer_ready_for: Self::ago(now, &rx.packet_buffer_ready),
                for_,
            }),
            waiting_for_admission: Self::ago(now, &rx.admission_wait),
            since_sent: Duration::from_nanos(now.saturating_sub(tx.last_send.load(Ordering::Acquire))),
            sends: load(&tx.sends),
            short_sends: load(&tx.short_sends),
            bytes_sent: load(&tx.bytes),
            buffers_sent: load(&tx.buffers),
            sending: Self::ago(now, &tx.buffer_started).map(|for_| Sending {
                len: load(&tx.buffer_len),
                sent: load(&tx.buffer_taken),
                for_,
            }),
            reader: Thread::of(self.0.reader.load(Ordering::Acquire)),
            writer: Thread::of(self.0.writer.load(Ordering::Acquire)),
        }
    }
}

/// A packet whose envelope has verified and whose body is arriving.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Arriving {
    pub session_seq: u64,
    pub body_len: u64,
    /// Bytes of its body received so far.
    pub received: u64,
    /// How long ago the buffer for its body was obtained; `None` while
    /// the read task is still obtaining it.
    pub buffer_ready_for: Option<Duration>,
    /// How long it has been arriving.
    pub for_: Duration,
}

/// A buffer the write task is writing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Sending {
    pub len: u64,
    /// Bytes of it the socket has taken.
    pub sent: u64,
    /// How long it has been in flight.
    pub for_: Duration,
}

/// A connection's I/O progress at one moment ([`IoProgress::snapshot`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Snapshot {
    /// How long ago the connection was set up.
    pub age: Duration,
    /// How long after that each task began running on its thread; `None`
    /// for one that has not yet.
    pub reader_started_after: Option<Duration>,
    pub writer_started_after: Option<Duration>,
    /// How long ago a read last returned bytes.
    pub since_received: Duration,
    pub reads: u64,
    pub bytes_received: u64,
    pub packets_received: u64,
    pub arriving: Option<Arriving>,
    /// How long the read task has been held by this end's own bulk
    /// pipeline, reading nothing.
    pub waiting_for_admission: Option<Duration>,
    /// How long ago the socket last took bytes.
    pub since_sent: Duration,
    pub sends: u64,
    pub short_sends: u64,
    pub bytes_sent: u64,
    pub buffers_sent: u64,
    pub sending: Option<Sending>,
    /// The read task's thread and the write task's, as the kernel sees
    /// them.
    pub reader: Option<Thread>,
    pub writer: Option<Thread>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_packet_half_received_is_reported_with_what_has_arrived() {
        let progress = IoProgress::new(crate::v4::clock::now());
        progress.received(32);
        progress.packet_arriving(7, 1000);
        progress.received(400);

        let snapshot = progress.snapshot(crate::v4::clock::now());
        let arriving = snapshot.arriving.expect("a packet is arriving");
        assert_eq!((arriving.session_seq, arriving.body_len, arriving.received), (7, 1000, 400));
        assert_eq!((snapshot.reads, snapshot.bytes_received, snapshot.packets_received), (2, 432, 0));

        progress.received(600);
        progress.packet_taken();
        let snapshot = progress.snapshot(crate::v4::clock::now());
        assert_eq!(snapshot.arriving, None);
        assert_eq!(snapshot.packets_received, 1);
    }

    #[test]
    fn a_send_the_socket_took_part_of_is_reported_as_in_flight() {
        let progress = IoProgress::new(crate::v4::clock::now());
        progress.buffer_started(1000);
        progress.sent(1000, 300);

        let snapshot = progress.snapshot(crate::v4::clock::now());
        let sending = snapshot.sending.expect("a buffer is in flight");
        assert_eq!((sending.len, sending.sent), (1000, 300));
        assert_eq!((snapshot.sends, snapshot.short_sends, snapshot.bytes_sent), (1, 1, 300));

        progress.sent(700, 700);
        progress.buffer_written();
        let snapshot = progress.snapshot(crate::v4::clock::now());
        assert_eq!(snapshot.sending, None);
        assert_eq!((snapshot.sends, snapshot.short_sends, snapshot.buffers_sent), (2, 1, 1));
    }

    #[test]
    fn the_read_task_waiting_on_admission_is_reported_until_it_is_admitted() {
        let progress = IoProgress::new(crate::v4::clock::now());
        assert_eq!(progress.snapshot(crate::v4::clock::now()).waiting_for_admission, None);
        progress.waiting_for_admission(true);
        assert!(progress.snapshot(crate::v4::clock::now()).waiting_for_admission.is_some());
        progress.waiting_for_admission(false);
        assert_eq!(progress.snapshot(crate::v4::clock::now()).waiting_for_admission, None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_task_that_named_its_thread_is_reported_with_that_threads_state() {
        let progress = IoProgress::new(crate::v4::clock::now());
        assert_eq!(progress.snapshot(crate::v4::clock::now()).reader, None, "no thread named yet");
        assert_eq!(progress.snapshot(crate::v4::clock::now()).reader_started_after, None);

        progress.reading_on_this_thread();
        assert!(progress.snapshot(crate::v4::clock::now()).reader_started_after.is_some());
        assert_eq!(progress.snapshot(crate::v4::clock::now()).writer_started_after, None);
        let reader = progress.snapshot(crate::v4::clock::now()).reader.expect("the kernel reports the calling thread");
        // The thread taking the snapshot is the one it describes: running.
        assert_eq!(reader.state, 'R');
        assert_eq!(progress.snapshot(crate::v4::clock::now()).writer, None);
    }

    #[test]
    fn a_peer_never_heard_has_been_silent_for_the_connections_whole_age() {
        const HOUR: Duration = Duration::from_secs(3600);
        let start = crate::v4::clock::now();
        let progress = IoProgress::new(start);
        assert_eq!((progress.age(start), progress.since_received(start)), (Duration::ZERO, Duration::ZERO));
        assert_eq!((progress.age(start + HOUR), progress.since_received(start + HOUR)), (HOUR, HOUR));
        // An instant before the connection was set up is its start.
        assert_eq!(progress.age(Instant::from_nanos(0)), Duration::ZERO);
    }

    #[test]
    fn a_read_restarts_the_time_since_the_peer_was_heard() {
        const HOUR: Duration = Duration::from_secs(3600);
        let start = crate::v4::clock::now();
        let progress = IoProgress::new(start);
        progress.received(1);
        // The read is stamped at or after the start: an hour on, the peer
        // has been silent for no more than that hour, and at the start
        // itself for no time.
        assert!(progress.since_received(start + HOUR) <= HOUR);
        assert_eq!(progress.since_received(start), Duration::ZERO);
        assert_eq!(progress.snapshot(start + HOUR).reads, 1);
    }
}
