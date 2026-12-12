//! The inbound path every read task shares, and the blocking read task.
//! The blocking task runs on every Unix target without io_uring, and on
//! Linux wherever the kernel refuses a ring (`io::backend`).
//!
//! A read task reads one packet at a time (32-byte envelope, then the body
//! its envelope names) and hands each to [`InboundPath`]: envelope
//! verification and replay filtering, then either the bulk receiver (a
//! large Data lane body, decrypted on the rayon pool) or inline decode and
//! delivery to the frame's processing lane. A lane whose channel is full
//! has its frames held in that lane's overflow, so one slow lane never
//! stops the others.
//!
//! A read task never waits for time to pass. When it cannot go on (no
//! receive buffer, no place in the decrypt pipeline, a rotation's answer
//! not in) it stops reading and waits on its wake (`io::wake`), which
//! whoever frees what it waits for raises; while it holds frames for a
//! full lane it waits for the socket and the wake together, and the lane
//! raises the wake with every frame it takes.
//!
//! A read task stops at end of stream. [`ReadHalt`] stops one locally on
//! every Unix: it shuts the socket's read side, which completes a pending
//! read with end of stream (Linux `unix_shutdown`, BSD `socantrcvmore`),
//! and marks the end as local, so it is reported as a local close rather
//! than a lost connection.

use std::collections::VecDeque;
use std::mem::MaybeUninit;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::v4::bulk::counters::BulkCounters;
use crate::v4::bulk::pool::WireBuf;
use crate::v4::bulk::recv::BulkReceiver;
use crate::v4::codec::envelope::EnvelopeInfo;
use crate::v4::io::control_loop::{LaneInboundChannels, VerifiedFrame};
use crate::v4::io::progress::IoProgress;
use crate::v4::io::decode::{DecodeError, FrameDecoder};
use crate::v4::io::epoch_gate::{Answer, EpochGate};
use crate::v4::io::wake::ReadWake;
use crate::v4::wire::constants::ENVELOPE_LEN;
use crate::v4::wire::lane::Lane;

/// Overflow depth at which a lane's backpressure is logged.
const OVERFLOW_WARN_THRESHOLD: usize = 64;

/// How a session ended.
#[derive(Debug, Clone)]
pub enum SessionOutcome {
    Closed { peer_initiated: bool },
    HeartbeatTimeout { last_ping_at: u64 },
    EnvelopeMacFailed { session_seq: u64 },
    HeaderMacFailed { session_seq: u64 },
    AeadVerificationFailed { session_seq: u64 },
    AuditChainDivergence { checkpoint_seq: u64 },
    SubstrateReadFailed { detail: String },
    /// The write task's write to the socket failed.
    SubstrateWriteFailed { detail: String },
    /// A lane waited the send stall deadline for the write task to take
    /// a packet from its channel: the peer has stopped reading.
    SendStalled { lane: Lane },
    /// A bulk worker panicked opening the packet at `session_seq`: the
    /// packet, part of a reliable stream, is lost.
    WorkerPanicked { session_seq: u64 },
    ConnectionLost,
    RotationTimeout,
    /// The peer ended the session with a CHANNEL_ERROR: its code, the
    /// frame of ours it is about when the peer named one, and its text.
    ChannelError {
        code: crate::v4::wire::failure::FailureCode,
        cause: Option<crate::v4::codec::channel::error::Cause>,
        message: String,
    },
    /// A frame's effect that keeps the audit chain or the keys consistent
    /// could not be applied (`HandlerError::is_session_fatal`).
    HandlerFatal { code: crate::v4::wire::failure::FailureCode, detail: String },
    DrainTimeout { local_goodbye_sent: bool, peer_goodbye_received: bool, active_streams: usize },
    /// An epoch's keys sealed their whole budget (`io::encode`) with no
    /// rotation to the next.
    NonceExhausted,
    WireVersionUnsupported { received: u8 },
    LaneUnknown { received: u8 },
    ReservedBitSet { flags: u16 },
    SequenceNonMonotonic { expected: u64, received: u64 },
    FrameTooLarge { lane: Lane, body_len: u32 },
    FrameMalformed { lane: Lane, body_len: u32 },
    ReplayDetected { session_seq: u64 },
}

