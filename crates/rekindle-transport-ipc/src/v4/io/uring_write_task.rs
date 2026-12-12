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
//! Bulk chunks (each in its pooled `WireBuf`) are sent individually — each is one SQE.
//! Cannot coalesce without copying 16 MiB.
//!
//! What is written next, in what order, and which channel's end ends the
//! task are not this task's to decide: `lane_channels::LaneReceivers::next`
//! says, for this task and the blocking one alike.
//!
//! A packet's buffer is let go once its bytes are written: a small
//! frame's when it is copied into the coalesced buffer, a bulk frame's
//! (back to its pool) when its send completes. A small frame's share of
//! the send window (`wire::outbound::Charge`) is given back when the
//! coalesced buffer holding it is written.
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

use crate::v4::bulk::counters::BulkCounters;
use crate::v4::bulk::pool::WireBuf;
use crate::v4::io::control_loop::WriteError;
use crate::v4::io::lane_channels::{LaneReceivers, Next, Sealed};
use crate::v4::io::progress::IoProgress;
use crate::v4::wire::outbound::Charge;

const WRITE_TOKEN: u64 = 1;

/// What we're currently sending.
enum Current {
    /// Coalesced small frames — multiple frames concatenated, with their
    /// shares of the send window, held until the buffer is written.
    Coalesced { buf: Vec<u8>, written: usize, frame_count: u64, charges: Vec<Charge> },
    /// A transfer's chunk in its pooled buffer: sent as it is, never
    /// copied into a coalesced one.
    Bulk { buf: WireBuf, written: usize },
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

    /// Finish a written buffer: a bulk frame's goes back to its pool; a
    /// coalesced one gives back its frames' shares of the send window and
    /// is returned, with the emptied list of them, for reuse.
    fn finish(self) -> Option<(Vec<u8>, Vec<Charge>)> {
        match self {
            Self::Coalesced { mut buf, mut charges, .. } => {
                buf.clear();
                charges.clear();
                Some((buf, charges))
            }
            Self::Bulk { .. } => None,
        }
    }
}

/// The room each of the two coalesce buffers starts with. A buffer grows
/// to what one drain of the lanes coalesces and keeps that room: the two
/// alternate (one being sent, one being filled) for the connection's life,
/// so the growth happens a bounded number of times.
const COALESCE_ROOM: usize = 64 * 1024;

/// Small frames coalesced into one buffer.
struct Coalescer {
    buf: Vec<u8>,
    frame_count: u64,
    /// The send-window shares of the frames coalesced, which go with the
    /// buffer and are given back when it is written.
    charges: Vec<Charge>,
}

/// A coalesce buffer and charge list not in use, kept for the next send.
struct Spare {
    buf: Vec<u8>,
    charges: Vec<Charge>,
}

impl Spare {
    fn new() -> Self {
        Self { buf: Vec::with_capacity(COALESCE_ROOM), charges: Vec::new() }
    }
}

impl Coalescer {
    fn new() -> Self {
        Self { buf: Vec::with_capacity(COALESCE_ROOM), frame_count: 0, charges: Vec::new() }
    }

    /// Copy `frame`'s packet into the buffer: the packet's own buffer is
    /// let go here.
    fn push(&mut self, frame: Sealed) {
        let (packet, charge) = frame.into_parts();
        self.buf.extend_from_slice(&packet);
        self.frame_count += 1;
        self.charges.extend(charge);
    }

    /// The coalesced buffer to send, with its frames' shares of the send
    /// window; `spare` takes its place here. `None`, and `spare` kept,
    /// when nothing was coalesced.
    fn take(&mut self, spare: &mut Spare) -> Option<Current> {
        if self.frame_count == 0 {
            return None;
        }
        let buf = std::mem::replace(&mut self.buf, std::mem::take(&mut spare.buf));
        let charges = std::mem::replace(&mut self.charges, std::mem::take(&mut spare.charges));
        let frame_count = std::mem::take(&mut self.frame_count);
        Some(Current::Coalesced { buf, written: 0, frame_count, charges })
    }
}

/// Submit what is queued and wait for one completion. A wait a signal
/// interrupts is taken up again: the ring counts what it has yet to
/// submit from its own queue at every enter, so an entry the kernel has
/// taken is not submitted twice and one it has not is not lost.
fn submit_and_wait_one(ring: &io_uring::IoUring) -> std::io::Result<()> {
    loop {
        match ring.submit_and_wait(1) {
            Ok(_) => return Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
}

pub(crate) fn run(
    fd: RawFd,
    mut lanes: LaneReceivers,
    counters: Arc<BulkCounters>,
    progress: IoProgress,
    error_tx: tokio::sync::mpsc::Sender<WriteError>,
) {
    // What the task was given is its own, and ends with its body: the
    // lanes hear the write task gone by its channels' ends.
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        run_inner(fd, &mut lanes, &counters, &progress, &error_tx);
    }));
    if let Err(payload) = result {
        crate::v4::io::abort_on_panic("uring write task", &*payload);
    }
}

