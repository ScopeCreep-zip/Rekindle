//! io_uring read task — dedicated OS thread reading packets from the socket
//! through io_uring and handing each to the shared inbound path
//! (`read_task::InboundPath`), which delivers frames to their lanes.
//!
//! # Thread constraint
//!
//! This task runs on a dedicated OS thread, not a tokio worker. Delivery
//! to a lane never blocks it: a full lane channel holds the lane's frames
//! in overflow, so one slow lane never stops the others. While overflow
//! holds frames, the ring waits for the socket and for the task's wake
//! (`io::wake`) together: the lane raises the wake with every frame it
//! takes, and the held frames move on. Nothing here waits for time to
//! pass.
//!
//! # Stopping
//!
//! The task stops at end of stream. `read_task::ReadHalt` stops it locally
//! by shutting the socket's read side: the pending Recv completes with 0.
//!
//! # Buffers
//!
//! A body is received straight into the buffer it is opened in
//! (`InboundPath::body_buffer`): appended to the buffer's spare capacity,
//! never zeroed first, and moved on with its packet when whole.
//!
//! The envelope buffer and the arriving packet are declared BEFORE the
//! ring. Rust drops in reverse declaration order — the ring drops first
//! (cancelling an in-flight Recv), then the buffers. The function returns
//! with a Recv in flight only on those paths.

#![cfg(target_os = "linux")]
#![allow(unsafe_code)]

use std::os::unix::io::{AsRawFd, RawFd};

use io_uring::{opcode, types};

use crate::v4::codec::envelope::EnvelopeInfo;
use crate::v4::io::read_task::{Body, InboundPath, ReadEnd, ReadHalt, SessionOutcome};
use crate::v4::wire::constants::ENVELOPE_LEN;

const TAG_ENVELOPE: u64 = 1;
const TAG_BODY: u64 = 2;
/// The task's wake became readable.
const TAG_WAKE: u64 = 3;

/// Read packets from `fd` until end of stream, a refused packet or
/// `halt`. Runs on its own OS thread.
pub(crate) fn run(fd: RawFd, path: InboundPath, halt: ReadHalt) {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        let mut path = path;
        let end = run_inner(fd, &mut path, &halt);
        path.finish(end);
    }));
    if let Err(payload) = result {
        crate::v4::io::abort_on_panic("uring read task", &*payload);
    }
}

fn substrate(detail: String) -> ReadEnd {
    ReadEnd::Outcome(SessionOutcome::SubstrateReadFailed { detail })
}

/// Queue a Recv of `len` bytes into `ptr`, tagged `tag`.
///
/// The kernel writes through `ptr` until the Recv's completion is reaped:
/// the caller keeps the `len` bytes at `ptr` allocated, unmoved and
/// otherwise untouched until then. One Recv is in flight at a time, and
/// its completion is reaped before the buffer it names is used again.
fn push_recv(sq: &mut io_uring::squeue::SubmissionQueue<'_>, fd: types::Fixed, ptr: *mut u8, len: usize, tag: u64) {
    let len = u32::try_from(len).expect("a packet part fits u32: its envelope's body_len is a u32");
    // SAFETY: the entry names `len` writable bytes at `ptr`, which the
    // caller keeps valid until the completion is reaped (above).
    unsafe { push(sq, &opcode::Recv::new(fd, ptr, len).build().user_data(tag)) };
}

/// Queue a poll for `wake` being readable: one completion, tagged
/// `TAG_WAKE`, when the task's wake is raised (at once if it already is).
/// It reads nothing: the task lowers the wake itself.
fn push_wake_poll(sq: &mut io_uring::squeue::SubmissionQueue<'_>, wake: RawFd) {
    let readable = u32::try_from(libc::POLLIN).expect("POLLIN is a small positive flag");
    // SAFETY: the entry names no memory; `wake` is the read task's own
    // wake, open for as long as the task runs.
    unsafe { push(sq, &opcode::PollAdd::new(types::Fd(wake), readable).build().user_data(TAG_WAKE)) };
}

/// Queue `sqe`, making room in the submission queue if it is full.
///
/// # Safety
///
/// Whatever memory and descriptors `sqe` names stay valid until its
/// completion is reaped.
unsafe fn push(sq: &mut io_uring::squeue::SubmissionQueue<'_>, sqe: &io_uring::squeue::Entry) {
    // SAFETY: the caller's, above.
    while unsafe { sq.push(sqe) }.is_err() {
        sq.sync();
    }
}

/// A packet whose envelope has verified and whose body is arriving.
struct Incoming {
    info: EnvelopeInfo,
    body: Body,
}

impl Incoming {
    fn missing(&self) -> usize {
        self.info.body_len as usize - self.body.len()
    }

    /// Queue a Recv of the rest of the body into the buffer's spare
    /// capacity. The buffer was created with room for the whole body
    /// (`InboundPath::body_buffer`) and is not grown, so its allocation
    /// does not move while the Recv is in flight.
    fn receive(&mut self, sq: &mut io_uring::squeue::SubmissionQueue<'_>, fd: types::Fixed) {
        let missing = self.missing();
        let spare = self.body.spare_capacity_mut();
        assert!(spare.len() >= missing, "a body buffer has room for its whole body");
        push_recv(sq, fd, spare.as_mut_ptr().cast(), missing, TAG_BODY);
    }