impl SessionOutcome {
    /// How the session ended when a read of its socket failed with
    /// `error`.
    pub(crate) fn read_failed(error: &std::io::Error) -> Self {
        Self::io_failed(error, |detail| Self::SubstrateReadFailed { detail })
    }

    /// How the session ended when a write to its socket failed with
    /// `error`.
    pub(crate) fn write_failed(error: &std::io::Error) -> Self {
        Self::io_failed(error, |detail| Self::SubstrateWriteFailed { detail })
    }

    /// The peer's end of the socket gone is one fact under one name,
    /// whichever task meets it and however the kernel reports it: end of
    /// stream to a read, `EPIPE` to a write, `ECONNRESET` to either when
    /// the peer closed with bytes of this end's unread. Any other error
    /// is the failure of the task that met it.
    fn io_failed(error: &std::io::Error, failed: impl FnOnce(String) -> Self) -> Self {
        match error.kind() {
            std::io::ErrorKind::BrokenPipe | std::io::ErrorKind::ConnectionReset => Self::ConnectionLost,
            _ => failed(error.to_string()),
        }
    }
}

pub(crate) fn decode_error_to_outcome(e: DecodeError, fallback_seq: u64) -> SessionOutcome {
    match e {
        DecodeError::EnvelopeMacFailed => SessionOutcome::EnvelopeMacFailed { session_seq: fallback_seq },
        DecodeError::WireVersionUnsupported(v) => SessionOutcome::WireVersionUnsupported { received: v },
        DecodeError::LaneUnknown(v) => SessionOutcome::LaneUnknown { received: v },
        DecodeError::ReservedBitSet(f) => SessionOutcome::ReservedBitSet { flags: f },
        DecodeError::SequenceNonMonotonic { expected, received } => {
            SessionOutcome::SequenceNonMonotonic { expected, received }
        }
        DecodeError::FrameTooLarge { lane, body_len, .. } => {
            SessionOutcome::FrameTooLarge { lane, body_len }
        }
        DecodeError::FrameMalformed { lane, body_len, .. } => {
            SessionOutcome::FrameMalformed { lane, body_len }
        }
        DecodeError::HeaderMacFailed => SessionOutcome::HeaderMacFailed { session_seq: fallback_seq },
        // A packet of an epoch this end holds no keys for is one it
        // cannot open: the same end as one that does not open.
        DecodeError::AeadVerificationFailed | DecodeError::UnknownEpoch { .. } => {
            SessionOutcome::AeadVerificationFailed { session_seq: fallback_seq }
        }
        DecodeError::BodyTooShort { lane, .. } => {
            SessionOutcome::FrameMalformed { lane, body_len: 0 }
        }
        DecodeError::ReplayDetected { session_seq } => {
            SessionOutcome::ReplayDetected { session_seq }
        }
    }
}

// ── Local stop ──────────────────────────────────────────────────

/// Stops a connection's read task from another thread.
#[derive(Debug, Clone)]
pub struct ReadHalt {
    stream: Arc<UnixStream>,
    requested: Arc<AtomicBool>,
}

impl ReadHalt {
    #[must_use]
    pub fn new(stream: Arc<UnixStream>) -> Self {
        Self { stream, requested: Arc::new(AtomicBool::new(false)) }
    }

    /// Mark the end as local, then shut the socket's read side: the read
    /// task's pending read completes with end of stream. Idempotent.
    pub fn halt(&self) {
        self.requested.store(true, Ordering::Release);
        if let Err(error) = self.stream.shutdown(std::net::Shutdown::Read) {
            // NotConnected: the peer already closed; the reader sees EOF.
            tracing::debug!(%error, "read halt: shutdown of the read side failed");
        }
    }

    /// The outcome of end of stream: a local close after [`Self::halt`],
    /// the connection lost otherwise.
    #[must_use]
    pub fn end_of_stream(&self) -> SessionOutcome {
        if self.requested.load(Ordering::Acquire) {
            SessionOutcome::Closed { peer_initiated: false }
        } else {
            SessionOutcome::ConnectionLost
        }
    }
}

// ── The shared inbound path ─────────────────────────────────────

/// Why a read task stops.
#[derive(Debug)]
pub(crate) enum ReadEnd {
    /// The session ended; the Control lane is told why.
    Outcome(SessionOutcome),
    /// A lane task has exited: the session is already ending.
    LaneClosed,
}