fn run_inner(
    fd: RawFd,
    lanes: &mut LaneReceivers,
    counters: &BulkCounters,
    progress: &IoProgress,
    error_tx: &tokio::sync::mpsc::Sender<WriteError>,
) {
    progress.writing_on_this_thread();
    let mut current: Option<Current> = None;
    let mut coalescer = Coalescer::new();
    // The coalesce buffer not in use: swapped with the coalescer's at
    // each send, so neither is allocated per iteration.
    let mut spare = Spare::new();

    let mut ring = match crate::v4::io::connection_ring("uring write task", fd, 4, 8, None) {
        Ok(ring) => ring,
        Err(error) => {
            crate::v4::io::report_write_error(error_tx, error);
            lanes.discard_chunks();
            return;
        }
    };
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
            // SAFETY: the entry points into `current`'s buffer, which is
            // neither moved nor freed until the entry's completion is
            // reaped below, or is given up to the kernel when that cannot
            // be waited for.
            unsafe { ring.submission().push(&sqe) }
                .expect("SQ push failed with SQ size 4 and 1 in flight");

            if let Err(error) = submit_and_wait_one(&ring) {
                tracing::debug!(fd, %error, "uring write task: the ring refused the send — fatal");
                crate::v4::io::report_write_error(error_tx, error);
                // Whether the kernel took the send is not known, and its
                // completion can no longer be waited for: the buffer is
                // the kernel's from here, and is never freed or reused.
                std::mem::forget(current.take());
                break;
            }

            let mut should_exit = false;
            {
                let mut cq = ring.completion();
                cq.sync();
                for cqe in &mut cq {
                    let result = cqe.result();
                    // All write errors on SOCK_STREAM are fatal.
                    if let Ok(sent) = usize::try_from(result) {
                        progress.sent(len as usize, sent);
                        current
                            .as_mut()
                            .expect("invariant: CQE arrived with no current buffer")
                            .advance(sent);
                    } else {
                        let errno = -result;
                        tracing::debug!(fd, errno, "uring write task: send failed — fatal");
                        crate::v4::io::report_write_error(error_tx, std::io::Error::from_raw_os_error(errno));
                        // Its completion is reaped: the buffer is this
                        // task's again, and is let go.
                        current = None;
                        should_exit = true;
                    }
                }
            }

            if should_exit { break; }

            match current.take() {
                Some(cur) if cur.is_complete() => {
                    progress.buffer_written();
                    cur.record_sent(counters);
                    if let Some((buf, charges)) = cur.finish() {
                        spare = Spare { buf, charges };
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

        // ── Phase 2: what is written next ────────────────────────────
        // Which frames, in what order, and which channel's end ends the
        // task is `LaneReceivers::next`'s to say, for both write tasks.
        current = match lanes.next(|frame| coalescer.push(frame)) {
            Next::Small => coalescer.take(&mut spare),
            Next::Bulk(buf) => Some(Current::Bulk { buf, written: 0 }),
            Next::Closed => {
                tracing::debug!(fd, "uring write task: the Control lane has ended — exiting");
                break;
            }
        };
    }

    // ── Shutdown ─────────────────────────────────────────────────────
    // Nothing is in flight and nothing is half written: the loop is left
    // with every completion reaped (a buffer whose completion could not
    // be waited for was given up to the kernel above), and a buffer is
    // taken from the channels only once the one before it is written
    // whole. The stream ends on a packet boundary or on a reported error.
    debug_assert!(current.is_none(), "the loop is left with no buffer of its own");

    lanes.discard_chunks();

    tracing::debug!(fd, "uring write task: exiting cleanly");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v4::io::allocations;

    /// Coalescing a write and finishing it takes nothing from the
    /// allocator once the two buffers have their room: the one written
    /// comes back as the spare for the next.
    #[test]
    fn the_two_coalesce_buffers_alternate_without_allocating() {
        let mut coalescer = Coalescer::new();
        let mut spare = Spare::new();
        let mut first_buffers = Vec::new();

        for round in 0..4u8 {
            let frames: Vec<Sealed> = (0..8).map(|frame| Sealed::of_lane(vec![round + frame; 512])).collect();
            let (allocated, written) = allocations::during(|| {
                for frame in frames {
                    coalescer.push(frame);
                }
                let current = coalescer.take(&mut spare).expect("frames were coalesced");
                let (len, at) = (current.bytes().len(), current.bytes().as_ptr());
                let (buf, charges) = current.finish().expect("a coalesced buffer comes back");
                spare = Spare { buf, charges };
                (len, at)
            });
            assert_eq!(allocated, 0, "round {round}");
            assert_eq!(written.0, 8 * 512);
            first_buffers.push(written.1);
        }
        assert_eq!(first_buffers[0], first_buffers[2], "the buffer written first is written again two sends on");
        assert_eq!(first_buffers[1], first_buffers[3]);
        assert_ne!(first_buffers[0], first_buffers[1]);
        assert!(coalescer.take(&mut spare).is_none(), "nothing coalesced, nothing to send");
    }
}
