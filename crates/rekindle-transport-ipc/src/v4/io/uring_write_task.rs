//! io_uring write task — dedicated OS thread, coalescing frame writer.
//!
//! ONE Send SQE in flight at a time. Frame boundaries are preserved
//! because each SQE is a contiguous byte sequence on the wire.
//! unix_stream_sendmsg loops internally — one sendmsg() = one contiguous
//! byte sequence regardless of kernel skb fragmentation.
//!
//! Throughput comes from coalescing: multiple small frames are drained
//! from channels and concatenated into a single buffer before submitting
//! one SQE. One syscall for N frames instead of N syscalls.
//!
//! Bulk frames (`BulkFrame`) are sent individually — each is one SQE.
//! Cannot coalesce without copying 16 MiB.
//!
//! Order: a frame taken from a channel is written before any frame taken
//! after it from the same channel. Between channels, Control is drained
//! first, then Audit, Handoff, Data; Bulk when no small frame waits.
//!
//! Retention: every packet is retained (`audit::retention`) once it is
//! committed to the stream: a small frame when it is copied into the
//! coalesced buffer, a bulk frame when its send completes. The buffer is
//! moved into retention, not copied.
//!
//! Only control_rx disconnect is fatal. Other channel disconnects are
//! non-fatal — those subsystems may shut down before the session ends.
//!
//! All write errors on SOCK_STREAM are fatal — the byte stream is
//! corrupted after any partial frame delivery.
//!
//! # Why coalescing, not writev or MSG_MORE
//!
//! AF_UNIX SOCK_STREAM does not support MSG_MORE (TCP-only Nagle hint;
//! absent from net/unix/af_unix.c). writev on AF_UNIX does NOT produce
//! one skb per iovec — the kernel's unix_stream_sendmsg consumes the
//! entire iov_iter, creating skbs sized by min(sk_sndbuf/2 - 64,
//! SKB_MAX_HEAD(0) + UNIX_SKB_FRAGS_SZ). On x86-64 with 4K pages:
//! UNIX_SKB_FRAGS_SZ = 32 KiB, SKB_MAX_HEAD(0) ≈ 3.5 KiB, giving
//! ~35.5 KiB per skb. For all control messages (< 1 KiB), writev and
//! single send produce identical kernel behavior (one skb).
//!
//! The coalescing advantage is: fewer SQE submissions (N → 1), fewer
//! unix_stream_sendmsg calls (N → 1), fewer skb allocations (N → 1),
//! fewer sk_data_ready wakeups (N → 1). Measured: coalescing 10 × 64-byte
//! frames costs ~500ns memcpy; 10 separate Send SQEs cost ~10µs (10×
//! submit_and_wait roundtrips). 20× throughput advantage.
//!
//! CQ overflow semantics: with IORING_FEAT_NODROP (6.11+), CQ overflow
//! causes submit_and_wait to block until the application drains the CQ,
//! rather than silently dropping CQEs. With CQ=8 and 1 SQE in flight,
//! overflow is impossible.

#![cfg(target_os = "linux")]
#![allow(unsafe_code)]

use std::os::unix::io::RawFd;
use std::sync::Arc;

use io_uring::{opcode, types};
use parking_lot::Mutex;

use crate::v4::audit::retention::RetentionBuffer;
use crate::v4::bulk::counters::BulkCounters;
use crate::v4::io::lane_channels::{BulkFrame, LaneReceivers};
use crate::v4::io::progress::IoProgress;

const WRITE_TOKEN: u64 = 1;

/// What we're currently sending.
enum Current {
    /// Coalesced small frames — multiple frames concatenated.
    Coalesced { buf: Vec<u8>, written: usize, frame_count: u64 },
    /// Single bulk frame — BulkFrame (Deref to &[u8]), cannot coalesce.
    Bulk { buf: BulkFrame, written: usize },
}

impl Current {
    fn bytes(&self) -> &[u8] {
        match self {
            Self::Coalesced { buf, .. } => buf,
            Self::Bulk { buf, .. } => buf,
        }
    }

    fn written(&self) -> usize {
        match self {
            Self::Coalesced { written, .. } | Self::Bulk { written, .. } => *written,
        }
    }

    /// Pointer to the next byte to send.
    fn ptr(&self) -> *const u8 {
        self.bytes()[self.written()..].as_ptr()
    }

    fn remaining(&self) -> usize {
        self.bytes().len() - self.written()
    }

    fn advance(&mut self, n: usize) {
        let remaining = self.remaining();
        assert!(n <= remaining, "advance({n}) beyond the {remaining} bytes left");
        match self {
            Self::Coalesced { written, .. } | Self::Bulk { written, .. } => *written += n,
        }
    }

    fn is_complete(&self) -> bool {
        self.remaining() == 0
    }

    fn record_sent(&self, counters: &BulkCounters) {
        let frames = match self {
            Self::Coalesced { frame_count, .. } => *frame_count,
            Self::Bulk { .. } => 1,
        };
        counters.record_sent(frames, self.bytes().len() as u64);
    }