/// The buffer a packet's body is received into
/// ([`InboundPath::body_buffer`]). A read task appends what it reads to
/// the buffer's spare capacity: the buffer is never zeroed first, and its
/// length is always the bytes received so far.
pub(crate) enum Body {
    /// A frame opened on the read task; the buffer becomes its plaintext.
    Inline(Vec<u8>),
    /// A bulk chunk, opened on the decrypt pool in this pooled buffer.
    Bulk(WireBuf),
}

impl Body {
    /// What is left of the buffer after the bytes received so far, for
    /// the next read to write; [`Self::advance`] then counts what it
    /// wrote as received. The buffer was made with room for the whole
    /// body and is not grown, so this does not move between the two.
    pub fn spare_capacity_mut(&mut self) -> &mut [MaybeUninit<u8>] {
        match self {
            Self::Inline(buffer) => buffer.spare_capacity_mut(),
            Self::Bulk(pooled) => pooled.spare_capacity_mut(),
        }
    }

    /// Count the first `read` bytes of the spare capacity as received.
    ///
    /// # Safety
    ///
    /// A read wrote those bytes since [`Self::spare_capacity_mut`] gave
    /// them out, and `read` is no more than it gave.
    #[allow(unsafe_code)]
    pub unsafe fn advance(&mut self, read: usize) {
        match self {
            // SAFETY: the caller's: the bytes were written and lie within
            // the buffer's capacity.
            Self::Inline(buffer) => unsafe { buffer.set_len(buffer.len() + read) },
            // SAFETY: the caller's, as `WireBuf::advance` asks it.
            Self::Bulk(pooled) => unsafe { pooled.advance(read) },
        }
    }

    /// How many bytes have been received.
    #[must_use]
    pub fn len(&self) -> usize {
        match self {
            Self::Inline(buffer) => buffer.len(),
            Self::Bulk(pooled) => pooled.len(),
        }
    }
}

/// Everything a read task turns packets into delivered frames with.
pub(crate) struct InboundPath {
    decoder: FrameDecoder,
    bulk_receiver: BulkReceiver,
    bulk_threshold: u32,
    counters: Arc<BulkCounters>,
    /// What this task has read and is in the middle of, for the heartbeat.
    progress: IoProgress,
    epoch_gate: EpochGate,
    lanes: LaneInboundChannels,
    /// Frames for a lane whose channel was full, per lane (`slot`).
    overflow: [VecDeque<VerifiedFrame>; 4],
    /// This task's wake. Wanted exactly while the task holds frames for a
    /// full lane or is waiting on it.
    wake: Arc<ReadWake>,
}

/// A lane's overflow slot.
fn slot(lane: Lane) -> usize {
    match lane {
        Lane::Control => 0,
        Lane::Data => 1,
        Lane::Audit => 2,
        Lane::Handoff => 3,
    }
}

impl InboundPath {
    pub fn new(
        decoder: FrameDecoder,
        bulk_receiver: BulkReceiver,
        bulk_threshold: u32,
        counters: Arc<BulkCounters>,
        progress: IoProgress,
        epoch_gate: EpochGate,
        lanes: LaneInboundChannels,
        wake: Arc<ReadWake>,
    ) -> Self {
        Self {
            decoder, bulk_receiver, bulk_threshold, counters, progress, epoch_gate, lanes,
            overflow: Default::default(),
            wake,
        }
    }

    /// This task's wake, for the task to wait on with its socket.
    pub fn wake(&self) -> &ReadWake {
        &self.wake
    }

    /// Wait, reading nothing, until `ready` yields; whether it had to be
    /// waited for. The one wait of a read task that cannot go on
    /// (`io::wake`): the wake is wanted before `ready` is tried again, so
    /// whatever makes it yield after that raises it. Held frames keep
    /// moving meanwhile. Afterwards the wake is wanted only if frames are
    /// still held.
    fn wait_until<T>(&mut self, mut ready: impl FnMut(&mut Self) -> Option<T>) -> (T, bool) {
        let mut waited = false;
        let yielded = loop {
            if let Some(yielded) = ready(self) {
                break yielded;
            }
            self.wake.want(true);
            if let Some(yielded) = ready(self) {
                break yielded;
            }
            waited = true;
            self.wake.wait();
            self.drain_overflow();
        };
        self.wake.want(self.has_overflow());
        (yielded, waited)
    }

