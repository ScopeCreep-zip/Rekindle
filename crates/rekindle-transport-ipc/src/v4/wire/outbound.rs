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

use crate::v4::wire::constants::{AEAD_TAG_LEN, ENVELOPE_LEN, STREAM_HEADER_LEN};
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
pub struct Payload<const HEADROOM: usize> {
    packet: Vec<u8>,
}

impl<const HEADROOM: usize> Payload<HEADROOM> {
    /// The payload `write` appends to the buffer it is given.
    #[must_use]
    pub fn write(write: impl FnOnce(&mut Vec<u8>)) -> Self {
        let mut packet = Vec::with_capacity(HEADROOM + INITIAL_PAYLOAD_CAPACITY + AEAD_TAG_LEN);
        packet.resize(HEADROOM, 0);
        write(&mut packet);
        packet.reserve_exact(AEAD_TAG_LEN);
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
    pub(crate) fn into_packet(self) -> Vec<u8> {
        self.packet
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

    /// A CHANNEL_ACK of the one message `message_id`.
    #[must_use]
    pub fn ack(message_id: uuid::Uuid) -> Self {
        use crate::v4::codec::channel::ack;
        Self::Channel { kind: ChannelKind::Ack, payload: Payload::write(|buf| ack::encode_single(message_id, buf)) }
    }

    /// A STREAM_NACK refusing chunk `chunk_index` of `stream_id` with
    /// `reason_code`.
    ///
    /// # Errors
    ///
    /// `TooLong` for a detail beyond its length prefix.
    pub fn stream_nack(
        stream_id: u8,
        chunk_index: u32,
        reason_code: crate::v4::wire::failure::FailureCode,
        detail: String,
    ) -> Result<Self, crate::v4::codec::CodecError> {
        use crate::v4::codec::stream::nack;
        let refusal = nack::StreamNackPayload { reason_code, rejected_chunk_idx: chunk_index, detail };
        let payload = Payload::try_write(|buf| nack::encode(&refusal, buf))?;
        Ok(Self::Data { stream_id, kind: StreamKind::Nack, chunk_index, payload })
    }

    /// A CHANNEL_ERROR carrying `code` and `message`; `None` for a message
    /// too long for its length prefix.
    #[must_use]
    pub fn channel_error(code: crate::v4::wire::failure::FailureCode, message: &str) -> Option<Self> {
        use crate::v4::codec::channel::error as error_codec;
        let error = error_codec::ErrorPayload { code, message: message.to_owned() };
        let payload = Payload::try_write(|buf| error_codec::encode(&error, buf)).ok()?;
        Some(Self::Channel { kind: ChannelKind::ChannelError, payload })
    }
}

/// Why a frame was not queued for sending.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendFrameError {
    /// The frame's body is larger than its lane carries. The peer would end
    /// the session on such a packet, so it is refused here and nothing is
    /// sent.
    TooLarge { frame: FrameType, body_len: usize, max: u32 },
    /// The connection holds as many frames not yet sealed as it has room
    /// for (`config::Queues::outbound`): the peer, or this end's lanes,
    /// are not keeping up with what is sent. Nothing was queued; the
    /// frame may be sent again once the session has caught up.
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
            Self::Full => f.write_str("the connection's outbound queue is full"),
            Self::Closed => f.write_str("connection closed"),
        }
    }
}

impl std::error::Error for SendFrameError {}

/// The application's way to queue a frame on a connection. Every frame is
/// checked against its lane's body bound before it is queued, so no frame
/// the peer must refuse is ever sealed or takes a session sequence.
///
/// The queue is bounded (`config::Queues::outbound`). A caller that may
/// wait, waits for room ([`Self::send_when_room`]): that is how a peer
/// that reads slowly holds this end's application back. A caller that
/// may not, a router called on one of the connection's own lanes, is
/// refused ([`Self::send`], [`SendFrameError::Full`]): were it to wait
/// there, the lane that makes the room would be the one waiting.
#[derive(Debug, Clone)]
pub struct OutboundSender {
    tx: tokio::sync::mpsc::Sender<OutboundFrame>,
}

/// Room for one frame in a connection's outbound queue
/// ([`OutboundSender::try_reserve`], [`OutboundSender::reserve`]), given
/// back if it is dropped unused. While it is held no other sender has
/// that room: take it when the frame is about to exist and send into it
/// at once, never across a wait for something else.
#[derive(Debug)]
pub struct OutboundRoom<'sender>(tokio::sync::mpsc::Permit<'sender, OutboundFrame>);

impl OutboundRoom<'_> {
    /// Queue `frame` in the room held.
    ///
    /// # Errors
    ///
    /// `TooLarge` for a body beyond the frame's lane: nothing is queued
    /// and the room is given back.
    pub fn send(self, frame: OutboundFrame) -> Result<(), SendFrameError> {
        self.0.send(OutboundSender::fitting(frame)?);
        Ok(())
    }
}

/// The connection's end of an [`OutboundSender`]'s queue.
pub(crate) type OutboundReceiver = tokio::sync::mpsc::Receiver<OutboundFrame>;

impl OutboundSender {
    /// A sender and the queue of `room` frames it fills.
    #[must_use]
    pub(crate) fn queue(room: usize) -> (Self, OutboundReceiver) {
        let (tx, rx) = tokio::sync::mpsc::channel(room);
        (Self { tx }, rx)
    }