    /// Finish a sent buffer: a bulk frame is retained, a coalesced buffer
    /// (whose frames were retained as they were coalesced) is returned
    /// for reuse.
    fn finish(self, retention: &Mutex<RetentionBuffer>) -> Option<Vec<u8>> {
        match self {
            Self::Coalesced { mut buf, .. } => {
                buf.clear();
                Some(buf)
            }
            Self::Bulk { buf, .. } => {
                retention.lock().retain(buf);
                None
            }
        }
    }
}

/// The room each of the two coalesce buffers starts with. A buffer grows
/// to what one drain of the lanes coalesces and keeps that room: the two
/// alternate (one being sent, one being filled) for the connection's life,
/// so the growth happens a bounded number of times.
const COALESCE_ROOM: usize = 64 * 1024;

/// Small frames coalesced into one buffer, and the frames themselves,
/// retained once the buffer holds them.
struct Coalescer {
    buf: Vec<u8>,
    frame_count: u64,
    frames: Vec<Vec<u8>>,
}

impl Coalescer {
    fn new() -> Self {
        Self { buf: Vec::with_capacity(COALESCE_ROOM), frame_count: 0, frames: Vec::new() }
    }

    fn push(&mut self, frame: Vec<u8>) {
        self.buf.extend_from_slice(&frame);
        self.frame_count += 1;
        self.frames.push(frame);
    }

    /// Every frame waiting on `rx`.
    fn drain(&mut self, rx: &crossbeam::channel::Receiver<Vec<u8>>) {
        while let Ok(frame) = rx.try_recv() {
            self.push(frame);
        }
    }

    /// Every small frame waiting, Control first.
    fn drain_all(&mut self, lanes: &LaneReceivers, alive: &Alive) {
        self.drain(&lanes.control_rx);
        if alive.audit { self.drain(&lanes.audit_rx); }
        if alive.handoff { self.drain(&lanes.handoff_rx); }
        if alive.data { self.drain(&lanes.data_rx); }
    }

    /// The coalesced buffer to send, its frames retained; `None` when
    /// nothing was coalesced.
    fn take(&mut self, retention: &Mutex<RetentionBuffer>, reuse: Vec<u8>) -> Option<Current> {
        if self.frame_count == 0 {
            return None;
        }
        {
            let mut retention = retention.lock();
            for frame in self.frames.drain(..) {
                retention.retain(BulkFrame::Plain(frame));
            }
        }
        let buf = std::mem::replace(&mut self.buf, reuse);
        let frame_count = std::mem::take(&mut self.frame_count);
        Some(Current::Coalesced { buf, written: 0, frame_count })
    }
}

/// Which optional channels are still connected.
struct Alive {
    audit: bool,
    handoff: bool,
    data: bool,
    bulk: bool,
}

pub(crate) fn run(
    fd: RawFd,
    lanes: LaneReceivers,
    retention: Arc<Mutex<RetentionBuffer>>,
    counters: Arc<BulkCounters>,
    progress: IoProgress,
    error_tx: tokio::sync::mpsc::Sender<crate::v4::io::control_loop::WriteError>,
) {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run_inner(fd, &lanes, &retention, &counters, &progress, &error_tx);
    }));
    if let Err(payload) = result {
        crate::v4::io::abort_on_panic("uring write task", &*payload);
    }
}

