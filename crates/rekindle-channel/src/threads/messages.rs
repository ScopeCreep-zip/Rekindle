//! Thread message send/load.

use rekindle_codec::community::channel_record::ChannelMessage;
use rekindle_codec::community::envelope::{CommunityEnvelope, ControlPayload};
use rekindle_types::channel_keys::KeyScope;
use rekindle_types::draft::SentDraft;
use rekindle_types::dto::channel_message::PostAdmission;
use rekindle_types::epoch::StreamPlace;
use rekindle_types::history_place::HistoryPlace;
use rekindle_types::hybrid_time::HybridTime;
use rekindle_types::message::{ChannelPost, PostEntry, SendState};
use rekindle_types::own_post::OwnPost;
use rekindle_types::thread::ThreadReplyRef;

use super::policy::ThreadMessageView;
use super::support::thread_replies;
use crate::deps::{ChannelMessagingDeps, OutboxItem, PendingThreadReply};
use crate::error::ChannelError;
use crate::outbox_seal::open_entry_body;
use crate::pipeline::{announce_post, prepare_broadcast, random_message_id, ChannelSendResult};
use crate::send::BodyPosition;

/// A thread reply we sent: what a receiver's `ThreadMessagePosted`
/// carries besides the body, so our own frontends get the same event, and
/// its delivery state (`Queued`: the outbox moves it on).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadReplySent {
    pub message_id: String,
    pub sender_pseudonym: String,
    /// When it was written, as its outbox entry is signed.
    pub time: HybridTime,
    /// Its place in our stream, given when it was queued.
    pub stream_place: StreamPlace,
    pub send_state: SendState,
}

/// A reply to queue on a thread's stream.
pub(super) struct ThreadReplyDraft<'a> {
    pub thread_id: &'a str,
    pub parent_channel: &'a str,
    pub revives: Option<String>,
    pub message_id: String,
    pub body: &'a str,
}

const THREAD_REPLY_ID_PREFIX: &str = "tmsg_";

/// Whether our outbox client id identifies a thread reply.
pub fn is_thread_reply_id(id: &str) -> bool {
    id.strip_prefix(THREAD_REPLY_ID_PREFIX)
        .and_then(rekindle_types::id::ChannelId::from_hex)
        .is_some()
}

/// A new thread reply's id.
pub(super) fn new_reply_id() -> String {
    random_message_id(THREAD_REPLY_ID_PREFIX)
}

/// Send a thread reply (plan E3.3): an entry of our channel outbox
/// (`M`/4) on the thread's stream (`<community>:<thread>`), its body sealed
/// when the stream drains it under the parent channel's text key at
/// `{anchor, thread, author, streamPlace}`. The `ThreadMessageReceived`
/// envelope tells online members the reply exists; each reads it from our
/// outbox (the envelope carries no body: its position is fixed only at the
/// drain). With `also_to_channel` the channel's copy is queued with the reply:
/// both or neither, so that a refusal by the channel comes before anything is
/// sent.
///
/// # Errors
/// The thread is unknown, we hold no pseudonym, the channel refuses its copy,
/// or the commit failed. A mesh failure after it is not an error: the reply is
/// `Queued`.
pub async fn send_thread_message<D: ChannelMessagingDeps>(
    deps: &D,
    community_id: &str,
    reply: NewThreadReply<'_>,
    draft: Option<SentDraft>,
) -> Result<(ThreadReplySent, Option<ChannelSendResult>), ChannelError> {
    let thread = deps
        .thread_state(community_id, reply.thread_id)
        .ok_or_else(|| ChannelError::Adapter("thread not found".into()))?;
    let channel = thread.parent_channel_id.to_hex();
    let message_id = new_reply_id();
    let (post, prepared) = prepare_reply(
        deps,
        community_id,
        ThreadReplyDraft {
            thread_id: reply.thread_id,
            parent_channel: &channel,
            // A reply that names the standing archive revives the thread
            // (architecture §4.6).
            revives: thread.archived.map(|stamp| hex::encode(stamp.hash.0)),
            message_id: message_id.clone(),
            body: reply.body,
        },
    )?;
    let copy = if reply.also_to_channel {
        let named = ThreadReplyRef {
            thread_id: reply.thread_id.to_owned(),
            message_id,
        };
        Some(prepare_broadcast(deps, community_id, &channel, reply.body, named).await?)
    } else {
        None
    };
    let posts = std::iter::once(OwnPost::entry(post))
        .chain(copy.clone())
        .collect();
    let mut places = deps.commit_posts(posts, draft).await?.into_iter();
    let place = places
        .next()
        .ok_or_else(|| ChannelError::Adapter("a stored reply has no place".into()))?;
    let sent = announce_reply(prepared, place, |envelope| {
        deps.send_to_mesh(community_id, envelope)
    });
    let copied = match copy.zip(places.next()) {
        Some((copy, place)) => Some(announce_post(deps, copy, place).await),
        None => None,
    };
    Ok((sent, copied))
}

