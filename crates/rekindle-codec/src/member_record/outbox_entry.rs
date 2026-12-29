//! A channel outbox entry (plan E3.3, `M`/4): one entry of a member's
//! channel outbox chain, the N2 chain whose head `M`/4 holds. The entry's
//! chain position is its N2 seq, never stored; its signature binds it to
//! the community anchor and that seq, so an entry copied to another chain
//! position or community does not verify.
//!
//! `prev` hash-links the author's whole outbox (Secure Scuttlebutt
//! `previous`, Matrix `prev_events`) over the bytes as stored, so a reader
//! that cannot open a restricted entry still checks continuity.

use rekindle_secrets::ed25519_dalek::SigningKey;
use rekindle_types::dht_layout::member_record::MAX_FRONTIER_REFS;
use rekindle_types::domains;
use rekindle_types::epoch::{Epoch, StreamPlace};
use rekindle_types::governance::OpRef;
use rekindle_types::hybrid_time::HybridTime;

use super::{put_lp, sign, verify};
use crate::capnp_codec::{bounds, capnp_err, pack, unpack_bounded};
use crate::community::channel_record::ChannelRecordEntry;
use crate::governance_op::{read_op_ref, write_op_ref};
use crate::member_record_capnp::{outbox_entry, OutboxEntryKind};
use crate::CodecError;

/// A channel tag's length (`rekindle_secrets::channel_body::CHANNEL_TAG_LEN`).
pub const CHANNEL_TAG_LEN: usize = rekindle_secrets::channel_body::CHANNEL_TAG_LEN;

/// One entry of an author's channel outbox, unsigned.
#[derive(Debug, Clone)]
pub struct OutboxEntry {
    /// BLAKE3 of the previous entry's bytes in the author's chain; `None`
    /// for the chain's first entry.
    pub prev: Option<[u8; 32]>,
    pub channel_tag: [u8; CHANNEL_TAG_LEN],
    /// The per-(author, tag) number and its epoch, frozen at creation: the
    /// body's AAD position and the dedup key, never a cursor.
    pub stream_place: StreamPlace,
    /// The text key generation the tag and the body are under.
    pub generation: u64,
    /// When the author wrote the entry: its place in the conversation.
    pub time: HybridTime,
    pub entry: ChannelRecordEntry,
    pub governance_cut: Vec<OpRef>,
}

/// BLAKE3 of an entry's stored bytes: the next entry's `prev`.
#[must_use]
pub fn entry_hash(bytes: &[u8]) -> [u8; 32] {
    *blake3::hash(bytes).as_bytes()
}

/// Whether `entry` links to the entry before it in its author's chain:
/// `before` is the [`entry_hash`] of that entry's stored bytes, `None`
/// when `entry` is the chain's first. A reader records a broken link as an
/// anomaly and still applies the entry (plan E3.3 "Per-author chain").
#[must_use]
pub fn links_to(entry: &OutboxEntry, before: Option<[u8; 32]>) -> bool {
    entry.prev == before
}

fn kind_of(entry: &ChannelRecordEntry) -> OutboxEntryKind {
    match entry {
        ChannelRecordEntry::Message(_) => OutboxEntryKind::Message,
        ChannelRecordEntry::Forward(_) => OutboxEntryKind::Forward,
        ChannelRecordEntry::Broadcast(_) => OutboxEntryKind::Broadcast,
        ChannelRecordEntry::AttachmentCached(_) => OutboxEntryKind::AttachmentCached,
        ChannelRecordEntry::Reaction(_) => OutboxEntryKind::Reaction,
        ChannelRecordEntry::PollCreate(_) => OutboxEntryKind::PollCreate,
        ChannelRecordEntry::PollVote(_) => OutboxEntryKind::PollVote,
        ChannelRecordEntry::PollClose(_) => OutboxEntryKind::PollClose,
        ChannelRecordEntry::HandRaise(_) => OutboxEntryKind::HandRaise,
        ChannelRecordEntry::Edit(_) => OutboxEntryKind::Edit,
        ChannelRecordEntry::Delete(_) => OutboxEntryKind::Delete,
    }
}

/// Where an entry sits: the community anchor and its N2 chain seq.
#[derive(Debug, Clone, Copy)]
pub struct ChainPosition<'a> {
    pub anchor: &'a str,
    pub chain_seq: u64,
}

