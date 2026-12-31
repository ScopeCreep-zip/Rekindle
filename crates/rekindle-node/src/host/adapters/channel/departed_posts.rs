//! A departed author's posts past its departure, on every node that holds
//! them. A reader pulls an author's outbox chain (`M`/4) and the
//! community's ops (`M`/2) from different records, from whichever replicas
//! answer, so either may reach it first: one that reads a post before the
//! author's removal merges stores it, while a reader that merged first
//! refuses it (the D26 gate, `rekindle_channel::ingest::predates_departure`).
//! The stored rows are a view over both inputs, so they are judged again
//! when the op set changes. The departure's head, a chain seq the leaver or
//! the remover signed, is the same for every reader: each drops the rows
//! past it, and all readers then hold the same history.
//!
//! A head keeps the author's posts only when the chain's entry there is the
//! one it names, as the outbox reader keeps them (`outbox_read.rs`), so the
//! chain is read at each head ([`at_head`]); an unreachable replica changes
//! nothing. A received row stores the member record and the chain seq of the
//! entry it was read from (`messages.chain_record`, `chain_seq`), so the rows
//! past what is kept are one statement over our own table, and running it
//! again drops nothing more. It runs when a departure merges, and again when
//! the outbox reader reaches a departure's head, which no replica may have
//! held before. The marker for a head no replica holds yet stays with that
//! reader (`outbox_gap.rs`).
//!
//! The author's own node marks its posts past its removal not delivered
//! (`governance/removal_posts.rs`), reading them from its chain by
//! [`HostChannel::posts_past`].

use std::collections::BTreeSet;

use rekindle_channel::ChannelMessagingDeps as _;
use rekindle_codec::community::channel_record::ChannelRecordEntry;
use rekindle_codec::member_record::{decode_outbox_entry, ChainPosition};
use rekindle_db::repo::messages::channel::{self as rows, PostKey};
use rekindle_records::chain::{read_log_reaching, ChainEntry};
use rekindle_records::port::RecordPort;
use rekindle_types::dht_layout::member_record::OUTBOX;
use rekindle_types::id::PseudonymKey;
use rekindle_types::subscription_events::{ChannelMessageEvent, SubscriptionEvent};

use super::HostChannel;
use crate::host::adapters::governance::slot_heads::outbox_head_digest;

/// What an author's chain shows at a head its departure recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AtHead {
    /// The very entry the head names.
    Named,
    /// Another entry: the head keeps nothing.
    Another,
    /// No replica we reached holds an entry there, which decides nothing.
    Unread,
}

/// Read `record`'s chain at the departure head `(seq, digest)`. A head the
/// closest replicas have not caught up to is read from the replicas that
/// hold it (D23 gap read).
pub(super) async fn at_head(
    port: &dyn RecordPort,
    record: &str,
    seq: u32,
    digest: [u8; 32],
) -> AtHead {
    let wanted = u64::from(seq);
    let before = wanted.saturating_sub(1);
    let read = read_log_reaching(port, record, OUTBOX, before, wanted).await;
    let entry = (read.ok()).and_then(|read| read.entries.into_iter().find(|e| e.seq == wanted));
    match entry {
        Some(entry) if outbox_head_digest(record, seq, &entry.ciphertext) == digest => {
            AtHead::Named
        }
        Some(_) => AtHead::Another,
        None => AtHead::Unread,
    }
}

/// The chain seq through which `heads`, a departed author's heads of
/// `record`, keep its posts; 0 when they keep none. A head whose entry is
/// another than it names keeps nothing, and the next lower one is asked. One
/// that cannot be read now is taken at its word: a stored post is dropped on
/// what a chain shows, never on a network we could not reach.
async fn kept_through(
    port: Option<&dyn RecordPort>,
    record: &str,
    heads: &BTreeSet<(u32, [u8; 32])>,
) -> u64 {
    for (seq, digest) in heads.iter().rev() {
        let shown = match port {
            Some(port) => at_head(port, record, *seq, *digest).await,
            None => AtHead::Unread,
        };
        if shown != AtHead::Another {
            return u64::from(*seq);
        }
    }
    0
}