    /// The read task runs on the calling thread: called once, by the task,
    /// as it starts.
    pub fn started(&self) {
        self.progress.reading_on_this_thread();
    }

    /// A read returned `bytes` (more than none): the peer is alive,
    /// whatever they turn out to be part of. A read task calls this for
    /// every such read, so a large body arriving slowly counts throughout
    /// its arrival.
    pub fn received(&self, bytes: usize) {
        self.progress.received(bytes);
    }

    fn sender(&self, lane: Lane) -> &tokio::sync::mpsc::Sender<VerifiedFrame> {
        match lane {
            Lane::Control => &self.lanes.control_tx,
            Lane::Data => &self.lanes.data_tx,
            Lane::Audit => &self.lanes.audit_tx,
            Lane::Handoff => &self.lanes.handoff_tx,
        }
    }

    /// A rotation frame was delivered to the Control lane: read nothing
    /// further until that lane has answered for it (`io::epoch_gate`), and
    /// install the keys it answers with. Held frames keep moving meanwhile,
    /// the rotation frame among them when its lane's channel was full.
    fn await_rotation(&mut self) -> Result<(), ReadEnd> {
        let (answer, _) = self.wait_until(|path| match path.epoch_gate.take() {
            Answer::Pending => None,
            Answer::Given(install) => Some(Ok(install)),
            Answer::Closed => Some(Err(ReadEnd::LaneClosed)),
        });
        if let Some(install) = answer? {
            self.decoder.install_epoch_keys(install.epoch, install.keys);
            tracing::info!(epoch = install.epoch, "read task: epoch keys installed");
        }
        Ok(())
    }

    /// Verify a packet's envelope (EMAC, then the replay filter) before any
    /// of its fields is used.
    ///
    /// # Errors
    ///
    /// The session's outcome when the envelope is refused.
    pub fn envelope(&mut self, envelope: &[u8; ENVELOPE_LEN]) -> Result<EnvelopeInfo, SessionOutcome> {
        let verified = self.decoder.verify_envelope(envelope).map_err(|error| {
            if matches!(error, DecodeError::ReplayDetected { .. }) {
                self.counters.replay_rejections.fetch_add(1, Ordering::Relaxed);
            }
            tracing::error!(?error, "read task: envelope refused");
            decode_error_to_outcome(error, 0)
        })?;
        tracing::trace!(session_seq = verified.session_seq, lane = ?verified.lane, body_len = verified.body_len, "read task: envelope verified");
        self.progress.packet_arriving(verified.session_seq, verified.body_len);
        Ok(verified)
    }

    /// The buffer the body of the packet `info` describes is received
    /// into: empty, with room for all of it. A large Data lane body gets a
    /// buffer of the receive pool, resident already, which the bulk
    /// receiver opens it in; with none free the read task waits its turn
    /// for one and reads nothing ([`Self::held_back`]). Any other body gets a
    /// buffer of its own, which becomes its frame's plaintext.
    ///
    /// # Errors
    ///
    /// `LaneClosed` when the Data lane ended while a pooled buffer was
    /// waited for.
    pub fn body_buffer(&mut self, info: &EnvelopeInfo) -> Result<Body, ReadEnd> {
        let len = info.body_len as usize;
        let body = if info.lane == Lane::Data && info.body_len >= self.bulk_threshold {
            use std::future::Future;
            use std::task::{Context, Poll, Waker};

            // This task's turn in the pool's one queue of takers: asked
            // for once, kept until it comes, and announced by the wake.
            let (buffers, class) = self.bulk_receiver.buffers();
            let woken = Waker::from(Arc::clone(&self.wake));
            let mut turn = std::pin::pin!(buffers.acquire(len, class));
            let (buffer, _) = self.held_back(|_| match turn.as_mut().poll(&mut Context::from_waker(&woken)) {
                Poll::Ready(buffer) => Some(buffer),
                Poll::Pending => None,
            })?;
            Body::Bulk(buffer)
        } else {
            Body::Inline(Vec::with_capacity(len))
        };
        self.progress.body_buffer_ready();
        Ok(body)
    }