impl OutboxEntry {
    fn signing_bytes(
        &self,
        at: ChainPosition<'_>,
        kind: OutboxEntryKind,
        sealed: &[u8],
    ) -> Result<Vec<u8>, CodecError> {
        let mut out = domains::OUTBOX_ENTRY.as_bytes().to_vec();
        put_lp(&mut out, at.anchor.as_bytes())?;
        out.extend_from_slice(&at.chain_seq.to_be_bytes());
        put_lp(&mut out, self.prev.as_ref().map_or(&[][..], |p| &p[..]))?;
        out.extend_from_slice(&self.channel_tag);
        out.extend_from_slice(&self.stream_place.epoch.get().to_be_bytes());
        out.extend_from_slice(&self.stream_place.seq.to_be_bytes());
        out.extend_from_slice(&self.generation.to_be_bytes());
        out.extend_from_slice(&self.time.wall_ms.to_be_bytes());
        out.extend_from_slice(&self.time.tick.to_be_bytes());
        out.extend_from_slice(&(kind as u16).to_be_bytes());
        put_lp(&mut out, sealed)?;
        if !self.governance_cut.is_empty() {
            let count = self.governance_cut.len();
            let is_post = matches!(
                kind,
                OutboxEntryKind::Message | OutboxEntryKind::Forward | OutboxEntryKind::Broadcast
            );
            if !is_post
                || count > MAX_FRONTIER_REFS
                || self
                    .governance_cut
                    .windows(2)
                    .any(|w| matches!(w, [a, b] if a.op_hash >= b.op_hash))
            {
                return Err(CodecError::Serialization("invalid outbox governance cut".into()));
            }
            let count = u32::try_from(count)
                .map_err(|e| CodecError::Serialization(e.to_string()))?;
            out.extend_from_slice(&count.to_be_bytes());
            for head in &self.governance_cut {
                out.extend_from_slice(&head.op_hash.0);
                out.extend_from_slice(&head.author.0);
                put_lp(&mut out, head.author_record.as_bytes())?;
                out.extend_from_slice(&head.author_seq.to_be_bytes());
                out.extend_from_slice(&head.device_key);
            }
        }
        Ok(out)
    }

    /// Sign by the author's pseudonym `author` at `at` and encode.
    ///
    /// # Errors
    /// The entry does not encode.
    pub fn encode(
        &self,
        at: ChainPosition<'_>,
        author: &SigningKey,
    ) -> Result<Vec<u8>, CodecError> {
        let sealed = serde_json::to_vec(&self.entry)
            .map_err(|e| CodecError::Serialization(format!("outbox entry: {e}")))?;
        let kind = kind_of(&self.entry);
        let sig = sign(author, &self.signing_bytes(at, kind, &sealed)?);
        let mut builder = capnp::message::Builder::new_default();
        {
            let mut b = builder.init_root::<outbox_entry::Builder<'_>>();
            b.set_prev(self.prev.as_ref().map_or(&[][..], |p| &p[..]));
            b.set_channel_tag(&self.channel_tag);
            b.set_stream_epoch(self.stream_place.epoch.get());
            b.set_stream_seq(self.stream_place.seq);
            b.set_generation(self.generation);
            b.set_wall_ms(self.time.wall_ms);
            b.set_tick(self.time.tick);
            b.set_kind(kind);
            b.set_sealed(&sealed);
            b.set_sig(&sig);
            if !self.governance_cut.is_empty() {
                let count = u32::try_from(self.governance_cut.len())
                    .map_err(|e| CodecError::Serialization(e.to_string()))?;
                let mut cut = b.init_governance_cut(count);
                for (i, head) in (0..count).zip(&self.governance_cut) {
                    write_op_ref(cut.reborrow().get(i), head);
                }
            }
        }
        // The size is the writer's check (`EntryTooLarge`, one sealed page)
        // and the decoder's bound.
        pack(&builder)
    }
}

/// Decode the entry at `at` of `author`'s chain and verify its signature.
///
/// # Errors
/// Over the bound, malformed, a kind that does not match its entry, or a
/// bad signature.
pub fn decode_outbox_entry(
    data: &[u8],
    at: ChainPosition<'_>,
    author: &[u8; 32],
) -> Result<OutboxEntry, CodecError> {
    let reader = unpack_bounded(data, bounds::OUTBOX_ENTRY_BOUND)?;
    let b = reader
        .get_root::<outbox_entry::Reader<'_>>()
        .map_err(|e| capnp_err(&e))?;
    let malformed = |what: &str| CodecError::Deserialization(format!("outbox entry: {what}"));
    let prev = match b.get_prev().map_err(|e| capnp_err(&e))? {
        [] => None,
        p => Some(<[u8; 32]>::try_from(p).map_err(|_| malformed("prev is not 32 bytes"))?),
    };
    let channel_tag = b
        .get_channel_tag()
        .map_err(|e| capnp_err(&e))?
        .try_into()
        .map_err(|_| malformed("channel tag is not 16 bytes"))?;
    let kind = b.get_kind().map_err(|_| malformed("unknown kind"))?;
    let sealed = b.get_sealed().map_err(|e| capnp_err(&e))?;
    let entry: ChannelRecordEntry =
        serde_json::from_slice(sealed).map_err(|e| malformed(&e.to_string()))?;
    if kind_of(&entry) != kind {
        return Err(malformed("kind does not match its entry"));
    }
    let cut = b.get_governance_cut().map_err(|e| capnp_err(&e))?;
    if cut.len() as usize > MAX_FRONTIER_REFS {
        return Err(malformed("governance cut exceeds the frontier limit"));
    }
    let decoded = OutboxEntry {
        governance_cut: cut.iter().map(read_op_ref).collect::<Result<_, _>>()?,
        prev,
        channel_tag,
        stream_place: StreamPlace {
            epoch: Epoch::restored(b.get_stream_epoch()),
            seq: b.get_stream_seq(),
        },
        generation: b.get_generation(),
        time: HybridTime {
            wall_ms: b.get_wall_ms(),
            tick: b.get_tick(),
        },
        entry,
    };
    verify(
        author,
        &decoded.signing_bytes(at, kind, sealed)?,
        b.get_sig().map_err(|e| capnp_err(&e))?,
        "outbox entry",
    )?;
    Ok(decoded)
}

#[cfg(test)]
#[path = "outbox_entry_tests.rs"]
mod tests;
