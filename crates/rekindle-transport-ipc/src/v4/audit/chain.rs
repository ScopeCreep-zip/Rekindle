//! Audit chain — BLAKE3-keyed hash chain with per-frame Link computation.
//!
//! One chain per direction. The sender of a direction and its receiver
//! chain the same packets in the same order, so both hold the same links.
//!
//! A key rotation re-anchors the chain at the first packet sealed under the
//! next epoch's keys (`LinkInput::key_epoch` changes): the new anchor is
//! derived from the rotation's secret and the chain's last link under the
//! old keys, so the chain after a rotation commits to all of it before.
//! The boundary is a property of the packets, not of when either end
//! learned of the rotation, so both ends place it at the same packet.

use std::collections::VecDeque;
use std::sync::Arc;

use rekindle_transport_buff::{make_room, release_unused};

use super::gap::MAX_GAP_SEQS;
use super::memory::{AuditMemory, Share};
use crate::v4::codec::envelope::EnvelopeInfo;
use crate::v4::wire::constants::{ENVELOPE_LEN, STREAM_HEADER_LEN};
use crate::v4::wire::lane::Lane;

/// The most of its latest links a chain keeps for [`AuditChain::link_at`]:
/// a peer's statement names a position at most its reorder window behind
/// the packet that carries it. Those the peer is past are let go
/// ([`AuditChain::settled`]).
const RECENT_LINKS: usize = MAX_GAP_SEQS;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnchorSource {
    Handshake,
    Rotation,
}

#[derive(Debug, Clone, Copy)]
pub struct AnchorRecord {
    pub value: [u8; 32],
    pub source: AnchorSource,
    /// The sequence of the first packet chained from this anchor.
    pub start_session_seq: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkInput {
    pub session_seq: u64,
    /// The key epoch the packet was sealed under (its envelope's epoch
    /// bit). Not hashed on its own: the envelope hash covers it.
    pub key_epoch: u8,
    pub envelope_hash: [u8; 32],
    pub header_hash: [u8; 32],
    pub ciphertext_hash: [u8; 32],
}

impl LinkInput {
    /// The link input of one packet as it is on the wire, the one
    /// definition both directions and replay chain: BLAKE3 of its envelope,
    /// of its stream header (a Data lane packet's first
    /// `STREAM_HEADER_LEN` body bytes; zeros for any other), and of its
    /// whole body. `info` is `envelope` parsed.
    #[must_use]
    pub fn of_frame(info: &EnvelopeInfo, envelope: &[u8; ENVELOPE_LEN], body: &[u8]) -> Self {
        let header_hash = match body.get(..STREAM_HEADER_LEN) {
            Some(header) if info.lane == Lane::Data => *blake3::hash(header).as_bytes(),
            _ => [0u8; 32],
        };
        Self {
            session_seq: info.session_seq,
            key_epoch: info.key_epoch(),
            envelope_hash: *blake3::hash(envelope).as_bytes(),
            header_hash,
            ciphertext_hash: *blake3::hash(body).as_bytes(),
        }
    }
}

/// What one end states of a chain: its link when every packet below
/// `next_seq` was chained. The sender of a direction and its receiver hold
/// the same chain, so a statement by either is compared with the other's
/// chain at that position ([`AuditChain::link_at`]), wherever it is
/// carried: an AUDIT_CHECKPOINT, a STREAM_ACK.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Statement {
    pub next_seq: u64,
    pub link: [u8; 32],
}

impl Statement {
    /// A statement's bytes on the wire: next_seq (u64) | link (32).
    pub(crate) const LEN: usize = 40;

    /// Append the statement.
    pub(crate) fn write(self, buf: &mut Vec<u8>) {
        buf.extend_from_slice(&self.next_seq.to_le_bytes());
        buf.extend_from_slice(&self.link);
    }

    /// # Errors
    ///
    /// `Truncated`.
    pub(crate) fn read(r: &mut crate::v4::codec::Reader<'_>) -> Result<Self, crate::v4::codec::CodecError> {
        Ok(Self { next_seq: r.u64("audit_next_seq")?, link: r.array("audit_link")? })
    }
}

/// A chain's MAC key. Wiped when dropped; never printed.
#[derive(zeroize::ZeroizeOnDrop)]
pub struct AuditKey([u8; 32]);

impl AuditKey {
    #[must_use]
    pub fn new(key: &[u8; 32]) -> Self {
        Self(*key)
    }
}

/// What a completed key rotation gives a chain to continue under: the next
/// epoch's audit key for the chain's direction, and the rotation it comes
/// from.
pub struct Rekey {
    pub audit_key: AuditKey,
    pub rotation_id: uuid::Uuid,
    pub generation: u64,
}

impl Rekey {
    /// The anchor of the chain continuing from `terminal`, the last link
    /// under the previous keys: a MAC under the next audit key over it and
    /// the rotation.
    fn anchor(&self, terminal: &[u8; 32]) -> [u8; 32] {
        let mut data = [0u8; 32 + 16 + 8];
        data[..32].copy_from_slice(terminal);
        data[32..48].copy_from_slice(self.rotation_id.as_bytes());
        data[48..].copy_from_slice(&self.generation.to_be_bytes());
        *blake3::keyed_hash(&self.audit_key.0, &data).as_bytes()
    }
}