    /// `frame`, if its body fits its lane.
    fn fitting(frame: OutboundFrame) -> Result<OutboundFrame, SendFrameError> {
        let frame_type = frame.frame_type();
        let body_len = frame.body_len();
        let max = *frame_type.wire_lane().body_bounds().end();
        if u32::try_from(body_len).map_or(true, |len| len > max) {
            return Err(SendFrameError::TooLarge { frame: frame_type, body_len, max });
        }
        Ok(frame)
    }

    /// Queue `frame` for the connection's Control lane to send, without
    /// waiting.
    ///
    /// # Errors
    ///
    /// `TooLarge` for a body beyond the frame's lane; `Full` when the
    /// queue has no room; `Closed` when the connection has ended.
    pub fn send(&self, frame: OutboundFrame) -> Result<(), SendFrameError> {
        let frame = Self::fitting(frame)?;
        self.try_reserve()?.0.send(frame);
        Ok(())
    }

    /// Room for one frame, taken without waiting: for a caller that does
    /// something it cannot undo before it has the frame to send (publishes
    /// a shared-memory slot, passes a descriptor), and must know first
    /// that the frame describing it will be queued.
    ///
    /// # Errors
    ///
    /// `Full` when the queue has no room; `Closed` when the connection
    /// has ended.
    /// Room for one frame, waited for ([`Self::try_reserve`] without the
    /// refusal). Never call it on one of the connection's own lanes.
    /// Cancel-safe: dropped before it completes, no room is held.
    ///
    /// # Errors
    ///
    /// `Closed` when the connection has ended.
    pub async fn reserve(&self) -> Result<OutboundRoom<'_>, SendFrameError> {
        self.tx.reserve().await.map(OutboundRoom).map_err(|_| SendFrameError::Closed)
    }

    pub fn try_reserve(&self) -> Result<OutboundRoom<'_>, SendFrameError> {
        use tokio::sync::mpsc::error::TrySendError;
        self.tx.try_reserve().map(OutboundRoom).map_err(|refused| match refused {
            TrySendError::Full(()) => SendFrameError::Full,
            TrySendError::Closed(()) => SendFrameError::Closed,
        })
    }

    /// Queue `frame` for the connection's Control lane to send, waiting
    /// for room. Never call it on one of the connection's own lanes (from
    /// a `FrameRouter` callback): use [`Self::send`] there.
    ///
    /// Cancel-safe: dropped before it completes, the frame was not queued.
    ///
    /// # Errors
    ///
    /// `TooLarge` for a body beyond the frame's lane; `Closed` when the
    /// connection has ended.
    pub async fn send_when_room(&self, frame: OutboundFrame) -> Result<(), SendFrameError> {
        self.tx.send(Self::fitting(frame)?).await.map_err(|_| SendFrameError::Closed)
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

    #[test]
    fn a_failed_write_gives_its_error_and_no_payload() {
        let refused = PlainPayload::try_write(|buf| {
            buf.push(1);
            Err("too long")
        });
        assert_eq!(refused.err(), Some("too long"));
        assert!(PlainPayload::empty().is_empty());
    }

    #[test]
    fn a_frame_is_queued_up_to_its_lanes_bound_and_refused_beyond_it() {
        let (sender, mut rx) = OutboundSender::queue(4);
        let largest = (0..=MAX_BODY_LEN_CONTROL as usize)
            .rev()
            .find(|len| datagram(*len).body_len() <= MAX_BODY_LEN_CONTROL as usize)
            .expect("some datagram fits the Control lane");
        assert_eq!(sender.send(datagram(largest)), Ok(()));
        assert!(rx.try_recv().is_ok());

        let refused = sender.send(datagram(largest + 1));
        assert!(
            matches!(refused, Err(SendFrameError::TooLarge { frame: FrameType::Datagram(DatagramKind::Notify), max: MAX_BODY_LEN_CONTROL, .. })),
            "{refused:?}"
        );
        assert!(rx.try_recv().is_err(), "a refused frame is not queued");
    }

    #[test]
    fn a_closed_connection_is_reported() {
        let (sender, rx) = OutboundSender::queue(4);
        drop(rx);
        assert_eq!(sender.send(datagram(1)), Err(SendFrameError::Closed));
    }

    #[test]
    fn a_full_queue_refuses_who_may_not_wait_and_holds_back_who_may() {
        use std::future::Future;
        use std::task::{Context, Poll, Waker};

        let (sender, mut rx) = OutboundSender::queue(1);
        let room = sender.try_reserve().expect("the queue is empty");
        assert_eq!(sender.send(datagram(1)), Err(SendFrameError::Full), "its one place is reserved");
        assert_eq!(room.send(datagram(1)), Ok(()));
        assert!(matches!(sender.try_reserve(), Err(SendFrameError::Full)));

        let mut waiting = std::pin::pin!(sender.send_when_room(datagram(2)));
        let mut context = Context::from_waker(Waker::noop());
        assert!(waiting.as_mut().poll(&mut context).is_pending(), "no room yet");
        assert!(rx.try_recv().is_ok());
        assert_eq!(waiting.as_mut().poll(&mut context), Poll::Ready(Ok(())), "room made");
        assert!(rx.try_recv().is_ok());
    }
}
