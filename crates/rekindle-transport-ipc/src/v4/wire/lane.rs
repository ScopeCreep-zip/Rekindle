//! Lane discriminant — the first routing decision on every Packet.

/// Error returned when a byte does not map to a known Lane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnknownLane(pub u8);

wire_enum! {
    /// Lane discriminant byte in the Envelope at offset 1.
    ///
    /// Determines which cryptographic context decrypts the Frame body,
    /// which dispatch path handles it, and which resource accounting
    /// applies. Declared in wire-priority order (highest first), the order
    /// of `Lane::ALL`.
    Lane: UnknownLane {
        /// Channel (Class C) and Datagram (Class D) frames.
        /// Stateful Noise transport. Highest write priority.
        Control = 0x01,
        /// Audit (Class A) frames. Stateful Noise transport.
        Audit = 0x03,
        /// Handoff (Class H) frames. Stateful Noise transport.
        Handoff = 0x04,
        /// Stream (Class S) frames. Stateless per-frame AEAD.
        /// Lowest write priority.
        Data = 0x02,
    }
}

impl Lane {
    /// The body lengths a packet on this lane may carry, smallest to
    /// largest. The one statement of the bound: the sender refuses a frame
    /// outside it (`wire::outbound::OutboundSender`) and the receiver
    /// refuses an envelope outside it (`codec::envelope::parse_envelope`).
    #[must_use]
    pub fn body_bounds(self) -> std::ops::RangeInclusive<u32> {
        use crate::v4::wire::constants as c;
        match self {
            Self::Control => c::MIN_BODY_LEN_CONTROL..=c::MAX_BODY_LEN_CONTROL,
            Self::Data => c::MIN_BODY_LEN_DATA..=c::MAX_BODY_LEN_DATA,
            Self::Audit => c::MIN_BODY_LEN_AUDIT..=c::MAX_BODY_LEN_AUDIT,
            Self::Handoff => c::MIN_BODY_LEN_HANDOFF..=c::MAX_BODY_LEN_HANDOFF,
        }
    }
}