/// A packet sealed under a key epoch no rotation announced to the chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnannouncedEpoch {
    pub session_seq: u64,
}

/// A per-direction audit chain.
pub struct AuditChain {
    key: AuditKey,
    current: [u8; 32],
    anchor: AnchorRecord,
    /// The key epoch of the packets being chained.
    epoch: u8,
    /// The sequence after the last packet chained.
    next_seq: u64,
    /// Completed rotations whose first packet is not chained yet, oldest
    /// first.
    rekeys: VecDeque<Rekey>,
    /// The latest links, each with the sequence after its packet; the
    /// current one always.
    recent: VecDeque<(u64, [u8; 32])>,
    share: Share,
    /// The position the peer was last known to be past.
    settled: u64,
}

impl AuditChain {
    /// Create a new chain anchored to a handshake transcript hash. The
    /// links it keeps count against `memory`.
    #[must_use]
    pub fn new(audit_key: AuditKey, handshake_anchor: [u8; 32], memory: &Arc<AuditMemory>) -> Self {
        Self {
            key: audit_key,
            current: handshake_anchor,
            anchor: AnchorRecord { value: handshake_anchor, source: AnchorSource::Handshake, start_session_seq: 0 },
            epoch: 0,
            next_seq: 0,
            rekeys: VecDeque::new(),
            recent: VecDeque::from([(0, handshake_anchor)]),
            share: Share::of::<(u64, [u8; 32])>(memory),
            settled: 0,
        }
    }

    /// A rotation has completed: the first packet of the next key epoch
    /// re-anchors the chain under `rekey`.
    pub fn announce(&mut self, rekey: Rekey) {
        self.rekeys.push_back(rekey);
    }

    /// Advance the chain by one packet, returning the new Link.
    ///
    /// # Errors
    ///
    /// `UnannouncedEpoch` for a packet of another key epoch when no
    /// rotation was announced; the chain is unchanged.
    pub fn advance(&mut self, input: LinkInput) -> Result<[u8; 32], UnannouncedEpoch> {
        if input.key_epoch != self.epoch {
            let rekey = self.rekeys.pop_front().ok_or(UnannouncedEpoch { session_seq: input.session_seq })?;
            let anchor = rekey.anchor(&self.current);
            // The previous key is wiped as it is replaced.
            self.key = rekey.audit_key;
            self.current = anchor;
            self.anchor = AnchorRecord { value: anchor, source: AnchorSource::Rotation, start_session_seq: input.session_seq };
            self.epoch = input.key_epoch;
        }
        let link = compute_link(&self.key.0, &self.current, &input);
        self.current = link;
        self.next_seq = input.session_seq + 1;
        if self.recent.len() == RECENT_LINKS || !make_room(&mut self.recent, |entries| self.share.grow_to(entries)) {
            self.recent.pop_front();
        }
        self.recent.push_back((self.next_seq, link));
        Ok(link)
    }

    /// The peer is past `next_seq` and states no position below it again:
    /// let go of the links it was past the time before. One report is kept
    /// back because a statement made before this one can arrive after it,
    /// on another lane.
    pub fn settled(&mut self, next_seq: u64) {
        let past = self.settled;
        self.settled = past.max(next_seq);
        // The current link stays, whatever the peer reports.
        let gone = self.recent.partition_point(|(seq, _)| *seq < past).min(self.recent.len().saturating_sub(1));
        self.recent.drain(..gone);
        release_unused(&mut self.recent);
        self.share.shrink_to(self.recent.capacity());
    }

    #[must_use]
    pub fn current_link(&self) -> [u8; 32] {
        self.current
    }

    /// The sequence after the last packet chained: every packet below it
    /// is in the chain.
    #[must_use]
    pub fn next_seq(&self) -> u64 {
        self.next_seq
    }

    /// What this end states of the chain now.
    #[must_use]
    pub fn statement(&self) -> Statement {
        Statement { next_seq: self.next_seq, link: self.current }
    }

    #[must_use]
    pub fn anchor_record(&self) -> AnchorRecord {
        self.anchor
    }

    /// The chain's link when every packet below `next_seq` was chained.
    #[must_use]
    pub fn link_at(&self, next_seq: u64) -> Position {
        if next_seq > self.next_seq {
            return Position::Ahead;
        }
        match self.recent.binary_search_by_key(&next_seq, |(seq, _)| *seq) {
            Ok(at) => Position::Link(self.recent[at].1),
            Err(_) => Position::Forgotten,
        }
    }
}

/// What a chain holds for a position ([`AuditChain::link_at`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Position {
    /// The chain's link there.
    Link([u8; 32]),
    /// The chain has not reached it.
    Ahead,
    /// The chain is past it and no longer keeps its link, or it is not a
    /// position of this chain.
    Forgotten,
}

