//! Outbound frame types — the interface between handlers and the encoder.
//!
//! `OutboundFrame` is the typed representation of a frame queued for
//! outbound delivery. Handlers push these; the lane task's drain loop
//! encodes and routes them to the write task.
//!
//! A frame's payload is written once, by its codec, into the buffer that
//! becomes its packet ([`Payload`]): the encoder fills in what precedes it
//! and seals it where it lies.
//!
//! `ControlCommand` is what the Control lane is asked to do in order with
//! the frames it sends: send a frame and confirm it, or rotate the keys.

use std::num::NonZeroU64;
use std::sync::Arc;
use std::time::Duration;

use uuid::Uuid;
use zeroize::Zeroize;

use crate::v4::codec::channel::error::Cause;
use crate::v4::codec::{CodecError, Detail};
use crate::v4::stream::inbound::Announced;
use crate::v4::stream::resume::Held;
use crate::v4::wire::clearance::Clearance;
use crate::v4::wire::constants::{AEAD_TAG_LEN, ENVELOPE_LEN, STREAM_HEADER_LEN};
use crate::v4::wire::failure::FailureCode;
use crate::v4::wire::frame_kind::{
    AuditKind, ChannelKind, DatagramKind, FrameType, HandoffKind, StreamKind,
};
use crate::v4::wire::lane::Lane;

/// The class and kind bytes that lead a frame without a stream header.
pub const CLASS_AND_KIND_LEN: usize = 2;

/// What precedes the payload in the packet of a frame without a stream
/// header: the envelope, then the class and kind bytes.
pub const PLAIN_HEADROOM: usize = ENVELOPE_LEN + CLASS_AND_KIND_LEN;

/// What precedes the payload in a stream frame's packet: the envelope,
/// then the stream header.
pub const STREAM_HEADROOM: usize = ENVELOPE_LEN + STREAM_HEADER_LEN;

/// The payload of a frame without a stream header.
pub type PlainPayload = Payload<PLAIN_HEADROOM>;

/// The payload of a stream frame.
pub type StreamPayload = Payload<STREAM_HEADROOM>;

/// Payload capacity a buffer starts with: most control frames fit it.
const INITIAL_PAYLOAD_CAPACITY: usize = 256;

/// A frame's payload, in the buffer that becomes its packet: `HEADROOM`
/// bytes the encoder fills in, then the payload, with room after it for
/// the AEAD tag. It derefs to the payload.
///
/// The payload is plaintext until the encoder seals it where it lies. A
/// payload dropped unsealed (its frame refused, or still queued when its
/// session ended) is scrubbed: what an application sends may be a secret,
/// and is not left in memory the allocator hands out again.
pub struct Payload<const HEADROOM: usize> {
    packet: Vec<u8>,
}

impl<const HEADROOM: usize> Drop for Payload<HEADROOM> {
    fn drop(&mut self) {
        // Empty once the encoder has taken the buffer.
        self.packet.zeroize();
    }
}

impl<const HEADROOM: usize> Payload<HEADROOM> {
    /// The payload `write` appends to the buffer it is given.
    #[must_use]
    pub fn write(write: impl FnOnce(&mut Vec<u8>)) -> Self {
        let mut packet = Vec::with_capacity(HEADROOM + INITIAL_PAYLOAD_CAPACITY + AEAD_TAG_LEN);
        packet.resize(HEADROOM, 0);
        write(&mut packet);
        // Room for the tag. Growing the buffer in place may move it, and
        // what it moved from would be freed holding the payload: it is
        // moved here, and what it moved from scrubbed.
        if packet.capacity() - packet.len() < AEAD_TAG_LEN {
            let mut roomy = Vec::with_capacity(packet.len() + AEAD_TAG_LEN);
            roomy.extend_from_slice(&packet);
            packet.zeroize();
            packet = roomy;
        }
        Self { packet }
    }

    /// The payload `write` appends to the buffer it is given.
    ///
    /// # Errors
    ///
    /// The error `write` gives; nothing is kept of what it wrote.
    pub fn try_write<E>(write: impl FnOnce(&mut Vec<u8>) -> Result<(), E>) -> Result<Self, E> {
        let mut result = Ok(());
        let payload = Self::write(|buf| result = write(buf));
        result.map(|()| payload)
    }

    /// A frame that carries no payload.
    #[must_use]
    pub fn empty() -> Self {
        Self::write(|_| {})
    }

    /// A payload that is a copy of `bytes`.
    #[must_use]
    pub fn copy_of(bytes: &[u8]) -> Self {
        Self::write(|buf| buf.extend_from_slice(bytes))
    }

    /// The buffer, for the encoder: `HEADROOM` bytes to fill in, then the
    /// payload.
    pub(crate) fn into_packet(mut self) -> Vec<u8> {
        std::mem::take(&mut self.packet)
    }
}

impl<const HEADROOM: usize> std::ops::Deref for Payload<HEADROOM> {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.packet[HEADROOM..]
    }
}

impl<const HEADROOM: usize> std::fmt::Debug for Payload<HEADROOM> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Payload({} bytes)", self.len())
    }
}

/// A frame queued for outbound delivery. Handlers push these;
/// the lane task encodes and writes them.
///
/// Typed enums for kind fields — handlers never use raw u8 wire values.
/// The encoder converts to u8 when serializing to wire bytes.
#[derive(Debug)]
pub enum OutboundFrame {
    Channel { kind: ChannelKind, payload: PlainPayload },
    Datagram { kind: DatagramKind, payload: PlainPayload },
    Data { stream_id: u8, kind: StreamKind, chunk_index: u32, payload: StreamPayload },
    Audit { kind: AuditKind, payload: PlainPayload },
    Handoff { kind: HandoffKind, payload: PlainPayload },
}

impl OutboundFrame {
    /// The frame's type.
    #[must_use]
    pub fn frame_type(&self) -> FrameType {
        match self {
            Self::Channel { kind, .. } => FrameType::Channel(*kind),
            Self::Datagram { kind, .. } => FrameType::Datagram(*kind),
            Self::Data { kind, .. } => FrameType::Stream(*kind),
            Self::Audit { kind, .. } => FrameType::Audit(*kind),
            Self::Handoff { kind, .. } => FrameType::Handoff(*kind),
        }
    }