    /// Wait for what `take` yields, and whether it had to be waited for.
    /// The read task reads nothing meanwhile, which holds the sender back
    /// through the socket; the wait is recorded for the heartbeat, which
    /// does not take this end's own pause for the peer's silence.
    ///
    /// # Errors
    ///
    /// `LaneClosed` when the Data lane, which frees what is waited for,
    /// has ended.
    fn held_back<T>(&mut self, mut take: impl FnMut(&Self) -> Option<T>) -> Result<(T, bool), ReadEnd> {
        let (taken, waited) = self.wait_until(|path| {
            if let Some(taken) = take(path) {
                return Some(Ok(taken));
            }
            if path.lanes.data_tx.is_closed() {
                return Some(Err(ReadEnd::LaneClosed));
            }
            // Not yet: from here until it yields, this end is the one
            // holding the session back.
            path.progress.waiting_for_admission(true);
            None
        });
        self.progress.waiting_for_admission(false);
        taken.map(|taken| (taken, waited))
    }

    /// Take a whole packet whose envelope `envelope` verified as `info`
    /// and whose body was received into `body` ([`Self::body_buffer`]):
    /// hand a bulk body to the bulk receiver, or open an inline one and
    /// deliver its frame to its processing lane. The body's buffer moves
    /// on with it; nothing of it is copied.
    ///
    /// # Errors
    ///
    /// `Outcome` when the body does not decode; `LaneClosed` when the
    /// frame's lane task has exited.
    pub fn packet(
        &mut self,
        envelope: &[u8; ENVELOPE_LEN],
        info: EnvelopeInfo,
        body: Body,
    ) -> Result<(), ReadEnd> {
        let frame_len = (ENVELOPE_LEN + body.len()) as u64;
        self.counters.record_received(1, frame_len);
        self.progress.packet_taken();

        let body = match body {
            Body::Inline(body) => body,
            Body::Bulk(body) => {
                let admitted = self.admit(&info, frame_len)?;
                let keys = self.decoder.keys_of(info.key_epoch()).map_err(|error| {
                    ReadEnd::Outcome(decode_error_to_outcome(error, info.session_seq))
                })?;
                tracing::trace!(session_seq = info.session_seq, frame_len, "read task: bulk packet dispatched");
                self.bulk_receiver.dispatch(admitted, info, *envelope, Arc::clone(keys), body);
                return Ok(());
            }
        };

        // The link is of the packet as it arrived: taken before the open
        // overwrites the ciphertext.
        let audit_link = crate::v4::audit::chain::LinkInput::of_frame(&info, envelope, &body);
        let decoded = self.decoder.decode_body(envelope, &info, body).map_err(|error| {
            if matches!(error, DecodeError::AeadVerificationFailed) {
                self.counters.aead_failures.fetch_add(1, Ordering::Relaxed);
            }
            ReadEnd::Outcome(decode_error_to_outcome(error, info.session_seq))
        })?;
        let frame_type = crate::v4::io::control_loop::identify(decoded.header.as_ref(), &decoded.plaintext);
        let frame = VerifiedFrame {
            envelope_bytes: *envelope,
            envelope: decoded.envelope,
            frame_type,
            header: decoded.header,
            plaintext: decoded.plaintext,
            audit_link,
        };
        let rotation = frame.is_rotation();
        self.deliver(frame.processing_lane(), frame)?;
        if rotation { self.await_rotation() } else { Ok(()) }
    }

    /// Wait until the bulk packet `info` describes, `frame_len` bytes on
    /// the wire, has a place in the decrypt pipeline and its bytes fit the
    /// session's pending-bytes budget. The read task reads nothing while
    /// it waits, which holds the sender back through the socket; held
    /// frames keep moving. Nothing read is ever shed: the stream is
    /// reliable, so a packet read and dropped would be lost for good.
    ///
    /// # Errors
    ///
    /// `Outcome` for a packet larger than the whole budget; `LaneClosed`
    /// when the Data lane, which frees both, has ended.
    fn admit(&mut self, info: &EnvelopeInfo, frame_len: u64) -> Result<crate::v4::bulk::recv::Admitted, ReadEnd> {
        if frame_len > self.bulk_receiver.budget() {
            return Err(ReadEnd::Outcome(SessionOutcome::FrameTooLarge { lane: info.lane, body_len: info.body_len }));
        }
        let (admitted, waited) = self.held_back(|path| path.bulk_receiver.try_admit(frame_len))?;
        if waited {
            self.counters.memory_pressure_waits.fetch_add(1, Ordering::Relaxed);
        }
        Ok(admitted)
    }

