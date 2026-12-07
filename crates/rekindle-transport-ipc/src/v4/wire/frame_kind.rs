//! FrameKind enums — per-class dispatch discriminants, and [`FrameType`],
//! a class with its kind: the one identity per-frame facts are declared on.
//!
//! Each class's kinds are declared once through `wire_enum!`.

use crate::v4::wire::frame_class::FrameClass;
use crate::v4::wire::lane::Lane;

/// A kind byte no kind of its class has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnknownKind(pub u8);

wire_enum! {
    /// Channel (Class C) frame kinds on the Control Lane.
    ChannelKind: UnknownKind {
        Hello              = 0x01,
        HelloAck           = 0x02,
        Goodbye            = 0x03,
        GoodbyeAck         = 0x04,
        Ping               = 0x05,
        Pong               = 0x06,
        Ack                = 0x07,
        Nack               = 0x08,
        /// The session's credit for transfers, and the window each starts
        /// with: what holds a sender back (`stream::flow_control`).
        Credit             = 0x09,
        RotateInit         = 0x0A,
        RotateCommit       = 0x0B,
        Revoke             = 0x0C,
        ChannelError       = 0x0D,
        /// Registers a subscription, or replaces the one of the same id:
        /// its topics and conditions are restated whole.
        Subscribe          = 0x0E,
        SubscribeAck       = 0x0F,
        SubscribeDeny      = 0x10,
        Unsubscribe        = 0x11,
        UnsubscribeAck     = 0x12,
    }
}

wire_enum! {
    /// Stream (Class S) frame kinds on the Data Lane.
    StreamKind: UnknownKind {
        Open       = 0x01,
        /// A chunk of a transfer's content. A chunk the receiver cannot
        /// take is refused by STREAM_NACK, and one the sender cannot
        /// supply ends the transfer by STREAM_RESET: no chunk stands in
        /// for content.
        Payload    = 0x02,
        Ack        = 0x03,
        Nack       = 0x04,
        /// The sender ends a transfer for good.
        Reset      = 0x05,
        /// The sender stops sending a transfer, which its receiver keeps
        /// suspended.
        Cancel     = 0x06,
        /// What the receiver holds of a transfer: its answer to a CANCEL
        /// and to a RESUME it takes.
        Held       = 0x07,
        /// The sender continues a suspended transfer.
        Resume     = 0x08,
        /// The receiver does not continue it, and why.
        ResumeDeny = 0x09,
        Credit     = 0x0A,
        Reference  = 0x0B,
    }
}

wire_enum! {
    /// Datagram (Class D) frame kinds on the Control Lane.
    DatagramKind: UnknownKind {
        Request = 0x01,
        Reply   = 0x02,
        Notify  = 0x03,
        Publish = 0x04,
        Reject  = 0x05,
    }
}

wire_enum! {
    /// Audit (Class A) frame kinds on the Audit Lane.
    AuditKind: UnknownKind {
        /// A statement of the sender's outbound chain.
        Checkpoint = 0x01,
        /// Asks for a checkpoint now.
        Query      = 0x02,
        /// Names sequences the sender has not chained.
        Gap        = 0x03,
        /// The link inputs a gap named.
        Replay     = 0x04,
    }
}

wire_enum! {
    /// Handoff (Class H) frame kinds on the Handoff Lane: persistent arena
    /// slot coordination and DMA-BUF metadata.
    HandoffKind: UnknownKind {
        /// SharedMemRef — writer published a slot (writer→reader).
        ArenaWrite   = 0x01,
        /// SlotRelease — reader finished with a slot (reader→writer).
        SlotRelease  = 0x02,
        /// ArenaSetup — server sends arena metadata after fd delivery (server→client).
        ArenaSetup   = 0x03,
        /// ArenaAck — client confirms arena import (client→server).
        ArenaAck     = 0x04,
        /// DmaBufRef — GPU buffer metadata for Tier 3 pass-through (writer→reader).
        DmaBufRef    = 0x05,
    }
}

/// A frame's type: its class together with its kind of that class. The one
/// identity every per-frame fact is declared on (its lane, the session
/// states that allow it, who produces it), so no such fact is restated
/// from raw class and kind bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FrameType {
    Channel(ChannelKind),
    Stream(StreamKind),
    Datagram(DatagramKind),
    Audit(AuditKind),
    Handoff(HandoffKind),
}

/// Class and kind bytes that name no frame type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnknownFrameType {
    Class(u8),
    Kind { class: FrameClass, kind: u8 },
}

impl FrameType {
    /// How many frame types there are: the width of a set of them.
    pub const COUNT: usize =
        ChannelKind::ALL.len() + StreamKind::ALL.len() + DatagramKind::ALL.len() + AuditKind::ALL.len() + HandoffKind::ALL.len();

    /// Every frame type, in class then kind order.
    pub fn all() -> impl Iterator<Item = Self> {
        (ChannelKind::ALL.iter().copied().map(Self::Channel))
            .chain(StreamKind::ALL.iter().copied().map(Self::Stream))
            .chain(DatagramKind::ALL.iter().copied().map(Self::Datagram))
            .chain(AuditKind::ALL.iter().copied().map(Self::Audit))
            .chain(HandoffKind::ALL.iter().copied().map(Self::Handoff))
    }