    /// The lane whose envelope carries the frame.
    #[must_use]
    pub fn lane(&self) -> Lane {
        self.frame_type().wire_lane()
    }

    /// The length of the body the frame's packet carries, as the encoder
    /// seals it (`codec::aead`).
    #[must_use]
    pub fn body_len(&self) -> usize {
        use crate::v4::codec::aead;
        match self {
            Self::Data { payload, .. } => aead::data_body_len(payload.len()),
            Self::Channel { payload, .. }
            | Self::Datagram { payload, .. }
            | Self::Audit { payload, .. }
            | Self::Handoff { payload, .. } => aead::non_data_body_len(CLASS_AND_KIND_LEN + payload.len()),
        }
    }

    /// A CHANNEL_ACK of every delivery through number `through` that was
    /// not refused (`handlers::channel::deliveries`).
    #[must_use]
    pub fn ack(through: u64) -> Self {
        use crate::v4::codec::channel::ack;
        Self::Channel { kind: ChannelKind::Ack, payload: Payload::write(|buf| ack::encode(ack::AckPayload { through }, buf)) }
    }

    /// An AUDIT_QUERY: asks the peer for a checkpoint of its outbound
    /// chain now.
    #[must_use]
    pub fn audit_query() -> Self {
        Self::Audit { kind: AuditKind::Query, payload: Payload::empty() }
    }

    /// How many bytes of payload a datagram built like this one, with
    /// none, carries within its lane's bound: what its builder is given
    /// beyond that is sent as a transfer the datagram names
    /// (`codec::datagram::Body`).
    #[must_use]
    pub fn inline_room(&self) -> usize {
        let max = usize::try_from(*self.lane().body_bounds().end()).unwrap_or(usize::MAX);
        max.saturating_sub(self.body_len())
    }