/// Compute a single chain link. Fixed-size 136-byte input assembled
/// on the stack — zero heap allocation per advance.
fn compute_link(key: &[u8; 32], previous: &[u8; 32], input: &LinkInput) -> [u8; 32] {
    let mut buf = [0u8; 136]; // 32 + 8 + 32 + 32 + 32
    buf[0..32].copy_from_slice(previous);
    buf[32..40].copy_from_slice(&input.session_seq.to_be_bytes());
    buf[40..72].copy_from_slice(&input.envelope_hash);
    buf[72..104].copy_from_slice(&input.header_hash);
    buf[104..136].copy_from_slice(&input.ciphertext_hash);

    *blake3::keyed_hash(key, &buf).as_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(session_seq: u64, key_epoch: u8) -> LinkInput {
        LinkInput { session_seq, key_epoch, envelope_hash: [1; 32], header_hash: [0; 32], ciphertext_hash: [2; 32] }
    }

    fn rekey() -> Rekey {
        Rekey { audit_key: AuditKey::new(&[9; 32]), rotation_id: uuid::Uuid::from_u128(3), generation: 1 }
    }

    fn chain() -> AuditChain {
        chain_within(u64::MAX)
    }

    /// A chain of a process with `bytes` for its queues.
    fn chain_within(bytes: u64) -> AuditChain {
        AuditChain::new(AuditKey::new(&[5; 32]), [6; 32], &AuditMemory::new(bytes.try_into().unwrap()))
    }

    #[test]
    fn links_the_peer_is_past_are_let_go_one_report_later() {
        let mut chain = chain();
        for seq in 0..1_000 {
            chain.advance(link(seq, 0)).unwrap();
        }
        chain.settled(900);
        assert!(matches!(chain.link_at(1), Position::Link(_)), "a statement made before the report may yet arrive");
        chain.settled(1_000);
        assert_eq!(chain.link_at(899), Position::Forgotten);
        assert!(matches!(chain.link_at(900), Position::Link(_)));
        // Beyond the chain: the current link stays.
        chain.settled(5_000);
        chain.settled(5_000);
        assert_eq!(chain.link_at(1_000), Position::Link(chain.current_link()));
        assert_eq!(chain.recent.len(), 1);
        assert!(chain.recent.capacity() <= crate::v4::audit::memory::OWN);
    }

    #[test]
    fn a_chain_with_no_room_keeps_its_latest_links() {
        use crate::v4::audit::memory::OWN;

        let mut chain = chain_within(1);
        for seq in 0..100 {
            chain.advance(link(seq, 0)).unwrap();
        }
        assert_eq!(chain.recent.len(), OWN);
        assert_eq!(chain.link_at(100), Position::Link(chain.current_link()));
        assert_eq!(chain.link_at(1), Position::Forgotten);
    }

    #[test]
    fn two_chains_fed_the_same_packets_hold_the_same_links_across_a_rotation() {
        let (mut sender, mut receiver) = (chain(), chain());
        // Each end learns of the rotation at a different time.
        sender.announce(rekey());
        for input in [link(0, 0), link(1, 0)] {
            assert_eq!(sender.advance(input), receiver.advance(input));
        }
        receiver.announce(rekey());
        for input in [link(2, 1), link(3, 1)] {
            assert_eq!(sender.advance(input), receiver.advance(input));
        }
        assert_eq!(sender.anchor_record().source, AnchorSource::Rotation);
        assert_eq!(sender.anchor_record().start_session_seq, 2);
        assert_eq!(sender.anchor_record().value, receiver.anchor_record().value);
    }

    #[test]
    fn the_anchor_after_a_rotation_commits_to_the_chain_before_it() {
        let (mut one, mut other) = (chain(), chain());
        one.advance(link(0, 0)).unwrap();
        other.advance(LinkInput { ciphertext_hash: [3; 32], ..link(0, 0) }).unwrap();
        for chain in [&mut one, &mut other] {
            chain.announce(rekey());
            chain.advance(link(1, 1)).unwrap();
        }
        assert_ne!(one.anchor_record().value, other.anchor_record().value);
        assert_ne!(one.current_link(), other.current_link());
    }

    #[test]
    fn a_packet_of_an_unannounced_epoch_is_refused_and_changes_nothing() {
        let mut chain = chain();
        let before = chain.advance(link(0, 0)).unwrap();
        assert_eq!(chain.advance(link(1, 1)), Err(UnannouncedEpoch { session_seq: 1 }));
        assert_eq!((chain.current_link(), chain.next_seq()), (before, 1));
    }

    #[test]
    fn a_position_is_its_link_until_the_chain_forgets_it() {
        let mut chain = chain();
        assert_eq!(chain.link_at(0), Position::Link([6; 32]));
        assert_eq!(chain.link_at(1), Position::Ahead);
        let first = chain.advance(link(0, 0)).unwrap();
        assert_eq!(chain.link_at(1), Position::Link(first));
        for seq in 1..=RECENT_LINKS as u64 {
            chain.advance(link(seq, 0)).unwrap();
        }
        assert_eq!(chain.link_at(1), Position::Forgotten);
        assert_eq!(chain.link_at(chain.next_seq()), Position::Link(chain.current_link()));
    }
}