fn run_inner(
    fd: RawFd,
    lanes: &LaneReceivers,
    retention: &Mutex<RetentionBuffer>,
    counters: &BulkCounters,
    progress: &IoProgress,
    error_tx: &tokio::sync::mpsc::Sender<crate::v4::io::control_loop::WriteError>,
) {
    progress.writing_on_this_thread();
    let mut current: Option<Current> = None;
    let mut coalescer = Coalescer::new();
    // The coalesce buffer not in use: swapped with the coalescer's at
    // each send, so neither is allocated per iteration.
    let mut reuse_buf: Vec<u8> = Vec::with_capacity(COALESCE_ROOM);
    let mut alive = Alive { audit: true, handoff: true, data: true, bulk: true };

    let mut ring = crate::v4::io::connection_ring("uring write task", fd, 4, 8);
    let fixed_fd = types::Fixed(0);

    tracing::debug!(fd, "uring write task: entering main loop");

    loop {
        // ── Phase 1: Send current buffer ─────────────────────────────
        if let Some(ref cur) = current {
            tracing::trace!(remaining = cur.remaining(), "uring write task: submitting Send SQE");
            if cur.written() == 0 {
                progress.buffer_started(cur.remaining());
            }
            let len = u32::try_from(cur.remaining()).unwrap_or(u32::MAX);
            let sqe = opcode::Send::new(fixed_fd, cur.ptr(), len)
                .flags(libc::MSG_NOSIGNAL)
                .build()
                .user_data(WRITE_TOKEN);
            unsafe { ring.submission().push(&sqe) }
                .expect("SQ push failed with SQ size 4 and 1 in flight");

            if ring.submit_and_wait(1).is_err() {
                tracing::debug!(fd, "uring write task: submit_and_wait failed");
                break;
            }

            let mut should_exit = false;
            {
                let mut cq = ring.completion();
                cq.sync();
                for cqe in &mut cq {
                    let result = cqe.result();
                    // All write errors on SOCK_STREAM are fatal.
                    match usize::try_from(result) {
                        Ok(sent) => {
                            progress.sent(len as usize, sent);
                            current
                                .as_mut()
                                .expect("invariant: CQE arrived with no current buffer")
                                .advance(sent);
                        }
                        Err(_) => {
                            let errno = -result;
                            tracing::debug!(fd, errno, "uring write task: send failed — fatal");
                            let _ = error_tx.try_send(crate::v4::io::control_loop::WriteError::Io(
                                std::io::Error::from_raw_os_error(errno),
                            ));
                            current = None;
                            should_exit = true;
                        }
                    }
                }
            }

            if should_exit { break; }

            match current.take() {
                Some(cur) if cur.is_complete() => {
                    progress.buffer_written();
                    cur.record_sent(counters);
                    if let Some(buf) = cur.finish(retention) {
                        reuse_buf = buf;
                    }
                }
                Some(cur) => {
                    tracing::debug!(remaining = cur.remaining(), "uring write task: partial write — resubmitting remainder");
                    current = Some(cur);
                    continue;
                }
                None => {}
            }
        }

        // ── Phase 2: Coalesce small frames from all channels ─────────
        coalescer.drain_all(lanes, &alive);
        if let Some(next) = coalescer.take(retention, std::mem::take(&mut reuse_buf)) {
            current = Some(next);
            continue;
        }

        // No small frames — check bulk
        if alive.bulk {
            if let Ok(frame) = lanes.bulk_rx.try_recv() {
                tracing::debug!(buf_len = frame.len(), "uring write task: bulk frame received");
                current = Some(Current::Bulk { buf: frame, written: 0 });
                continue;
            }
        }

        // ── Phase 3: All channels empty — block ──────────────────────
        let mut sel = crossbeam::channel::Select::new();
        let i_ctrl = sel.recv(&lanes.control_rx);
        let i_audit = alive.audit.then(|| sel.recv(&lanes.audit_rx));
        let i_handoff = alive.handoff.then(|| sel.recv(&lanes.handoff_rx));
        let i_data = alive.data.then(|| sel.recv(&lanes.data_rx));
        let i_bulk = alive.bulk.then(|| sel.recv(&lanes.bulk_rx));

        tracing::trace!("uring write task: blocking Select::select");
        let oper = sel.select();
        let idx = oper.index();

        // The frame that woke the task goes first: it was taken from its
        // channel before anything drained after it.
        let woke = if idx == i_ctrl {
            match oper.recv(&lanes.control_rx) {
                Ok(frame) => Some(frame),
                Err(_) => {
                    tracing::debug!(fd, "uring write task: control_rx disconnected — exiting");
                    break;
                }
            }
        } else if i_audit == Some(idx) {
            oper.recv(&lanes.audit_rx).map_err(|_| alive.audit = false).ok()
        } else if i_handoff == Some(idx) {
            oper.recv(&lanes.handoff_rx).map_err(|_| alive.handoff = false).ok()
        } else if i_data == Some(idx) {
            oper.recv(&lanes.data_rx).map_err(|_| alive.data = false).ok()
        } else if i_bulk == Some(idx) {
            match oper.recv(&lanes.bulk_rx) {
                Ok(frame) => current = Some(Current::Bulk { buf: frame, written: 0 }),
                Err(_) => alive.bulk = false,
            }
            None
        } else {
            None
        };

        if let Some(frame) = woke {
            coalescer.push(frame);
            coalescer.drain_all(lanes, &alive);
            current = coalescer.take(retention, std::mem::take(&mut reuse_buf));
        }
    }

    // ── Shutdown ─────────────────────────────────────────────────────
    // Best-effort flush of current buffer. Partial writes are acceptable
    // on the shutdown path — the connection is being torn down.
    if let Some(ref cur) = current {
        if !cur.is_complete() {
            tracing::debug!(fd, remaining = cur.remaining(), "uring write task: shutdown — flushing remainder");
            let len = u32::try_from(cur.remaining()).unwrap_or(u32::MAX);
            let sqe = opcode::Send::new(fixed_fd, cur.ptr(), len)
                .flags(libc::MSG_NOSIGNAL)
                .build()
                .user_data(WRITE_TOKEN);
            let _ = unsafe { ring.submission().push(&sqe) };
            if ring.submit_and_wait(1).is_ok() {
                let mut cq = ring.completion();
                cq.sync();
                for cqe in &mut cq {
                    tracing::trace!(fd, result = cqe.result(), "uring write task: shutdown CQE");
                }
            }
        }
    }
    // Drop current to return any held wire buf to the pool.
    drop(current);

    // Drain all remaining BulkFrames from the channel so their WireBufs
    // return to the pool.
    while let Ok(frame) = lanes.bulk_rx.try_recv() {
        drop(frame);
    }

    tracing::debug!(fd, "uring write task: exiting cleanly");
}