    /// A DATAGRAM_REQUEST carrying `body` (bytes, or the transfer they
    /// were sent in) as `message_id`, which its sender waits
    /// `reply_timeout` for an answer to (as many milliseconds as the frame
    /// counts, at most).
    #[must_use]
    pub fn request<'body>(
        message_id: Uuid,
        reply_timeout: Duration,
        sender_clearance: Clearance,
        body: impl Into<crate::v4::codec::datagram::Body<'body>>,
    ) -> Self {
        use crate::v4::codec::datagram::request;
        let asked = request::DatagramRequestPayload {
            message_id,
            reply_timeout_ms: u32::try_from(reply_timeout.as_millis()).unwrap_or(u32::MAX),
            sender_clearance,
            body: body.into(),
        };
        Self::Datagram { kind: DatagramKind::Request, payload: Payload::write(|buf| request::encode(&asked, buf)) }
    }

    /// A DATAGRAM_NOTIFY carrying `body` (bytes, or the transfer they were
    /// sent in) as `message_id`.
    #[must_use]
    pub fn notify<'body>(
        message_id: Uuid,
        sender_clearance: Clearance,
        body: impl Into<crate::v4::codec::datagram::Body<'body>>,
    ) -> Self {
        use crate::v4::codec::datagram::notify;
        let told = notify::DatagramNotifyPayload { message_id, sender_clearance, body: body.into() };
        Self::Datagram { kind: DatagramKind::Notify, payload: Payload::write(|buf| notify::encode(&told, buf)) }
    }

    /// A DATAGRAM_REPLY: the application's answer `body` (bytes, or the
    /// transfer they were sent in), with its `status_phase`, to the
    /// request the peer sent as its delivery `request`. An application
    /// answers through the request's own `router::Answer`, which makes
    /// this; the Control lane sends it only for a request it owes an
    /// answer (`handlers::channel::pending_requests`).
    #[must_use]
    pub fn reply<'body>(
        request: std::num::NonZeroU64,
        status_phase: u32,
        body: impl Into<crate::v4::codec::datagram::Body<'body>>,
    ) -> Self {
        use crate::v4::codec::datagram::reply;
        let answer =
            reply::DatagramReplyPayload { message_id: Uuid::now_v7(), delivery: request.get(), status_phase, body: body.into() };
        Self::Datagram { kind: DatagramKind::Reply, payload: Payload::write(|buf| reply::encode(&answer, buf)) }
    }

    /// A DATAGRAM_REJECT: the request the peer sent as its delivery
    /// `request` is not answered, for `reason_code`, with as much of
    /// `detail` as a refusal carries. The requester hears it as it hears
    /// a refusal (`FrameRouter::on_reject`). Made and sent as a reply is
    /// ([`Self::reply`]).
    #[must_use]
    pub fn reject(request: std::num::NonZeroU64, reason_code: FailureCode, detail: &str) -> Self {
        use crate::v4::codec::datagram::reject;
        let refusal = reject::DatagramRejectPayload { reason_code, delivery: request.get(), detail: Detail::of(detail) };
        Self::Datagram { kind: DatagramKind::Reject, payload: Payload::write(|buf| reject::encode(&refusal, buf)) }
    }

    /// A DATAGRAM_PUBLISH: the event `payload` on the topic `topic_hash`,
    /// the topic's `event_seq`th for its subscriber, published at
    /// `published_at_ns`.
    #[must_use]
    pub fn publish(
        topic_hash: [u8; 32],
        event_seq: u32,
        published_at_ns: u64,
        sender_clearance: Clearance,
        payload: &[u8],
    ) -> Self {
        use crate::v4::codec::datagram::publish;
        let event = publish::DatagramPublishPayload {
            message_id: Uuid::now_v7(),
            topic_hash,
            event_seq,
            event_timestamp_ns: published_at_ns,
            sender_clearance,
            application_payload: payload,
        };
        Self::Datagram { kind: DatagramKind::Publish, payload: Payload::write(|buf| publish::encode(&event, buf)) }
    }

    /// A STREAM_OPEN of the transfer `transfer_id` on `stream_id`,
    /// announcing it as `announced` at `clearance_required`.
    #[must_use]
    pub fn stream_open(
        stream_id: u8,
        transfer_id: Uuid,
        announced: Announced,
        clearance_required: Clearance,
    ) -> Self {
        use crate::v4::codec::stream::open;
        let opened = open::StreamOpenPayload { transfer_id, announced, clearance_required };
        Self::Data { stream_id, kind: StreamKind::Open, chunk_index: 0, payload: Payload::write(|buf| open::encode(&opened, buf)) }
    }

    /// A STREAM_REFERENCE offering the transfer `transfer_id` on
    /// `stream_id` by naming its content: `total_bytes` both applications
    /// know by `content_hash`.
    #[must_use]
    pub fn stream_reference(
        stream_id: u8,
        transfer_id: Uuid,
        content_hash: [u8; 32],
        total_bytes: u64,
        sender_clearance: Clearance,
    ) -> Self {
        use crate::v4::codec::stream::reference;
        let offered = reference::StreamReferencePayload { transfer_id, content_hash, total_bytes, sender_clearance };
        Self::Data {
            stream_id,
            kind: StreamKind::Reference,
            chunk_index: 0,
            payload: Payload::write(|buf| reference::encode(&offered, buf)),
        }
    }

    /// A STREAM_NACK refusing the transfer `transfer_id` on `stream_id`
    /// (`None` when the frame refused named none) at chunk `chunk_index`,
    /// with `reason_code` and as much of `detail` as a refusal carries.
    #[must_use]
    pub fn stream_nack(
        stream_id: u8,
        transfer_id: Option<Uuid>,
        chunk_index: u32,
        reason_code: FailureCode,
        detail: &str,
    ) -> Self {
        use crate::v4::codec::stream::nack;
        let refusal = nack::StreamNackPayload { reason_code, transfer_id, rejected_chunk_idx: chunk_index, detail: Detail::of(detail) };
        Self::Data { stream_id, kind: StreamKind::Nack, chunk_index, payload: Payload::write(|buf| nack::encode(&refusal, buf)) }
    }

    /// A CHANNEL_NACK refusing the frame `refused` names with
    /// `reason_code` and as much of `detail` as a refusal carries;
    /// `delivery` is the frame's number when it was a delivery
    /// (`handlers::channel::deliveries`).
    #[must_use]
    pub fn nack(
        delivery: Option<NonZeroU64>,
        refused: Cause,
        reason_code: FailureCode,
        detail: &str,
    ) -> Self {
        use crate::v4::codec::channel::nack;
        let refusal = nack::NackPayload { reason_code, delivery, refused, detail: Detail::of(detail) };
        Self::Channel { kind: ChannelKind::Nack, payload: Payload::write(|buf| nack::encode(&refusal, buf)) }
    }

    /// A STREAM_CANCEL of the transfer `transfer_id` on `stream_id`: its
    /// sender stops sending it. It states none of the sender's progress:
    /// the receiver answers with what it holds (STREAM_HELD), which is
    /// what a resume continues from.
    #[must_use]
    pub fn stream_cancel(stream_id: u8, transfer_id: Uuid) -> Self {
        use crate::v4::codec::stream::cancel;
        let cancelled = cancel::StreamCancelPayload { transfer_id };
        Self::Data { stream_id, kind: StreamKind::Cancel, chunk_index: 0, payload: Payload::write(|buf| cancel::encode(&cancelled, buf)) }
    }

    /// A STREAM_RESET of the transfer `transfer_id` on `stream_id`: its
    /// sender ends it for good, for `reason_code`, and nothing of it is
    /// kept for a resume.
    #[must_use]
    pub fn stream_reset(stream_id: u8, transfer_id: Uuid, reason_code: FailureCode) -> Self {
        use crate::v4::codec::stream::reset;
        let ended = reset::StreamResetPayload { transfer_id, reason_code };
        Self::Data { stream_id, kind: StreamKind::Reset, chunk_index: 0, payload: Payload::write(|buf| reset::encode(&ended, buf)) }
    }

    /// A STREAM_RESUME continuing, on `stream_id`, the transfer
    /// `transfer_id` that was `announced` so at its STREAM_OPEN, from
    /// wherever its receiver says it holds it.
    #[must_use]
    pub fn stream_resume(stream_id: u8, transfer_id: Uuid, announced: Announced) -> Self {
        use crate::v4::codec::stream::resume;
        let continued = resume::StreamResumePayload { transfer_id, announced };
        Self::Data { stream_id, kind: StreamKind::Resume, chunk_index: 0, payload: Payload::write(|buf| resume::encode(&continued, buf)) }
    }

    /// A STREAM_HELD stating what this end holds of the transfer
    /// `transfer_id` on `stream_id`.
    #[must_use]
    pub fn stream_held(stream_id: u8, transfer_id: Uuid, held: Held) -> Self {
        use crate::v4::codec::stream::held as codec;
        let stated = codec::StreamHeldPayload { transfer_id, held };
        Self::Data { stream_id, kind: StreamKind::Held, chunk_index: 0, payload: Payload::write(|buf| codec::encode(&stated, buf)) }
    }

    /// A STREAM_RESUME_DENY: this end does not continue the transfer
    /// `transfer_id` on `stream_id`, for `reason_code`.
    #[must_use]
    pub fn stream_resume_deny(stream_id: u8, transfer_id: Uuid, reason_code: FailureCode) -> Self {
        use crate::v4::codec::stream::resume_deny;
        let denied = resume_deny::StreamResumeDenyPayload { transfer_id, reason_code };
        Self::Data { stream_id, kind: StreamKind::ResumeDeny, chunk_index: 0, payload: Payload::write(|buf| resume_deny::encode(&denied, buf)) }
    }

    /// A CHANNEL_ERROR carrying `code`, the frame it is about (`cause`,
    /// when it is about one) and as much of `message` as an error carries.
    #[must_use]
    pub fn channel_error(
        code: FailureCode,
        cause: Option<Cause>,
        message: &str,
    ) -> Self {
        use crate::v4::codec::channel::error as error_codec;
        let error = error_codec::ErrorPayload { code, cause, message: Detail::of(message) };
        Self::Channel { kind: ChannelKind::ChannelError, payload: Payload::write(|buf| error_codec::encode(&error, buf)) }
    }

    /// A CHANNEL_SUBSCRIBE asking the peer to publish its events on
    /// `topics` (each a topic's hash and name) that pass `conditions`, as
    /// the subscription `subscription_id`.
    ///
    /// # Errors
    ///
    /// `TooLong` for a topic name beyond 65 535 bytes, or more topics or
    /// conditions than their prefixes count.
    pub fn subscribe<'a>(
        subscription_id: Uuid,
        topics: impl Iterator<Item = (&'a [u8; 32], &'a str)>,
        conditions: &[u8],
    ) -> Result<Self, CodecError> {
        use crate::v4::codec::channel::subscribe;
        let request = subscribe::SubscribePayload {
            subscription_id,
            topics: topics.map(|(hash, name)| subscribe::TopicEntry { topic_hash: *hash, topic_string: name.as_bytes() }).collect(),
            conditions,
        };
        Ok(Self::Channel { kind: ChannelKind::Subscribe, payload: Payload::try_write(|buf| subscribe::encode(&request, buf))? })
    }

    /// A CHANNEL_UNSUBSCRIBE ending the subscription `subscription_id`'s
    /// interest in `topics`, or the subscription when none is named.
    ///
    /// # Errors
    ///
    /// `TooLong` for more topics than their prefix counts.
    pub fn unsubscribe(subscription_id: Uuid, topics: &[[u8; 32]]) -> Result<Self, CodecError> {
        use crate::v4::codec::channel::unsubscribe;
        let request = unsubscribe::UnsubscribePayload { subscription_id, topic_hashes: crate::v4::codec::HashList::of(topics) };
        Ok(Self::Channel { kind: ChannelKind::Unsubscribe, payload: Payload::try_write(|buf| unsubscribe::encode(&request, buf))? })
    }

    /// A CHANNEL_REVOKE withdrawing the content `content_hash` names: a
    /// reference to it is no longer to be taken
    /// (`FrameRouter::on_content_revoked`).
    #[must_use]
    pub fn revoke_content(content_hash: [u8; 32]) -> Self {
        use crate::v4::codec::channel::revoke;
        let revoked = revoke::RevokePayload { content_hash };
        Self::Channel { kind: ChannelKind::Revoke, payload: Payload::write(|buf| revoke::encode(&revoked, buf)) }
    }

    /// A CHANNEL_GOODBYE: this end closes the session, for `reason`
    /// (`NoError` for an orderly close), and gives its end `drain` (as
    /// many milliseconds as the frame counts, at most);
    /// `final_session_seq` is this end's sequence as it closes, zero from
    /// an application, which does not hold it. The Control lane that
    /// sends an application's starts this end's own drain
    /// (`config::Deadlines::drain`).
    #[must_use]
    pub fn goodbye(reason: FailureCode, drain: Duration, final_session_seq: u64) -> Self {
        Self::closing(ChannelKind::Goodbye, reason, drain, final_session_seq)
    }

    /// A CHANNEL_GOODBYE_ACK: this end has taken the peer's GOODBYE, at
    /// its own sequence `final_session_seq`.
    #[must_use]
    pub fn goodbye_ack(final_session_seq: u64) -> Self {
        Self::closing(ChannelKind::GoodbyeAck, FailureCode::NoError, Duration::ZERO, final_session_seq)
    }

    /// The two frames of a close share one layout.
    fn closing(kind: ChannelKind, reason: FailureCode, drain: Duration, final_session_seq: u64) -> Self {
        use crate::v4::codec::channel::goodbye;
        let closing = goodbye::GoodbyePayload {
            reason,
            drain_timeout_ms: u32::try_from(drain.as_millis()).unwrap_or(u32::MAX),
            final_session_seq,
        };
        Self::Channel { kind, payload: Payload::write(|buf| goodbye::encode(&closing, buf)) }
    }
}