    /// The type the wire's `class` and `kind` bytes name.
    ///
    /// # Errors
    ///
    /// `Class` for an unknown class byte, `Kind` for a kind byte its class
    /// does not have.
    pub fn parse(class: u8, kind: u8) -> Result<Self, UnknownFrameType> {
        let class = FrameClass::try_from(class).map_err(|_| UnknownFrameType::Class(class))?;
        let unknown = |_| UnknownFrameType::Kind { class, kind };
        Ok(match class {
            FrameClass::Channel => Self::Channel(ChannelKind::try_from(kind).map_err(unknown)?),
            FrameClass::Stream => Self::Stream(StreamKind::try_from(kind).map_err(unknown)?),
            FrameClass::Datagram => Self::Datagram(DatagramKind::try_from(kind).map_err(unknown)?),
            FrameClass::Audit => Self::Audit(AuditKind::try_from(kind).map_err(unknown)?),
            FrameClass::Handoff => Self::Handoff(HandoffKind::try_from(kind).map_err(unknown)?),
        })
    }

    #[must_use]
    pub fn class(self) -> FrameClass {
        match self {
            Self::Channel(_) => FrameClass::Channel,
            Self::Stream(_) => FrameClass::Stream,
            Self::Datagram(_) => FrameClass::Datagram,
            Self::Audit(_) => FrameClass::Audit,
            Self::Handoff(_) => FrameClass::Handoff,
        }
    }

    /// The kind byte, of its class.
    #[must_use]
    pub fn kind_byte(self) -> u8 {
        match self {
            Self::Channel(kind) => kind as u8,
            Self::Stream(kind) => kind as u8,
            Self::Datagram(kind) => kind as u8,
            Self::Audit(kind) => kind as u8,
            Self::Handoff(kind) => kind as u8,
        }
    }

    /// The lane whose envelope carries the frame.
    #[must_use]
    pub fn wire_lane(self) -> Lane {
        match self {
            Self::Channel(_) | Self::Datagram(_) => Lane::Control,
            Self::Stream(_) => Lane::Data,
            Self::Audit(_) => Lane::Audit,
            Self::Handoff(_) => Lane::Handoff,
        }
    }

    /// The lane task that handles the frame: its wire lane, except the
    /// Channel frame whose state the Data lane owns (the session's credit
    /// for transfers).
    #[must_use]
    pub fn processing_lane(self) -> Lane {
        match self {
            Self::Channel(ChannelKind::Credit) => Lane::Data,
            other => other.wire_lane(),
        }
    }

    /// The type's position in [`Self::all`], below [`Self::COUNT`]: its bit
    /// in a set of frame types.
    #[must_use]
    pub fn index(self) -> usize {
        let within = |all_len: usize, kind_byte: u8| {
            let position = usize::from(kind_byte) - 1;
            debug_assert!(position < all_len, "kind bytes of a class are dense from 1");
            position
        };
        match self {
            Self::Channel(kind) => within(ChannelKind::ALL.len(), kind as u8),
            Self::Stream(kind) => ChannelKind::ALL.len() + within(StreamKind::ALL.len(), kind as u8),
            Self::Datagram(kind) => ChannelKind::ALL.len() + StreamKind::ALL.len() + within(DatagramKind::ALL.len(), kind as u8),
            Self::Audit(kind) => {
                ChannelKind::ALL.len() + StreamKind::ALL.len() + DatagramKind::ALL.len() + within(AuditKind::ALL.len(), kind as u8)
            }
            Self::Handoff(kind) => {
                ChannelKind::ALL.len()
                    + StreamKind::ALL.len()
                    + DatagramKind::ALL.len()
                    + AuditKind::ALL.len()
                    + within(HandoffKind::ALL.len(), kind as u8)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_frame_type_parses_from_its_bytes_and_has_its_own_index() {
        let all: Vec<FrameType> = FrameType::all().collect();
        assert_eq!(all.len(), FrameType::COUNT);
        for (position, frame) in all.iter().enumerate() {
            assert_eq!(FrameType::parse(frame.class() as u8, frame.kind_byte()), Ok(*frame));
            assert_eq!(frame.index(), position, "{frame:?}");
        }
        assert_eq!(FrameType::parse(0x09, 0x01), Err(UnknownFrameType::Class(0x09)));
        assert_eq!(
            FrameType::parse(FrameClass::Audit as u8, 0x7F),
            Err(UnknownFrameType::Kind { class: FrameClass::Audit, kind: 0x7F })
        );
    }

    #[test]
    fn only_the_sessions_credit_leaves_its_wire_lane() {
        let rerouted: Vec<FrameType> = FrameType::all().filter(|frame| frame.processing_lane() != frame.wire_lane()).collect();
        assert_eq!(rerouted, [FrameType::Channel(ChannelKind::Credit)]);
        assert_eq!(FrameType::Channel(ChannelKind::Credit).processing_lane(), Lane::Data);
    }

    fn round_trips<K: Copy + PartialEq + std::fmt::Debug + TryFrom<u8, Error = UnknownKind>>(all: &[K], byte: fn(K) -> u8) {
        for kind in all {
            assert_eq!(K::try_from(byte(*kind)), Ok(*kind));
        }
        assert!(all.iter().all(|kind| all.iter().filter(|other| byte(**other) == byte(*kind)).count() == 1));
    }

    #[test]
    fn every_kind_round_trips_through_its_byte_and_no_byte_is_shared() {
        round_trips(ChannelKind::ALL, |k| k as u8);
        round_trips(StreamKind::ALL, |k| k as u8);
        round_trips(DatagramKind::ALL, |k| k as u8);
        round_trips(AuditKind::ALL, |k| k as u8);
        round_trips(HandoffKind::ALL, |k| k as u8);
        assert_eq!(ChannelKind::try_from(0), Err(UnknownKind(0)));
    }
}