    /// Deliver `frame` to `lane`, behind any frames already held for it.
    fn deliver(&mut self, lane: Lane, frame: VerifiedFrame) -> Result<(), ReadEnd> {
        let held = &self.overflow[slot(lane)];
        if !held.is_empty() {
            self.hold(lane, frame);
            return Ok(());
        }
        match self.sender(lane).try_send(frame) {
            Ok(()) => Ok(()),
            Err(tokio::sync::mpsc::error::TrySendError::Full(frame)) => {
                self.hold(lane, frame);
                Ok(())
            }
            // The lane has ended, so the session is ending, for the reason
            // the lane that ended it gave and logged (`lane::LaneEnd`, the
            // Control lane's `gone`). A frame read after that is no fault
            // of this task's and none of the peer's: as `drain_overflow`
            // drops a held one, this one is not delivered.
            Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => {
                tracing::debug!(?lane, "read task: frame for a lane that has ended, not delivered");
                Err(ReadEnd::LaneClosed)
            }
        }
    }

    fn hold(&mut self, lane: Lane, frame: VerifiedFrame) {
        // Wanted from the first frame held: the lane raises the wake with
        // every frame it takes, and the task drains again when woken.
        self.wake.want(true);
        let held = &mut self.overflow[slot(lane)];
        held.push_back(frame);
        if held.len() == OVERFLOW_WARN_THRESHOLD {
            tracing::warn!(?lane, depth = held.len(), "read task: lane channel backpressure — holding frames");
        }
    }

    /// Whether any lane's frames wait in overflow.
    #[must_use]
    pub fn has_overflow(&self) -> bool {
        self.overflow.iter().any(|held| !held.is_empty())
    }

    /// Move held frames into their lanes' channels, in order, as far as
    /// capacity allows. A lane whose task has exited drops its frames.
    /// Called after every batch of input and whenever the wake is raised:
    /// the wake stays wanted while frames are held, so room made after
    /// this returns raises it.
    pub fn drain_overflow(&mut self) {
        for lane in Lane::ALL.iter().copied() {
            while let Some(frame) = self.overflow[slot(lane)].pop_front() {
                match self.sender(lane).try_send(frame) {
                    Ok(()) => {}
                    Err(tokio::sync::mpsc::error::TrySendError::Full(frame)) => {
                        self.overflow[slot(lane)].push_front(frame);
                        break;
                    }
                    Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => {
                        self.overflow[slot(lane)].clear();
                        break;
                    }
                }
            }
        }
        if !self.has_overflow() {
            self.wake.want(false);
        }
    }

    /// End the read task: leave the Control lane why it stopped, then
    /// close every lane's channel. The reason is left first, so a lane
    /// that finds its channel closed finds the reason there. Frames held
    /// for a lane whose channel had no room are moved on first, waiting
    /// on the lanes for the room: no frame read is lost with the task.
    pub fn finish(mut self, end: ReadEnd) {
        // A lane that has ended takes no more: its frames are dropped by
        // `drain_overflow`, so this ends.
        self.wait_until(|path| {
            path.drain_overflow();
            (!path.has_overflow()).then_some(())
        });
        if let ReadEnd::Outcome(outcome) = end {
            if self.lanes.ended.send(outcome).is_err() {
                tracing::debug!("read task: Control lane closed, end reason not delivered");
            }
        }
    }
}

// ── The blocking read task ──────────────────────────────────────

/// Read packets from `stream` until end of stream, a refused packet or
/// [`ReadHalt::halt`]. Runs on its own OS thread, and holds the socket
/// until it exits.
pub(crate) fn run(stream: Arc<UnixStream>, path: InboundPath, halt: ReadHalt) {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        let mut path = path;
        let end = run_inner(&stream, &mut path, &halt);
        path.finish(end);
    }));
    if let Err(payload) = result {
        crate::v4::io::abort_on_panic("read task", &*payload);
    }
}