/// Why a frame was not queued for sending.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendFrameError {
    /// The frame's body is larger than its lane carries. The peer would end
    /// the session on such a packet, so it is refused here and nothing is
    /// sent.
    TooLarge { frame: FrameType, body_len: usize, max: u32 },
    /// The connection holds as many bytes of frames not yet written as
    /// its send window allows (`config::Queues::outbound_bytes`): the
    /// peer, or this end's lanes, are not keeping up with what is sent.
    /// Nothing was queued; the frame may be sent again once the session
    /// has caught up.
    Full,
    /// The connection's lanes have ended.
    Closed,
}

impl std::fmt::Display for SendFrameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooLarge { frame, body_len, max } => {
                write!(f, "{frame:?} body of {body_len} bytes exceeds its lane's {max}")
            }
            Self::Full => f.write_str("the connection's send window is full"),
            Self::Closed => f.write_str("connection closed"),
        }
    }
}

impl std::error::Error for SendFrameError {}

/// Why nothing was taken of the send window or its reserve.
impl From<tokio::sync::TryAcquireError> for SendFrameError {
    fn from(error: tokio::sync::TryAcquireError) -> Self {
        match error {
            tokio::sync::TryAcquireError::NoPermits => Self::Full,
            tokio::sync::TryAcquireError::Closed => Self::Closed,
        }
    }
}

/// The application's way to queue a frame on a connection. Every frame is
/// checked against its lane's body bound before it is queued, so no frame
/// the peer must refuse is ever sealed or takes a session sequence.
///
/// What is bounded is memory: the bytes of the packets of every frame the
/// application has handed the connection and the connection has not yet
/// written (`config::Queues::outbound_bytes`, the connection's send
/// window). A frame is charged its packet's length when it is queued and
/// carries that [`Charge`] through its sealing and its lane's channel to
/// the write task, which gives it back when the packet is written. A
/// caller that may wait, waits for the window ([`Self::send_when_room`]):
/// that is how a peer that reads slowly holds this end's application
/// back. A caller that may not, a router called on one of the
/// connection's own lanes, is refused ([`Self::send`],
/// [`SendFrameError::Full`]): were it to wait there, the lane that frees
/// the window would be the one waiting. Waiters are served in the order
/// they came, and what is freed goes to the first of them until it has
/// all it asked for: a large frame is not overtaken forever by small
/// ones.
///
/// That order would leave a sender that may not wait with nothing while
/// any other waits, however much is free: an application task waiting to
/// send a large frame would have every lane's answer refused. So senders
/// that may not wait have a reserve of their own
/// (`config::Queues::outbound_reserve_bytes`), which no waiter is given.
/// They take from the window while it has room and nobody waits for it,
/// and from the reserve otherwise; `Full` means both are spent.
#[derive(Debug, Clone)]
pub struct OutboundSender {
    tx: tokio::sync::mpsc::UnboundedSender<Queued>,
    window: Arc<tokio::sync::Semaphore>,
    /// For senders that may not wait; never waited on.
    reserve: Arc<tokio::sync::Semaphore>,
}