    /// The Recv queued by [`Self::receive`] completed with `read` bytes.
    fn received(&mut self, read: usize) {
        assert!(read <= self.missing(), "a Recv completes with at most the bytes it asked for");
        // SAFETY: the kernel wrote `read` bytes at the start of the spare
        // capacity, which `receive` named; `read` is within it (asserted).
        unsafe { self.body.advance(read) };
    }
}

fn run_inner(fd: RawFd, path: &mut InboundPath, halt: &ReadHalt) -> ReadEnd {
    path.started();

    // ── Buffers declared BEFORE ring ─────────────────────────────────
    let mut envelope_buf = [0u8; ENVELOPE_LEN];
    let mut envelope_read: usize = 0;
    let mut incoming: Option<Incoming> = None;

    // ── Ring setup ───────────────────────────────────────────────────
    // At most two unbounded io-wq workers: the task has one Recv and one
    // poll of its wake in flight.
    let mut ring = match crate::v4::io::connection_ring("uring read task", fd, 64, 128, Some([0, 2])) {
        Ok(ring) => ring,
        Err(error) => return ReadEnd::Outcome(SessionOutcome::read_failed(&error)),
    };
    let fixed_fd = types::Fixed(0);

    push_recv(&mut ring.submission(), fixed_fd, envelope_buf.as_mut_ptr(), ENVELOPE_LEN, TAG_ENVELOPE);

    let wake_fd = path.wake().fd().as_raw_fd();
    // Whether a poll for the wake is in the ring.
    let mut wake_polled = false;
    tracing::debug!(fd, "uring read task: entering main loop");

    loop {
        // While frames are held for a full lane, the ring also waits for
        // the wake, which that lane raises with every frame it takes.
        if path.has_overflow() && !wake_polled {
            push_wake_poll(&mut ring.submission(), wake_fd);
            wake_polled = true;
        }
        match ring.submit_and_wait(1) {
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return substrate(format!("io_uring wait failed: {error}")),
        }

        let (_, mut sq, mut cq) = ring.split();
        cq.sync();

        let cq_overflow = cq.overflow();
        if cq_overflow > 0 {
            return substrate(format!("io_uring CQ overflow: {cq_overflow} CQEs lost"));
        }

        for cqe in cq.by_ref() {
            let tag = cqe.user_data();
            if tag == TAG_WAKE {
                // Raised, or the poll ended some other way: either way it
                // is out of the ring, and the held frames are moved after
                // this batch. A wake lowered by a wait inside this batch
                // leaves nothing to lower here.
                wake_polled = false;
                if cqe.result() < 0 {
                    return substrate(format!("io_uring wake poll errno={}", -cqe.result()));
                }
                path.wake().clear();
                continue;
            }
            let read = match usize::try_from(cqe.result()) {
                Ok(0) => return ReadEnd::Outcome(halt.end_of_stream()),
                Ok(read) => read,
                Err(_) => {
                    let error = std::io::Error::from_raw_os_error(-cqe.result());
                    tracing::debug!(fd, tag, %error, "uring read task: recv failed");
                    return ReadEnd::Outcome(SessionOutcome::read_failed(&error));
                }
            };
            path.received(read);

            match tag {
                TAG_ENVELOPE => {
                    envelope_read += read;
                    if envelope_read < ENVELOPE_LEN {
                        let rest = &mut envelope_buf[envelope_read..];
                        push_recv(&mut sq, fixed_fd, rest.as_mut_ptr(), rest.len(), TAG_ENVELOPE);
                        continue;
                    }
                    let info = match path.envelope(&envelope_buf) {
                        Ok(verified) => verified,
                        Err(outcome) => return ReadEnd::Outcome(outcome),
                    };
                    let body = match path.body_buffer(&info) {
                        Ok(body) => body,
                        Err(end) => return end,
                    };
                    let arriving = incoming.insert(Incoming { info, body });
                    // A body-less packet is whole once its envelope is.
                    if arriving.missing() > 0 {
                        arriving.receive(&mut sq, fixed_fd);
                        continue;
                    }
                }
                TAG_BODY => {
                    let Some(arriving) = incoming.as_mut() else {
                        return substrate("body bytes completed for no packet".to_owned());
                    };
                    arriving.received(read);
                    if arriving.missing() > 0 {
                        arriving.receive(&mut sq, fixed_fd);
                        continue;
                    }
                }
                other => return substrate(format!("io_uring CQE with unknown tag {other}")),
            }

            // A whole packet: envelope verified, body read. Its buffer
            // moves on with it.
            let Some(Incoming { info, body }) = incoming.take() else {
                return substrate("packet completed without a verified envelope".to_owned());
            };
            if let Err(end) = path.packet(&envelope_buf, info, body) {
                return end;
            }
            envelope_read = 0;
            push_recv(&mut sq, fixed_fd, envelope_buf.as_mut_ptr(), ENVELOPE_LEN, TAG_ENVELOPE);
        }

        // After processing all CQEs in this batch, drain all per-lane overflows.
        path.drain_overflow();

        let dropped = sq.dropped();
        if dropped > 0 {
            return substrate(format!("io_uring: kernel dropped {dropped} SQEs"));
        }
    }
}
