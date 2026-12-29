//! A received channel post and where its body was sealed: at its stream
//! seq in its author's channel outbox (plan E3.3; a channel has no record).

use rekindle_channel::ingest;
use rekindle_codec::community::channel_record::ChannelMessage;
use rekindle_types::epoch::StreamPlace;
use rekindle_types::history_place::HistoryPlace;
use rekindle_types::hybrid_time::HybridTime;
use rekindle_types::thread::ThreadReplyRef;

/// A received post: where it was written and what it holds.
#[derive(Debug, Clone)]
pub struct ReceivedPost {
    pub community_id: String,
    pub channel_id: String,
    /// Where its body was sealed.
    pub at: ReceivedAt,
    /// Its place in the channel: the author's signed time, or its arrival
    /// when that time cannot be trusted (`host::time::Placed`).
    pub time: HybridTime,
    pub message: ChannelMessage,
    /// The original author, when the post is a forward.
    pub forwarded_from_author: Option<String>,
    /// The author's thread reply that the post shows in the channel too.
    pub broadcast_of: Option<ThreadReplyRef>,
}

/// Where a received post's body was sealed (`ingest::PostAt`, owned).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReceivedAt {
    /// In its author's channel outbox at `stream_place`; the anchor is the
    /// community's. `departure_head`: the author departed, and its entry
    /// is at or below a head its departures recorded of this outbox, which
    /// the chain we read verified (plan E3.3 over A/B R3-8 and S9).
    Outbox {
        stream_place: StreamPlace,
        departure_head: Option<OutboxHead>,
        /// The author's member record and the entry's seq in its chain,
        /// stored with the row: a departure merged later names a head of
        /// that chain, and the rows past it are dropped by it.
        member_record: String,
        chain_seq: u64,
    },
}

/// A departure's head of a member's channel outbox (`M`/4) that the chain
/// we read reproduces: the member record, the head's chain seq and the
/// digest of the entry at it (`rekindle_secrets::slot_head`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboxHead {
    pub member_record: String,
    pub seq: u32,
    pub digest: [u8; 32],
}

impl ReceivedPost {
    /// Where it stands in its channel, as the stored row does.
    pub(super) fn place(&self) -> HistoryPlace {
        let ReceivedAt::Outbox { stream_place, .. } = &self.at;
        let author = &self.message.sender_pseudonym;
        HistoryPlace::of(self.time, author, Some(*stream_place), 0)
    }

    /// The reply it shows, as a frontend names it.
    pub(super) fn shown_reply(&self) -> Option<ThreadReplyRef> {
        let author = &self.message.sender_pseudonym;
        self.broadcast_of.as_ref().map(|reply| reply.keyed(author))
    }

    pub(super) fn body_at(&self) -> ingest::PostAt<'_> {
        let ReceivedAt::Outbox { stream_place, .. } = &self.at;
        ingest::PostAt {
            anchor: &self.community_id,
            stream_place: *stream_place,
        }
    }

    /// The chain entry it was read from, as its row stores it.
    pub(super) fn chain(&self) -> rekindle_db::repo::messages::channel::ChainPlace<'_> {
        let ReceivedAt::Outbox {
            member_record,
            chain_seq,
            ..
        } = &self.at;
        rekindle_db::repo::messages::channel::ChainPlace {
            record: member_record,
            seq: *chain_seq,
        }
    }

    /// The departure head the gate judges a departed author's post by
    /// (`ingest::GateItem::slot`): only an outbox entry the chain placed at
    /// or below a recorded head carries one.
    pub(super) fn departure_position(&self) -> Option<ingest::SlotPosition<'_>> {
        match &self.at {
            ReceivedAt::Outbox {
                departure_head: Some(head),
                ..
            } => Some(ingest::SlotPosition {
                record_key: &head.member_record,
                seq: head.seq,
                digest: head.digest,
            }),
            ReceivedAt::Outbox { .. } => None,
        }
    }
}