/// A frame's share of its connection's send window, given back when it
/// is dropped: by the write task once the frame's packet is written, or
/// by whatever drops the frame unsent.
#[derive(Debug)]
pub(crate) struct Charge(tokio::sync::OwnedSemaphorePermit);

/// A frame the application queued, with its share of the send window.
#[derive(Debug)]
pub(crate) struct Queued {
    pub frame: OutboundFrame,
    pub charge: Charge,
}

/// The largest packet any lane carries: the least a send window holds,
/// so that every frame a lane admits can be sent.
const LARGEST_PACKET: u32 = {
    use crate::v4::wire::constants::{
        MAX_BODY_LEN_AUDIT, MAX_BODY_LEN_CONTROL, MAX_BODY_LEN_DATA, MAX_BODY_LEN_HANDOFF,
    };
    let mut largest = MAX_BODY_LEN_CONTROL;
    if MAX_BODY_LEN_DATA > largest {
        largest = MAX_BODY_LEN_DATA;
    }
    if MAX_BODY_LEN_AUDIT > largest {
        largest = MAX_BODY_LEN_AUDIT;
    }
    if MAX_BODY_LEN_HANDOFF > largest {
        largest = MAX_BODY_LEN_HANDOFF;
    }
    largest + ENVELOPE_BYTES
};

/// The envelope's length as a packet's length is counted. No checked
/// conversion runs in a constant, so the bound is asserted beside the
/// cast.
#[expect(clippy::cast_possible_truncation, reason = "asserted, at compile time, to fit")]
const ENVELOPE_BYTES: u32 = {
    assert!(ENVELOPE_LEN <= u32::MAX as usize);
    ENVELOPE_LEN as u32
};

/// The length of the packet of a frame whose body is `body_len` bytes.
pub(crate) const fn packet_len(body_len: u32) -> u32 {
    body_len.saturating_add(ENVELOPE_BYTES)
}

/// A share of a connection's send window large enough for any one frame
/// of a lane ([`OutboundSender::try_reserve`], [`OutboundSender::reserve`]),
/// given back if it is dropped unused. While it is held no other sender
/// has that share: take it when the frame is about to exist and send
/// into it at once, never across a wait for something else.
#[derive(Debug)]
pub struct OutboundRoom<'sender> {
    sender: &'sender OutboundSender,
    lane: Lane,
    charge: Charge,
}

impl OutboundRoom<'_> {
    /// Queue `frame` in the room held.
    ///
    /// # Errors
    ///
    /// `TooLarge` for a body beyond the frame's lane, or for a frame of
    /// a lane other than the one the room was reserved for; `Closed`
    /// when the connection has ended. Nothing is queued and the room is
    /// given back.
    pub fn send(mut self, frame: OutboundFrame) -> Result<(), SendFrameError> {
        let (frame, body_len) = OutboundSender::fitting(frame)?;
        let max = *self.lane.body_bounds().end();
        // The frame keeps its own packet's share; what the room held
        // beyond it is free at once.
        let exact = (frame.lane() == self.lane).then(|| self.charge.0.split(packet_len(body_len) as usize)).flatten();
        let Some(exact) = exact else {
            return Err(SendFrameError::TooLarge { frame: frame.frame_type(), body_len: body_len as usize, max });
        };
        self.sender.enqueue(frame, Charge(exact))
    }
}

/// The connection's end of an [`OutboundSender`]'s queue. Dropped, the
/// window closes: every sender waiting for it, and every later one, is
/// told the connection has ended.
pub(crate) struct OutboundReceiver {
    rx: tokio::sync::mpsc::UnboundedReceiver<Queued>,
    window: Arc<tokio::sync::Semaphore>,
    reserve: Arc<tokio::sync::Semaphore>,
}

impl OutboundReceiver {
    /// The next queued frame; `None` once every sender is gone.
    pub async fn recv(&mut self) -> Option<Queued> {
        self.rx.recv().await
    }

    /// The next frame queued, if one is: for a test that plays the
    /// connection.
    #[cfg(test)]
    pub(crate) fn queued(&mut self) -> Option<Queued> {
        self.rx.try_recv().ok()
    }
}

impl Drop for OutboundReceiver {
    fn drop(&mut self) {
        self.window.close();
        self.reserve.close();
    }
}

impl OutboundSender {
    /// A sender and the queue it fills, holding at most `window_bytes`
    /// of packets not yet written, and never less than the largest packet
    /// a lane carries; and `reserve_bytes` more of the packets of senders
    /// that may not wait.
    #[must_use]
    pub(crate) fn queue(window_bytes: u32, reserve_bytes: u32) -> (Self, OutboundReceiver) {
        let window = Arc::new(tokio::sync::Semaphore::new(window_bytes.max(LARGEST_PACKET) as usize));
        let reserve = Arc::new(tokio::sync::Semaphore::new(reserve_bytes as usize));
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let sender = Self { tx, window: Arc::clone(&window), reserve: Arc::clone(&reserve) };
        (sender, OutboundReceiver { rx, window, reserve })
    }

    /// `frame` and its body's length, if the body fits its lane.
    fn fitting(frame: OutboundFrame) -> Result<(OutboundFrame, u32), SendFrameError> {
        let frame_type = frame.frame_type();
        let body_len = frame.body_len();
        let max = *frame_type.wire_lane().body_bounds().end();
        match u32::try_from(body_len) {
            Ok(len) if len <= max => Ok((frame, len)),
            _ => Err(SendFrameError::TooLarge { frame: frame_type, body_len, max }),
        }
    }

    /// `bytes` of `account`, taken without waiting.
    fn of(account: &Arc<tokio::sync::Semaphore>, bytes: u32) -> Result<Charge, tokio::sync::TryAcquireError> {
        Arc::clone(account).try_acquire_many_owned(bytes).map(Charge)
    }