/// The message id a post entry carries (a message, a forward or a broadcast).
fn entry_message_id(entry: &ChannelRecordEntry) -> Option<String> {
    match entry {
        ChannelRecordEntry::Broadcast(broadcast) => Some(broadcast.message_id.clone()),
        ChannelRecordEntry::Message(message) => message.message_id.clone(),
        ChannelRecordEntry::Forward(forward) => forward.message_id.clone(),
        _ => None,
    }
}

impl HostChannel {
    /// The posts among `entries` of `author`'s channel outbox that stand
    /// past chain seq `kept`, each with the channel its tag names here. An
    /// entry that does not verify, is no post, or names no channel merged
    /// here is not one.
    pub(crate) fn posts_past(
        &self,
        community_id: &str,
        author: &PseudonymKey,
        entries: &[ChainEntry],
        kept: u64,
    ) -> Vec<PostKey> {
        let mut posts = Vec::new();
        for entry in entries.iter().filter(|entry| entry.seq > kept) {
            let at = ChainPosition {
                anchor: community_id,
                chain_seq: entry.seq,
            };
            let Ok(decoded) = decode_outbox_entry(&entry.ciphertext, at, &author.0) else {
                continue;
            };
            let Some(message) = entry_message_id(&decoded.entry) else {
                continue;
            };
            let channel =
                self.channel_of_tag(community_id, decoded.generation, &decoded.channel_tag);
            posts.extend(channel.map(|channel| PostKey { channel, message }));
        }
        posts
    }

    /// Drop every post of the departed `author` that we stored from its
    /// channel outbox above what its departures keep of it
    /// ([`kept_through`]; nothing when they recorded no head, or when it is
    /// banned: a ban keeps no history). Each dropped row is tombstoned as the
    /// author's own delete is, and the windows are told. Returns how many
    /// rows were dropped. Nothing is done for an author who is a member
    /// again, or in a community we were removed from.
    pub(crate) async fn drop_posts_past_departure(
        &self,
        community_id: &str,
        author: &PseudonymKey,
    ) -> usize {
        if self.ctx().communities.own_removal(community_id).is_some() {
            return 0;
        }
        let Some(state) = self.governance_state(community_id) else {
            return 0;
        };
        if !state.is_departed(author) {
            return 0;
        }
        let Some(record) = state.op_log_records.get(author).cloned() else {
            return 0;
        };
        let Ok((owner, db)) = self.owner_and_db() else {
            return 0;
        };
        let heads = if state.bans.contains(author) {
            BTreeSet::new()
        } else {
            (state.departed_heads.get(author))
                .and_then(|heads| heads.get(&record).cloned())
                .unwrap_or_default()
        };
        let port = self.records().ok();
        let head = kept_through(port.as_deref(), &record, &heads).await;
        let sender = hex::encode(author.0);
        let dropped_at = self.ctx().clock.now_secs();
        let dropped = db
            .call(move |conn| {
                rows::drop_past_head(conn, &owner, &sender, &record, head, dropped_at)
            })
            .await;
        let dropped = match dropped {
            Ok(dropped) => dropped,
            Err(error) => {
                tracing::warn!(community = %community_id, %error, "a departed author's posts past its departure not dropped");
                return 0;
            }
        };
        let count = dropped.len();
        for post in dropped {
            self.ctx().publish_event(SubscriptionEvent::ChannelMessage(
                ChannelMessageEvent::Deleted {
                    community: community_id.to_owned(),
                    channel: post.channel,
                    message_id: post.message,
                    removed_by: None,
                },
            ));
        }
        if count > 0 {
            tracing::info!(community = %community_id, dropped = count, "posts stored past their author's departure dropped");
        }
        count
    }
}