/// A reply to send.
pub struct NewThreadReply<'a> {
    pub thread_id: &'a str,
    pub body: &'a str,
    /// Show it in the thread's channel too.
    pub also_to_channel: bool,
}

pub(super) fn prepare_reply<D: ChannelMessagingDeps>(
    deps: &D,
    community_id: &str,
    reply: ThreadReplyDraft<'_>,
) -> Result<(ChannelPost, PreparedThreadReply), ChannelError> {
    let sender_pseudonym = deps
        .my_pseudonym_hex(community_id)
        .ok_or_else(|| ChannelError::PseudonymKeyMissing(community_id.into()))?;
    let time = deps.stamp(community_id);
    let post = ChannelPost {
        governance_cut: Vec::new(),
        community: community_id.to_owned(),
        channel: reply.thread_id.to_owned(),
        message: reply.message_id.clone(),
        time,
        entry: PostEntry::ThreadReply {
            parent_channel: reply.parent_channel.to_owned(),
            body: reply.body.to_owned(),
            revives: reply.revives,
        },
    };
    let prepared = PreparedThreadReply {
        thread_id: reply.thread_id.to_owned(),
        message_id: reply.message_id,
        sender_pseudonym,
        time,
    };
    Ok((post, prepared))
}

/// The local echo and mesh notice for a reply that is about to be committed.
pub struct PreparedThreadReply {
    pub(super) thread_id: String,
    pub(super) message_id: String,
    pub(super) sender_pseudonym: String,
    pub(super) time: HybridTime,
}

/// Tell the mesh of a reply committed at `stream_place`. The outbox owns its
/// delivery from the commit on, so the notice is best effort.
pub fn announce_reply(
    prepared: PreparedThreadReply,
    stream_place: StreamPlace,
    notify: impl FnOnce(&CommunityEnvelope) -> Result<(), ChannelError>,
) -> ThreadReplySent {
    let sent = ThreadReplySent {
        message_id: prepared.message_id,
        sender_pseudonym: prepared.sender_pseudonym,
        time: prepared.time,
        stream_place,
        send_state: SendState::Queued,
    };
    let envelope = CommunityEnvelope::control(ControlPayload::ThreadMessageReceived {
        thread_id: prepared.thread_id,
        message_id: sent.message_id.clone(),
        sender_pseudonym: sent.sender_pseudonym.clone(),
        timestamp: sent.time.wall_ms / 1000,
        reply_to_id: None,
    });
    if let Err(error) = notify(&envelope) {
        tracing::warn!(%error, "thread reply queued; the mesh notice was not sent");
    }
    sent
}

enum HistoryReply<'a> {
    Verified(&'a OutboxItem, &'a ChannelMessage),
    Pending {
        reply: PendingThreadReply,
        author: String,
    },
}

impl HistoryReply<'_> {
    /// Where it stands in the thread.
    fn place(&self) -> HistoryPlace {
        let (time, author, stream_place) = match self {
            Self::Verified(item, message) => {
                (item.time, &message.sender_pseudonym, item.stream_place)
            }
            Self::Pending { reply, author } => (reply.time, author, reply.stream_place),
        };
        HistoryPlace::of(time, author, Some(stream_place), 0)
    }
}