    /// `bytes` taken without waiting: of the window while it has them
    /// and nobody waits for it, of the reserve otherwise.
    fn take(&self, bytes: u32) -> Result<Charge, SendFrameError> {
        Self::of(&self.window, bytes).or_else(|_| Self::of(&self.reserve, bytes)).map_err(SendFrameError::from)
    }

    /// `bytes` of the window, waited for.
    async fn wait(&self, bytes: u32) -> Result<Charge, SendFrameError> {
        Arc::clone(&self.window).acquire_many_owned(bytes).await.map(Charge).map_err(|_| SendFrameError::Closed)
    }

    fn enqueue(&self, frame: OutboundFrame, charge: Charge) -> Result<(), SendFrameError> {
        self.tx.send(Queued { frame, charge }).map_err(|_| SendFrameError::Closed)
    }

    /// Queue `frame` for the connection's Control lane to send, without
    /// waiting.
    ///
    /// # Errors
    ///
    /// `TooLarge` for a body beyond the frame's lane; `Full` when the
    /// send window has no room for it; `Closed` when the connection has
    /// ended.
    pub fn send(&self, frame: OutboundFrame) -> Result<(), SendFrameError> {
        let (frame, body_len) = Self::fitting(frame)?;
        let charge = self.take(packet_len(body_len))?;
        self.enqueue(frame, charge)
    }

    /// Queue `frame` without waiting, from the send window alone: for a
    /// frame that may be left unsent when there is no room (an event
    /// published to a subscriber that is not reading). The reserve is not
    /// drawn on: it is for what a lane must answer.
    ///
    /// # Errors
    ///
    /// `TooLarge` for a body beyond the frame's lane; `Full` when the
    /// window has no room, or another sender waits for it; `Closed` when
    /// the connection has ended.
    pub fn offer(&self, frame: OutboundFrame) -> Result<(), SendFrameError> {
        let (frame, body_len) = Self::fitting(frame)?;
        let charge = Self::of(&self.window, packet_len(body_len))?;
        self.enqueue(frame, charge)
    }

    /// Queue `frame` for the connection's Control lane to send, waiting
    /// for the send window. Never call it on one of the connection's own
    /// lanes (from a `FrameRouter` callback): use [`Self::send`] there.
    ///
    /// Cancel-safe: dropped before it completes, the frame was not queued.
    ///
    /// # Errors
    ///
    /// `TooLarge` for a body beyond the frame's lane; `Closed` when the
    /// connection has ended.
    pub async fn send_when_room(&self, frame: OutboundFrame) -> Result<(), SendFrameError> {
        let (frame, body_len) = Self::fitting(frame)?;
        let charge = self.wait(packet_len(body_len)).await?;
        self.enqueue(frame, charge)
    }

    /// Room for any one frame of `lane`, taken without waiting: for a
    /// caller that does something it cannot undo before it has the frame
    /// to send (publishes a shared-memory slot, passes a descriptor), and
    /// must know first that the frame describing it will be queued.
    ///
    /// # Errors
    ///
    /// `Full` when the send window has no room; `Closed` when the
    /// connection has ended.
    pub fn try_reserve(&self, lane: Lane) -> Result<OutboundRoom<'_>, SendFrameError> {
        let charge = self.take(packet_len(*lane.body_bounds().end()))?;
        Ok(OutboundRoom { sender: self, lane, charge })
    }

    /// Room for any one frame of `lane`, waited for ([`Self::try_reserve`]
    /// without the refusal). Never call it on one of the connection's own
    /// lanes. Cancel-safe: dropped before it completes, no room is held.
    ///
    /// # Errors
    ///
    /// `Closed` when the connection has ended.
    pub async fn reserve(&self, lane: Lane) -> Result<OutboundRoom<'_>, SendFrameError> {
        let charge = self.wait(packet_len(*lane.body_bounds().end())).await?;
        Ok(OutboundRoom { sender: self, lane, charge })
    }
}

/// What the Control lane is asked to do, in order with the frames it sends.
pub enum ControlCommand {
    /// Send `frame`. `sent` resolves once the frame is on its lane's
    /// channel, so what the caller sends next follows it on the wire: a
    /// STREAM_OPEN before its transfer's chunks.
    Send { frame: OutboundFrame, sent: tokio::sync::oneshot::Sender<()> },
    /// Rotate the session's keys. The Control lane, which owns the rotation
    /// state, builds and sends the ROTATE_INIT; `done` resolves when the
    /// peer's ROTATE_COMMIT is applied, or with why the rotation did not
    /// start.
    Rotate { done: tokio::sync::oneshot::Sender<Result<(), crate::v4::session::rotation::RotationError>> },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v4::wire::constants::MAX_BODY_LEN_CONTROL;

    fn datagram(payload_len: usize) -> OutboundFrame {
        OutboundFrame::Datagram { kind: DatagramKind::Notify, payload: Payload::copy_of(&vec![0; payload_len]) }
    }

    /// Each builder's frame decodes as what it was built from.
    #[test]
    fn a_built_datagram_decodes_as_what_it_was_built_from() {
        use crate::v4::codec::datagram::{notify, publish, reject, reply, request};

        let (id, asked) = (Uuid::from_u128(7), std::num::NonZeroU64::new(9).expect("nine is not zero"));
        let payload_of = |frame: &OutboundFrame, expected: DatagramKind| match frame {
            OutboundFrame::Datagram { kind, payload } if *kind == expected => payload.to_vec(),
            other => panic!("a {expected:?}, not {other:?}"),
        };

        use crate::v4::codec::datagram::Body;

        let built = payload_of(&OutboundFrame::request(id, Duration::from_millis(250), Clearance::Internal, b"ask"), DatagramKind::Request);
        let decoded = request::decode(&built).unwrap();
        assert_eq!((decoded.message_id, decoded.reply_timeout_ms, decoded.body), (id, 250, Body::Inline(b"ask")));
        // A wait longer than the frame counts is its longest.
        let forever = payload_of(&OutboundFrame::request(id, Duration::MAX, Clearance::Internal, b""), DatagramKind::Request);
        assert_eq!(request::decode(&forever).unwrap().reply_timeout_ms, u32::MAX);

        let built = payload_of(&OutboundFrame::notify(id, Clearance::Public, b"tell"), DatagramKind::Notify);
        assert_eq!(notify::decode(&built).unwrap().body, Body::Inline(b"tell"));

        let built = payload_of(&OutboundFrame::reply(asked, 3, b"answer"), DatagramKind::Reply);
        let decoded = reply::decode(&built).unwrap();
        assert_eq!((decoded.delivery, decoded.status_phase, decoded.body), (9, 3, Body::Inline(b"answer")));

        // A body sent ahead in a transfer is named, not carried.
        let sent_ahead = Body::Transfer(Uuid::from_u128(0xB0D7));
        let built = payload_of(&OutboundFrame::reply(asked, 3, sent_ahead), DatagramKind::Reply);
        assert_eq!(reply::decode(&built).unwrap().body, sent_ahead);

        let built = payload_of(&OutboundFrame::reject(asked, FailureCode::Application(4), "no"), DatagramKind::Reject);
        let decoded = reject::decode(&built).unwrap();
        assert_eq!((decoded.delivery, decoded.reason_code, decoded.detail.as_str()), (9, FailureCode::Application(4), "no"));

        let built = payload_of(&OutboundFrame::publish([5; 32], 11, 99, Clearance::Internal, b"event"), DatagramKind::Publish);
        let decoded = publish::decode(&built).unwrap();
        assert_eq!((decoded.topic_hash, decoded.event_seq, decoded.event_timestamp_ns, decoded.application_payload), ([5; 32], 11, 99, &b"event"[..]));
    }

