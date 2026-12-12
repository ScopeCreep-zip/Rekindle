//! Blocking write task — dedicated OS thread, coalescing frame writer. It
//! runs on every Unix target without io_uring, and on Linux wherever the
//! kernel refuses a ring (`io::backend`).
//!
//! What is written next, in what order, and which channel's end ends the
//! task are `lane_channels::LaneReceivers::next`'s to say, as they are for
//! `uring_write_task`. A packet's buffer is let go, and a small frame's
//! share of the send window given back, once it is written.
//!
//! Small frames are written together through `write_vectored` (writev(2));
//! bulk frames one at a time. The socket is in blocking mode
//! (`connection::prepare_connection` sets it before any task starts), so a
//! full kernel buffer blocks the write instead of failing it.
//!
//! Every write error on SOCK_STREAM is fatal: the byte stream is corrupt
//! after a partial frame.

use std::io::{IoSlice, Write};
use std::os::unix::net::UnixStream;
use std::sync::Arc;

use crate::v4::bulk::counters::BulkCounters;
use crate::v4::io::control_loop::WriteError;
use crate::v4::bulk::pool::WireBuf;
use crate::v4::io::lane_channels::{LaneReceivers, Next, Sealed};
use crate::v4::io::progress::IoProgress;
use crate::v4::wire::outbound::Charge;

/// Write what the lanes hand over until the Control lane ends or a write
/// fails. Runs on its own OS thread, and holds the socket until it exits:
/// what the task is given is its own, and ends with its body.
pub(crate) fn run(
    stream: Arc<UnixStream>,
    mut lanes: LaneReceivers,
    counters: Arc<BulkCounters>,
    progress: IoProgress,
    error_tx: tokio::sync::mpsc::Sender<WriteError>,
) {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        let io = Io { stream: &stream, counters: &counters, progress: &progress };
        if let Err(error) = run_inner(&io, &mut lanes) {
            crate::v4::io::report_write_error(&error_tx, error);
        }
        // However the task ended, it writes no more.
        lanes.discard_chunks();
    }));
    if let Err(payload) = result {
        crate::v4::io::abort_on_panic("write task", &*payload);
    }
}

/// What every write goes to and is accounted in.
struct Io<'a> {
    stream: &'a UnixStream,
    counters: &'a BulkCounters,
    progress: &'a IoProgress,
}

/// How many frames one `writev` is given; a batch of more is written in
/// rounds. Far below the most the system takes (`UIO_MAXIOV`, 1024).
const VECTORED: usize = 64;

/// Small frames gathered for one vectored write.
#[derive(Default)]
struct Batch {
    frames: Vec<Vec<u8>>,
    bytes: usize,
    /// The send-window shares of the frames gathered, held until the
    /// frames are written.
    charges: Vec<Charge>,
}

impl Batch {
    fn push(&mut self, frame: Sealed) {
        let (packet, charge) = frame.into_parts();
        self.bytes += packet.len();
        self.frames.push(packet);
        self.charges.extend(charge);
    }

    /// Write every frame, then let them go and give back their shares of
    /// the send window.
    fn write(&mut self, io: &Io<'_>) -> std::io::Result<()> {
        if self.frames.is_empty() {
            return Ok(());
        }
        let mut stream = io.stream;
        let mut remaining = self.bytes;
        io.progress.buffer_started(remaining);
        // The frames' slices are made on the stack, a round of them at a
        // time: a write allocates nothing.
        for round in self.frames.chunks(VECTORED) {
            let mut slices = [IoSlice::new(&[]); VECTORED];
            for (slice, frame) in slices.iter_mut().zip(round) {
                *slice = IoSlice::new(frame);
            }
            let mut slices = &mut slices[..round.len()];
            while !slices.is_empty() {
                match stream.write_vectored(slices) {
                    Ok(0) => return Err(std::io::ErrorKind::WriteZero.into()),
                    Ok(written) => {
                        io.progress.sent(remaining, written);
                        remaining -= written;
                        IoSlice::advance_slices(&mut slices, written);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(error) => return Err(error),
                }
            }
        }
        io.progress.buffer_written();
        io.counters.record_sent(self.frames.len() as u64, self.bytes as u64);
        self.frames.clear();
        self.charges.clear();
        self.bytes = 0;
        Ok(())
    }
}

fn write_bulk(io: &Io<'_>, frame: WireBuf) -> std::io::Result<()> {
    let mut stream = io.stream;
    let mut unwritten: &[u8] = &frame;
    io.progress.buffer_started(unwritten.len());
    while !unwritten.is_empty() {
        match stream.write(unwritten) {
            Ok(0) => return Err(std::io::ErrorKind::WriteZero.into()),
            Ok(written) => {
                io.progress.sent(unwritten.len(), written);
                unwritten = &unwritten[written..];
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    io.progress.buffer_written();
    io.counters.record_sent(1, frame.len() as u64);
    // Written whole: the buffer goes back to its pool.
    drop(frame);
    Ok(())
}

fn run_inner(io: &Io<'_>, lanes: &mut LaneReceivers) -> std::io::Result<()> {
    io.progress.writing_on_this_thread();
    let mut batch = Batch::default();

    loop {
        match lanes.next(|frame| batch.push(frame)) {
            Next::Small => batch.write(io)?,
            Next::Bulk(chunk) => write_bulk(io, chunk)?,
            Next::Closed => {
                tracing::debug!("write task: the Control lane has ended — exiting");
                return Ok(());
            }
        }
    }
}
