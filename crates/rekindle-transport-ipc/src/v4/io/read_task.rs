//! The inbound path every read task shares, and the blocking read task of
//! the Unix targets without io_uring.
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
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::v4::bulk::counters::BulkCounters;
use crate::v4::bulk::recv::BulkReceiver;
use crate::v4::codec::envelope::EnvelopeInfo;
use crate::v4::io::control_loop::{LaneInboundChannels, ReadSignal, VerifiedFrame};
use crate::v4::io::progress::IoProgress;
use crate::v4::io::decode::{DecodeError, FrameDecoder};
use crate::v4::io::epoch_gate::{Answer, EpochGate};
use crate::v4::io::wake::ReadWake;
use crate::v4::wire::constants::ENVELOPE_LEN;
use crate::v4::wire::failure::FailureCode;
use crate::v4::wire::frame_kind::{AuditKind, FrameType};
use crate::v4::wire::lane::Lane;

/// Overflow depth at which a lane's backpressure is logged.
const OVERFLOW_WARN_THRESHOLD: usize = 64;

#[derive(Debug)]
pub enum SessionOutcome {
    Closed { peer_initiated: bool },
    HeartbeatTimeout { last_ping_at: u64 },
    EnvelopeMacFailed { session_seq: u64 },
    HeaderMacFailed { session_seq: u64 },
    AeadVerificationFailed { session_seq: u64 },
    AuditChainDivergence { checkpoint_seq: u64 },
    SubstrateReadFailed { detail: String },
    ConnectionLost,
    QuiescenceTimeout { duration_ms: u64 },
    RotationTimeout,
    /// The peer ended the session with a CHANNEL_ERROR.
    ChannelError { code: crate::v4::wire::failure::FailureCode, message: String },
    /// A frame's effect that keeps the audit chain or the keys consistent
    /// could not be applied (`HandlerError::is_session_fatal`).
    HandlerFatal { code: crate::v4::wire::failure::FailureCode, detail: String },
    DrainTimeout { local_goodbye_sent: bool, peer_goodbye_received: bool, active_streams: usize },
    NonceExhausted,
    WireVersionUnsupported { received: u8 },
    LaneUnknown { received: u8 },
    ReservedBitSet { flags: u16 },
    SequenceNonMonotonic { expected: u64, received: u64 },
    FrameTooLarge { lane: Lane, body_len: u32 },
    FrameMalformed { lane: Lane, body_len: u32 },
    ReplayDetected { session_seq: u64 },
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
        DecodeError::AeadVerificationFailed => {
            SessionOutcome::AeadVerificationFailed { session_seq: fallback_seq }
        }
        DecodeError::BodyTooShort { lane, .. } => {
            SessionOutcome::FrameMalformed { lane, body_len: 0 }
        }
        DecodeError::ReplayDetected { session_seq } => {
            SessionOutcome::ReplayDetected { session_seq }
        }
        DecodeError::UnknownEpoch { .. } => {
            SessionOutcome::AeadVerificationFailed { session_seq: fallback_seq }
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
    Bulk(crate::v4::bulk::pool::WireBuf),
}

impl Body {
    /// The buffer, to append received bytes to.
    pub fn buffer(&mut self) -> &mut Vec<u8> {
        match self {
            Self::Inline(buffer) => buffer,
            Self::Bulk(pooled) => pooled.inner_mut(),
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
    overflow: [VecDeque<ReadSignal>; 4],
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

    fn sender(&self, lane: Lane) -> &tokio::sync::mpsc::Sender<ReadSignal> {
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
        // A replay's packets are verified here, where the keys are: an
        // unverified one would put a link the peer never sent in the chain.
        let replayed = match frame_type {
            Ok(FrameType::Audit(AuditKind::Replay)) => {
                let payload = &decoded.plaintext[crate::v4::wire::outbound::CLASS_AND_KIND_LEN..];
                let links = crate::v4::audit::replay::verified_links(payload, &self.decoder).map_err(|refused| {
                    tracing::error!(%refused, session_seq = info.session_seq, "read task: replay refused");
                    ReadEnd::Outcome(SessionOutcome::HandlerFatal {
                        code: FailureCode::AuditReplayGraftingFailed,
                        detail: refused.to_string(),
                    })
                })?;
                Some(links.into())
            }
            Ok(_) | Err(_) => None,
        };
        let frame = VerifiedFrame {
            envelope_bytes: *envelope,
            envelope: decoded.envelope,
            frame_type,
            replayed,
            header: decoded.header,
            plaintext: decoded.plaintext,
            audit_link,
        };
        let rotation = frame.is_rotation();
        self.deliver(frame.processing_lane(), ReadSignal::Frame(frame))?;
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

    /// Deliver `signal` to `lane`, behind any frames already held for it.
    fn deliver(&mut self, lane: Lane, signal: ReadSignal) -> Result<(), ReadEnd> {
        let held = &self.overflow[slot(lane)];
        if !held.is_empty() {
            self.hold(lane, signal);
            return Ok(());
        }
        match self.sender(lane).try_send(signal) {
            Ok(()) => Ok(()),
            Err(tokio::sync::mpsc::error::TrySendError::Full(signal)) => {
                self.hold(lane, signal);
                Ok(())
            }
            Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => {
                tracing::error!(?lane, "read task: lane task exited — channel closed");
                Err(ReadEnd::LaneClosed)
            }
        }
    }

    fn hold(&mut self, lane: Lane, signal: ReadSignal) {
        // Wanted from the first frame held: the lane raises the wake with
        // every frame it takes, and the task drains again when woken.
        self.wake.want(true);
        let held = &mut self.overflow[slot(lane)];
        held.push_back(signal);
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
            while let Some(signal) = self.overflow[slot(lane)].pop_front() {
                match self.sender(lane).try_send(signal) {
                    Ok(()) => {}
                    Err(tokio::sync::mpsc::error::TrySendError::Full(signal)) => {
                        self.overflow[slot(lane)].push_front(signal);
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

    /// Tell the Control lane why the read task stopped. Blocks until the
    /// Control lane takes it: the reason must arrive, and no frame is read
    /// after it.
    pub fn finish(&self, end: ReadEnd) {
        if let ReadEnd::Outcome(outcome) = end {
            if self.lanes.control_tx.blocking_send(ReadSignal::Finished(outcome)).is_err() {
                tracing::debug!("read task: Control lane closed, end reason not delivered");
            }
        }
    }
}

// ── The blocking read task ──────────────────────────────────────

/// Read packets from `stream` until end of stream, a refused packet or
/// [`ReadHalt::halt`]. Runs on its own OS thread.
#[cfg(not(target_os = "linux"))]
pub(crate) fn run(stream: Arc<UnixStream>, path: InboundPath, halt: ReadHalt) {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut path = path;
        let end = run_inner(&stream, &mut path, &halt);
        path.finish(end);
    }));
    if let Err(payload) = result {
        crate::v4::io::abort_on_panic("read task", &*payload);
    }
}

#[cfg(not(target_os = "linux"))]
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
        if let Err(end) = reader.append(body.buffer(), info.body_len as usize, path, halt) {
            return end;
        }
        if let Err(end) = path.packet(&envelope, info, body) {
            return end;
        }
        path.drain_overflow();
    }
}

/// Exact reads that keep held frames moving.
#[cfg(not(target_os = "linux"))]
struct Reader<'a> {
    stream: &'a UnixStream,
}

#[cfg(not(target_os = "linux"))]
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
                Err(error) => return Err(failed(error)),
            }
        }
        Ok(())
    }

    /// Append to `buf` until it holds `len` bytes, reading into its spare
    /// capacity: nothing is zeroed first. Held frames keep moving as in
    /// [`Self::fill`].
    #[allow(unsafe_code)]
    fn append(&self, buf: &mut Vec<u8>, len: usize, path: &mut InboundPath, halt: &ReadHalt) -> Result<(), ReadEnd> {
        use std::os::fd::AsRawFd;
        while buf.len() < len {
            self.ready(path);
            let wanted = len - buf.len();
            let room = buf.spare_capacity_mut();
            assert!(room.len() >= wanted, "a body buffer has room for its whole body");
            // SAFETY: `room` is `wanted` or more writable bytes owned by
            // `buf`, which is not touched while the call runs; the kernel
            // writes at most `wanted` of them.
            let read = unsafe { libc::read(self.stream.as_raw_fd(), room.as_mut_ptr().cast(), wanted) };
            match usize::try_from(read) {
                Ok(0) => return Err(ReadEnd::Outcome(halt.end_of_stream())),
                Ok(read) => {
                    // SAFETY: the kernel wrote `read` bytes, at most
                    // `wanted`, at the start of the spare capacity.
                    unsafe { buf.set_len(buf.len() + read) };
                    path.received(read);
                }
                Err(_) => {
                    let error = std::io::Error::last_os_error();
                    if error.kind() != std::io::ErrorKind::Interrupted {
                        return Err(failed(error));
                    }
                }
            }
        }
        Ok(())
    }
}

#[cfg(not(target_os = "linux"))]
fn failed(error: std::io::Error) -> ReadEnd {
    ReadEnd::Outcome(SessionOutcome::SubstrateReadFailed { detail: error.to_string() })
}