    #[test]
    fn a_payload_lies_after_its_headroom_with_room_for_the_tag() {
        let small = StreamPayload::copy_of(b"chunk");
        assert_eq!(&small[..], b"chunk");
        let large = PlainPayload::write(|buf| buf.extend_from_slice(&[7; 4096]));
        assert_eq!(large.len(), 4096);

        for (packet, headroom, payload_len) in
            [(small.into_packet(), STREAM_HEADROOM, 5), (large.into_packet(), PLAIN_HEADROOM, 4096)]
        {
            assert_eq!(packet.len(), headroom + payload_len);
            assert!(packet.capacity() >= packet.len() + AEAD_TAG_LEN, "the tag is appended without moving the packet");
        }
    }

    /// What a payload's drop does to its buffer, done to one that can
    /// still be looked at: every byte the buffer holds, used or spare, is
    /// zero.
    #[test]
    fn scrubbing_a_buffer_zeroes_all_it_holds() {
        let mut buffer = Vec::with_capacity(4096);
        buffer.extend_from_slice(&[0xA5; 1024]);
        buffer.truncate(16);
        buffer.zeroize();
        assert_eq!(buffer, [0u8; 0]);
        // The spare capacity is initialized: `zeroize` wrote it.
        let spare = buffer.spare_capacity_mut();
        assert!(spare.len() >= 4096);
        #[allow(unsafe_code)]
        // SAFETY: `Vec::zeroize` writes zeros over the whole capacity.
        let held = unsafe { std::slice::from_raw_parts(spare.as_ptr().cast::<u8>(), spare.len()) };
        assert!(held.iter().all(|byte| *byte == 0), "bytes written and then truncated away are scrubbed too");
    }

    /// A payload that outgrows its first buffer still has room for the
    /// tag, in a buffer made for it: its packet is not moved again.
    #[test]
    fn a_payload_of_any_length_has_room_for_its_tag() {
        for length in [0, 1, INITIAL_PAYLOAD_CAPACITY, INITIAL_PAYLOAD_CAPACITY + 1, 1000, 4096, 65_536] {
            let payload = PlainPayload::copy_of(&vec![7; length]);
            assert_eq!(payload.len(), length);
            let packet = payload.into_packet();
            assert!(packet.capacity() - packet.len() >= AEAD_TAG_LEN, "a {length}-byte payload");
        }
    }

    #[test]
    fn a_failed_write_gives_its_error_and_no_payload() {
        let refused = PlainPayload::try_write(|buf| {
            buf.push(1);
            Err("too long")
        });
        assert_eq!(refused.err(), Some("too long"));
        assert!(PlainPayload::empty().is_empty());
    }

    /// What may be left unsent takes none of the reserve.
    #[test]
    fn an_offer_is_taken_from_the_window_alone() {
        let each = packet_len(u32::try_from(datagram(1024).body_len()).unwrap());
        let (sender, mut rx) = OutboundSender::queue(0, each);
        let whole_window = sender.try_reserve(Lane::Data).expect("the window is empty");
        assert_eq!(sender.offer(datagram(1024)), Err(SendFrameError::Full), "the window is held, and the reserve is not an offer's");
        assert_eq!(sender.send(datagram(1024)), Ok(()), "what must be sent has the reserve");
        drop(whole_window);
        assert_eq!(sender.offer(datagram(1024)), Ok(()));
        assert!(rx.queued().is_some() && rx.queued().is_some());
    }

    /// A sender that may not wait is not refused for another's waiting:
    /// it has the reserve, which the waiter is never given.
    #[test]
    fn who_may_not_wait_sends_from_the_reserve_while_another_waits_for_the_window() {
        use std::future::Future;
        use std::task::{Context, Waker};

        let each = packet_len(u32::try_from(datagram(1024).body_len()).unwrap());
        // A reserve of two such frames.
        let (sender, mut rx) = OutboundSender::queue(0, 2 * each);
        // Part of the window is in use, so one who needs all of it waits,
        // and holds what is left of it meanwhile.
        assert_eq!(sender.send(datagram(1024)), Ok(()));
        let mut waiting = std::pin::pin!(sender.reserve(Lane::Data));
        let mut context = Context::from_waker(Waker::noop());
        assert!(waiting.as_mut().poll(&mut context).is_pending());

        assert_eq!(sender.send(datagram(1024)), Ok(()), "from the reserve");
        assert_eq!(sender.send(datagram(1024)), Ok(()), "from the reserve");
        assert_eq!(sender.send(datagram(1024)), Err(SendFrameError::Full), "the reserve is spent too");
        assert!(waiting.as_mut().poll(&mut context).is_pending(), "the waiter is given none of the reserve");

        // The first frame, charged to the window, is written: the waiter
        // has the whole window, and keeps it here.
        drop(rx.queued());
        let std::task::Poll::Ready(Ok(whole_window)) = waiting.as_mut().poll(&mut context) else {
            panic!("the window's first frame written, its waiter has the window");
        };
        assert_eq!(sender.send(datagram(1024)), Err(SendFrameError::Full), "window held, reserve spent");
        // A frame charged to the reserve is written: its share is the
        // reserve's again.
        drop(rx.queued());
        assert_eq!(sender.send(datagram(1024)), Ok(()), "a reserve frame written frees its share of the reserve");
        drop(whole_window);
    }