fn run_inner(stream: &UnixStream, path: &mut InboundPath, halt: &ReadHalt) -> ReadEnd {
    path.started();
    let reader = Reader { stream };
    let mut envelope = [0u8; ENVELOPE_LEN];
    loop {
        if let Err(end) = reader.fill(&mut envelope, path, halt) {
            return end;
        }
        let info = match path.envelope(&envelope) {
            Ok(verified) => verified,
            Err(outcome) => return ReadEnd::Outcome(outcome),
        };
        let mut body = match path.body_buffer(&info) {
            Ok(body) => body,
            Err(end) => return end,
        };
        if let Err(end) = reader.append(&mut body, info.body_len as usize, path, halt) {
            return end;
        }
        if let Err(end) = path.packet(&envelope, info, body) {
            return end;
        }
        path.drain_overflow();
    }
}

/// Exact reads that keep held frames moving.
struct Reader<'a> {
    stream: &'a UnixStream,
}

impl Reader<'_> {
    /// Before a read, while frames are held for a full lane: wait for the
    /// socket and the wake together. A lane taking a frame raises the
    /// wake; the held frames move on and the wait resumes. With no frames
    /// held the read itself is the wait.
    fn ready(&self, path: &mut InboundPath) {
        use std::os::fd::AsFd;

        use crate::v4::io::wake::Ready;
        while path.has_overflow() {
            match path.wake().wait_or(self.stream.as_fd()) {
                Ready::Raised => path.drain_overflow(),
                Ready::Other => return,
            }
        }
    }

    /// Fill `buf`, keeping held frames moving ([`Self::ready`]).
    fn fill(&self, buf: &mut [u8], path: &mut InboundPath, halt: &ReadHalt) -> Result<(), ReadEnd> {
        use std::io::{ErrorKind, Read};
        let mut stream = self.stream;
        let mut filled = 0;
        while filled < buf.len() {
            self.ready(path);
            match stream.read(&mut buf[filled..]) {
                Ok(0) => return Err(ReadEnd::Outcome(halt.end_of_stream())),
                Ok(read) => {
                    filled += read;
                    path.received(read);
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => return Err(failed(&error)),
            }
        }
        Ok(())
    }

    /// Append to `buf` until it holds `len` bytes, reading into its spare
    /// capacity: nothing is zeroed first. Held frames keep moving as in
    /// [`Self::fill`].
    #[allow(unsafe_code)]
    fn append(&self, body: &mut Body, len: usize, path: &mut InboundPath, halt: &ReadHalt) -> Result<(), ReadEnd> {
        use std::os::fd::AsRawFd;
        while body.len() < len {
            self.ready(path);
            let wanted = len - body.len();
            let room = body.spare_capacity_mut();
            assert!(room.len() >= wanted, "a body buffer has room for its whole body");
            // SAFETY: `room` is `wanted` or more writable bytes owned by
            // `body`, which is not touched while the call runs; the kernel
            // writes at most `wanted` of them.
            let read = unsafe { libc::read(self.stream.as_raw_fd(), room.as_mut_ptr().cast(), wanted) };
            match usize::try_from(read) {
                Ok(0) => return Err(ReadEnd::Outcome(halt.end_of_stream())),
                Ok(read) => {
                    // SAFETY: the kernel wrote `read` bytes, at most
                    // `wanted`, at the start of the spare capacity.
                    unsafe { body.advance(read) };
                    path.received(read);
                }
                Err(_) => {
                    let error = std::io::Error::last_os_error();
                    if error.kind() != std::io::ErrorKind::Interrupted {
                        return Err(failed(&error));
                    }
                }
            }
        }
        Ok(())
    }
}

fn failed(error: &std::io::Error) -> ReadEnd {
    ReadEnd::Outcome(SessionOutcome::read_failed(error))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The peer's end of the socket gone is the connection lost, to a read
    /// and to a write alike; any other error is its own task's failure.
    #[test]
    fn the_peers_end_gone_is_the_connection_lost_whichever_task_meets_it() {
        for gone in [libc::EPIPE, libc::ECONNRESET] {
            let error = std::io::Error::from_raw_os_error(gone);
            assert!(matches!(SessionOutcome::read_failed(&error), SessionOutcome::ConnectionLost), "read, errno {gone}");
            assert!(matches!(SessionOutcome::write_failed(&error), SessionOutcome::ConnectionLost), "write, errno {gone}");
        }
        let other = std::io::Error::from_raw_os_error(libc::EIO);
        assert!(matches!(SessionOutcome::read_failed(&other), SessionOutcome::SubstrateReadFailed { .. }));
        assert!(matches!(SessionOutcome::write_failed(&other), SessionOutcome::SubstrateWriteFailed { .. }));
    }
}