/// Load a thread's replies from its authors' outboxes, each opened under
/// its exact generation at its position: the newest `limit` (at most 200)
/// that stand before `before`, oldest first, in the one order of every
/// conversation ([`HistoryPlace`]).
///
/// # Errors
/// The thread is unknown or the pending replies could not be loaded.
pub async fn load_thread_messages<D: ChannelMessagingDeps>(
    deps: &D,
    community_id: &str,
    thread_id: &str,
    limit: u32,
    before: Option<&HistoryPlace>,
) -> Result<Vec<ThreadMessageView>, ChannelError> {
    let thread = deps
        .thread_state(community_id, thread_id)
        .ok_or_else(|| ChannelError::Adapter("thread not found".into()))?;
    // A thread is a stream of its parent channel's key, tagged by its own id
    // (plan E3.3 "Channel tag").
    let scope = (deps.keys()).scope_for_text(community_id, thread.parent_channel_id);
    let replies = thread_replies(deps, community_id, thread_id).await?;
    let own = replies.my_pseudonym.as_deref();
    let mut history: Vec<_> = replies
        .verified
        .iter()
        .map(|(item, message)| HistoryReply::Verified(item, message))
        .collect();
    if let Some(author) = own {
        history.extend(
            replies
                .pending
                .into_iter()
                .map(|reply| HistoryReply::Pending {
                    reply,
                    author: author.to_owned(),
                }),
        );
    }
    if let Some(before) = before {
        history.retain(|reply| reply.place() < *before);
    }
    history.sort_by_cached_key(HistoryReply::place);
    let first = history.len().saturating_sub(limit.min(200) as usize);
    Ok(history
        .into_iter()
        .skip(first)
        .map(|reply| match reply {
            HistoryReply::Verified(item, message) => verified_reply_view(
                deps,
                scope,
                BodyPosition {
                    anchor: community_id,
                    channel_id: thread_id,
                    author: &item.author.0,
                    stream_place: item.stream_place,
                },
                item.time,
                message,
                item.admission.clone(),
                own == Some(&message.sender_pseudonym),
            ),
            HistoryReply::Pending { reply, author } => ThreadMessageView {
                admission: None,
                is_own: true,
                mentions_me: false,
                send_state: reply.send_state,
                sender_pseudonym: author,
                decryption_failed: false,
                body: reply.body,
                time: reply.time,
                server_message_id: Some(reply.message_id),
                mek_generation: None,
                stream_place: reply.stream_place,
            },
        })
        .collect())
}

/// Project one verified outbox reply as it appears in thread history.
pub fn verified_reply_view<D: ChannelMessagingDeps>(
    deps: &D,
    scope: KeyScope,
    position: BodyPosition<'_>,
    time: HybridTime,
    message: &ChannelMessage,
    admission: Option<PostAdmission>,
    is_own: bool,
) -> ThreadMessageView {
    let stream_place = position.stream_place;
    let body = if admission.is_none() {
        open_entry_body(
            &*deps.keys(),
            position.anchor,
            scope,
            message.mek_generation,
            position,
            &message.ciphertext,
        )
        .and_then(|body| String::from_utf8(body).ok())
    } else {
        None
    };
    ThreadMessageView {
        decryption_failed: admission.is_none() && body.is_none(),
        admission,
        is_own,
        mentions_me: !is_own
            && crate::mentions::message_mentions_me(deps, position.anchor, message),
        send_state: if is_own {
            SendState::Sent
        } else {
            SendState::Delivered
        },
        sender_pseudonym: message.sender_pseudonym.clone(),
        body: body.unwrap_or_default(),
        time,
        server_message_id: message.message_id.clone(),
        mek_generation: Some(message.mek_generation),
        stream_place,
    }
}

#[cfg(test)]
#[path = "messages_tests.rs"]
mod tests;
