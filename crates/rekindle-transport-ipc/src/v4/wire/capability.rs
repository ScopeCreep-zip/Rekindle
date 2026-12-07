//! Capability bitfield — negotiated at handshake, immutable for Session lifetime.
//!
//! A bit names something one end can do and the other must agree to before
//! either does it. Every bit here is read: a mandatory one by the
//! handshake, which refuses a peer without it, and an optional one by the
//! code it turns on. A bit neither end sets is not active; a bit this end
//! has no name for is carried and ignored. No frame asks for the set
//! again: both ends hold what the handshake agreed
//! (`router::ConnectionInfo::capabilities`).

bitflags::bitflags! {
    /// 64-bit capability bitmask. Active set = bitwise AND of both peers.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct CapabilityBits: u64 {
        /// AES-256-GCM: the AEAD every peer has, and the one a session
        /// uses when no other is agreed.
        const AEAD_AES256GCM = 1 << 0;
        /// The AEGIS-128 family: with it active the listener selects
        /// AEGIS-128L or AEGIS-128X2 (`session::handshake`).
        const AEAD_AEGIS128L = 1 << 1;
        /// BLAKE3: envelope and header MACs, the audit chain, content
        /// digests.
        const HASH_BLAKE3    = 1 << 2;
        /// The sidechannel and what crosses it: shared-memory arenas and
        /// DMA-BUF descriptors (`streaming`). Linux.
        const SHARED_ARENA   = 1 << 3;
        /// Both ends chain every packet and compare their chains
        /// (`audit`).
        const AUDIT_CHAIN    = 1 << 4;
        /// A transfer interrupted is kept by its receiver and continued by
        /// its sender (`stream::resume`).
        const RESUME         = 1 << 5;
        /// A sender of transfers sends only what its receiver granted
        /// (`stream::flow_control`).
        const FLOW_CREDIT    = 1 << 6;
        /// One CHANNEL_ACK acknowledges every delivery through a number
        /// (`handlers::channel::deliveries`).
        const BATCHED_ACK    = 1 << 7;
        const LANE_CONTROL   = 1 << 8;
        const LANE_DATA      = 1 << 9;
        /// The session uses FIPS-approved primitives only: AES-256-GCM,
        /// whatever else both ends have.
        const FIPS_MODE      = 1 << 10;
        /// The session's keys rotate within it (`session::rotation`).
        const KEY_ROTATION   = 1 << 11;
    }
}

impl CapabilityBits {
    /// The minimum set every v1 peer must advertise.
    pub const MANDATORY_V1: CapabilityBits = Self::AEAD_AES256GCM
        .union(Self::HASH_BLAKE3)
        .union(Self::LANE_CONTROL)
        .union(Self::LANE_DATA)
        .union(Self::AUDIT_CHAIN)
        .union(Self::FLOW_CREDIT)
        .union(Self::BATCHED_ACK)
        .union(Self::KEY_ROTATION);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_bit_is_mandatory_or_names_what_it_turns_on() {
        let optional = CapabilityBits::AEAD_AEGIS128L | CapabilityBits::SHARED_ARENA | CapabilityBits::RESUME | CapabilityBits::FIPS_MODE;
        assert_eq!(CapabilityBits::MANDATORY_V1 | optional, CapabilityBits::all());
        assert!((CapabilityBits::MANDATORY_V1 & optional).is_empty());
    }
}