    #[test]
    fn a_frame_is_queued_up_to_its_lanes_bound_and_refused_beyond_it() {
        let (sender, mut rx) = OutboundSender::queue(0, 0);
        let largest = (0..=MAX_BODY_LEN_CONTROL as usize)
            .rev()
            .find(|len| datagram(*len).body_len() <= MAX_BODY_LEN_CONTROL as usize)
            .expect("some datagram fits the Control lane");
        assert_eq!(sender.send(datagram(largest)), Ok(()));
        assert!(rx.queued().is_some());

        let refused = sender.send(datagram(largest + 1));
        assert!(
            matches!(refused, Err(SendFrameError::TooLarge { frame: FrameType::Datagram(DatagramKind::Notify), max: MAX_BODY_LEN_CONTROL, .. })),
            "{refused:?}"
        );
        assert!(rx.queued().is_none(), "a refused frame is not queued");
    }

    /// The room a datagram states is exact: a payload of that many bytes
    /// is queued, and one byte more is beyond the lane.
    #[test]
    fn a_datagrams_inline_room_is_the_most_its_lane_carries() {
        let (sender, mut rx) = OutboundSender::queue(0, 0);
        let (id, asked) = (Uuid::from_u128(7), std::num::NonZeroU64::new(9).expect("nine is not zero"));
        let builders: [&dyn Fn(&[u8]) -> OutboundFrame; 3] = [
            &|payload| OutboundFrame::request(id, Duration::from_secs(1), Clearance::Internal, payload),
            &|payload| OutboundFrame::notify(id, Clearance::Internal, payload),
            &|payload| OutboundFrame::reply(asked, 0, payload),
        ];
        for build in builders {
            let room = build(&[]).inline_room();
            assert!(room > 0 && room < MAX_BODY_LEN_CONTROL as usize);
            assert_eq!(sender.send(build(&vec![0; room])), Ok(()));
            drop(rx.queued());
            assert!(matches!(sender.send(build(&vec![0; room + 1])), Err(SendFrameError::TooLarge { .. })));
        }
    }

    #[test]
    fn a_closed_connection_is_reported_to_who_sends_and_to_who_waits() {
        use std::future::Future;
        use std::task::{Context, Poll, Waker};

        let (sender, rx) = OutboundSender::queue(0, 0);
        // The whole window is held, so the next sender waits.
        let held = sender.try_reserve(Lane::Data).expect("the window is empty");
        let mut waiting = std::pin::pin!(sender.send_when_room(datagram(1)));
        let mut context = Context::from_waker(Waker::noop());
        assert!(waiting.as_mut().poll(&mut context).is_pending());

        drop(rx);
        assert_eq!(waiting.as_mut().poll(&mut context), Poll::Ready(Err(SendFrameError::Closed)));
        assert_eq!(sender.send(datagram(1)), Err(SendFrameError::Closed));
        assert_eq!(held.send(datagram(1)).err(), Some(SendFrameError::TooLarge {
            frame: FrameType::Datagram(DatagramKind::Notify),
            body_len: datagram(1).body_len(),
            max: *Lane::Data.body_bounds().end(),
        }), "room reserved for one lane takes no frame of another");
    }

    /// The window is bytes: it is as full with one large frame as with
    /// many small ones, and a frame's share is free again only when the
    /// frame, or what became of it, is dropped.
    #[test]
    fn a_full_window_refuses_who_may_not_wait_and_holds_back_who_may() {
        use std::future::Future;
        use std::task::{Context, Poll, Waker};

        // The least window: one packet of the largest lane. No reserve.
        let (sender, mut rx) = OutboundSender::queue(0, 0);
        let room = sender.try_reserve(Lane::Data).expect("the window is empty");
        assert_eq!(sender.send(datagram(1)), Err(SendFrameError::Full), "the whole window is reserved");
        let chunk = OutboundFrame::Data { stream_id: 0, kind: StreamKind::Payload, chunk_index: 0, payload: Payload::copy_of(&[0; 64]) };
        assert_eq!(room.send(chunk), Ok(()));
        // The 64-byte chunk keeps its own packet's share: the rest of the
        // room is free, and a frame that needs all of it still waits.
        assert!(sender.try_reserve(Lane::Handoff).is_ok(), "what the room held beyond the frame is free");
        assert!(matches!(sender.try_reserve(Lane::Data), Err(SendFrameError::Full)), "queued, the frame holds its share");

        let mut waiting = std::pin::pin!(sender.reserve(Lane::Data));
        let mut context = Context::from_waker(Waker::noop());
        assert!(waiting.as_mut().poll(&mut context).is_pending(), "no room yet");
        assert_eq!(sender.send(datagram(1)), Err(SendFrameError::Full), "with no reserve, one who may not wait is refused while another waits");

        // The connection takes the frame: its share is the frame's until
        // the write task drops it.
        let taken = rx.queued().expect("the chunk is queued");
        assert!(waiting.as_mut().poll(&mut context).is_pending(), "taken from the queue is not yet written");
        drop(taken);
        assert!(matches!(waiting.as_mut().poll(&mut context), Poll::Ready(Ok(_))), "written, its share is free");
    }

    #[test]
    fn small_frames_fill_the_window_by_their_bytes() {
        let (sender, mut rx) = OutboundSender::queue(0, 0);
        let each = packet_len(u32::try_from(datagram(1024).body_len()).unwrap());
        let fit = LARGEST_PACKET / each;
        for sent in 0..fit {
            assert_eq!(sender.send(datagram(1024)), Ok(()), "frame {sent} of {fit}");
        }
        assert_eq!(sender.send(datagram(1024)), Err(SendFrameError::Full));
        drop(rx.queued());
        assert_eq!(sender.send(datagram(1024)), Ok(()), "one frame written makes room for one");
    }
}
