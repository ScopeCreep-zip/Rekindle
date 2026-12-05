//! Blocking write task — dedicated OS thread, coalescing frame writer for
//! every Unix target without io_uring.
//!
//! Same contract as `uring_write_task`: a frame taken from a channel is
//! written before any frame taken after it from the same channel; between
//! channels Control is drained first, then Audit, Handoff, Data, and Bulk
//! when no small frame waits; every packet is retained
//! (`audit::retention`) once written, its buffer moved, not copied.
//!
//! Small frames are written together through `write_vectored` (writev(2)),
//! capped at `MAX_COALESCE_BYTES`; bulk frames one at a time. The socket is
//! in blocking mode (`connection::prepare_connection` sets it before any
//! task starts), so a full kernel buffer blocks the write instead of
//! failing it.
//!
//! Only control_rx disconnect ends the task. Every write error on
//! SOCK_STREAM is fatal: the byte stream is corrupt after a partial frame.

use std::io::{IoSlice, Write};
use std::os::unix::net::UnixStream;
use std::sync::Arc;

use parking_lot::Mutex;

use crate::v4::audit::retention::RetentionBuffer;
use crate::v4::bulk::counters::BulkCounters;
use crate::v4::io::control_loop::WriteError;
use crate::v4::io::lane_channels::{BulkFrame, LaneReceivers};
use crate::v4::io::progress::IoProgress;

/// Most bytes of small frames written per `write_vectored` call.
const MAX_COALESCE_BYTES: usize = 256 * 1024;

pub(crate) fn run(
    stream: Arc<UnixStream>,
    lanes: LaneReceivers,
    retention: Arc<Mutex<RetentionBuffer>>,
    counters: Arc<BulkCounters>,
    progress: IoProgress,
    error_tx: tokio::sync::mpsc::Sender<WriteError>,
) {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let io = Io { stream: &stream, retention: &retention, counters: &counters, progress: &progress };
        if let Err(error) = run_inner(&io, &lanes) {
            report_error(&error_tx, error);
        }
    }));
    if let Err(payload) = result {
        crate::v4::io::abort_on_panic("write task", &*payload);
    }
}

/// Report a write error. A write error that cannot be reported leaves the
/// session running over a corrupt stream: abort.
fn report_error(error_tx: &tokio::sync::mpsc::Sender<WriteError>, error: std::io::Error) {
    if error_tx.try_send(WriteError::Io(error)).is_err() {
        let _ = std::io::stderr().write_all(b"FATAL: write error channel full, cannot report a write failure. Aborting.\n");
        std::process::abort();
    }
}

/// What every write goes to and is accounted in.
struct Io<'a> {
    stream: &'a UnixStream,
    retention: &'a Mutex<RetentionBuffer>,
    counters: &'a BulkCounters,
    progress: &'a IoProgress,
}

/// Which optional channels are still connected.
struct Alive {
    audit: bool,
    handoff: bool,
    data: bool,
    bulk: bool,
}

/// Small frames gathered for one vectored write.
#[derive(Default)]
struct Batch {
    frames: Vec<Vec<u8>>,
    bytes: usize,
}

impl Batch {
    fn push(&mut self, frame: Vec<u8>) {
        self.bytes += frame.len();
        self.frames.push(frame);
    }

    /// Frames waiting on `rx`, up to the coalescing cap.
    fn drain(&mut self, rx: &crossbeam::channel::Receiver<Vec<u8>>) {
        while self.bytes < MAX_COALESCE_BYTES {
            match rx.try_recv() {
                Ok(frame) => self.push(frame),
                Err(_) => break,
            }
        }
    }

    /// Every small frame waiting, Control first.
    fn drain_all(&mut self, lanes: &LaneReceivers, alive: &Alive) {
        self.drain(&lanes.control_rx);
        if alive.audit { self.drain(&lanes.audit_rx); }
        if alive.handoff { self.drain(&lanes.handoff_rx); }
        if alive.data { self.drain(&lanes.data_rx); }
    }

    /// Write every frame, then retain them.
    fn write(&mut self, io: &Io<'_>) -> std::io::Result<()> {
        if self.frames.is_empty() {
            return Ok(());
        }
        let mut stream = io.stream;
        let mut slices: Vec<IoSlice<'_>> = self.frames.iter().map(|frame| IoSlice::new(frame)).collect();
        let mut slices = slices.as_mut_slice();
        let mut remaining = self.bytes;
        io.progress.buffer_started(remaining);
        while !slices.is_empty() {
            let written = stream.write_vectored(slices)?;
            if written == 0 {
                return Err(std::io::ErrorKind::WriteZero.into());
            }
            io.progress.sent(remaining, written);
            remaining -= written;
            IoSlice::advance_slices(&mut slices, written);
        }
        io.progress.buffer_written();
        io.counters.record_sent(self.frames.len() as u64, self.bytes as u64);
        let mut retention = io.retention.lock();
        for frame in self.frames.drain(..) {
            retention.retain(BulkFrame::Plain(frame));
        }
        self.bytes = 0;
        Ok(())
    }
}

fn write_bulk(io: &Io<'_>, frame: BulkFrame) -> std::io::Result<()> {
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
    io.retention.lock().retain(frame);
    Ok(())
}

fn run_inner(io: &Io<'_>, lanes: &LaneReceivers) -> std::io::Result<()> {
    io.progress.writing_on_this_thread();
    let mut alive = Alive { audit: true, handoff: true, data: true, bulk: true };
    let mut batch = Batch::default();

    loop {
        batch.drain_all(lanes, &alive);
        if !batch.frames.is_empty() {
            batch.write(io)?;
            continue;
        }
        if alive.bulk {
            if let Ok(frame) = lanes.bulk_rx.try_recv() {
                write_bulk(io, frame)?;
                continue;
            }
        }

        // Everything is empty: block until any channel has a frame.
        let mut sel = crossbeam::channel::Select::new();
        let i_ctrl = sel.recv(&lanes.control_rx);
        let i_audit = alive.audit.then(|| sel.recv(&lanes.audit_rx));
        let i_handoff = alive.handoff.then(|| sel.recv(&lanes.handoff_rx));
        let i_data = alive.data.then(|| sel.recv(&lanes.data_rx));
        let i_bulk = alive.bulk.then(|| sel.recv(&lanes.bulk_rx));
        let oper = sel.select();
        let idx = oper.index();

        // The frame that woke the task goes first.
        let woke = if idx == i_ctrl {
            match oper.recv(&lanes.control_rx) {
                Ok(frame) => Some(frame),
                Err(_) => {
                    tracing::debug!("write task: control_rx disconnected — exiting");
                    return Ok(());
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
                Ok(frame) => write_bulk(io, frame)?,
                Err(_) => alive.bulk = false,
            }
            None
        } else {
            None
        };
        if let Some(frame) = woke {
            batch.push(frame);
            batch.drain_all(lanes, &alive);
            batch.write(io)?;
        }
    }
}
