//! A thread's control messages from the mesh (plan E3.1 E3f), on both
//! modes: a `ThreadMessageReceived` from its authenticated sender stores
//! the reply that sender's verified outbox entry carries, opened from the
//! thread record exactly as the thread view reads it (the notice is only a
//! hint: its claimed author and fields are never stored).
//! The notification does not carry the stream place its body's AAD binds, so
//! the reply is read from the record
//! once the write is readable there (the gossip can outrun the DHT write).
//! Our own reply is stored and published the same way at send (plan E7.13
//! M76): the mesh never echoes a frame to its sender, so without it the
//! author's own window never showed the reply (Signal, Discord: the
//! author's view changes at once).
//!
//! A thread and its archive state change only from signed
//! governance ops (`ThreadCreated` / `ThreadArchived` entries, merged and
//! projected by `governance/thread_events.rs`), never from an unsigned
//! gossip frame (threat model: unsigned frames never change state; plan
//! E3.2 S8-E).

use rekindle_channel::ThreadMessageView;
use rekindle_channel::{error::ChannelError, ChannelMessagingDeps as _};
use rekindle_codec::community::envelope::ControlPayload;
use rekindle_db::repo::threads::{self, ThreadMessageRow};
use rekindle_lifecycle::SessionScope;
use rekindle_types::epoch::StreamPlace;
use rekindle_types::history_place::HistoryPlace;
use rekindle_types::hybrid_time::HybridTime;
use rekindle_types::id::{ChannelId, PseudonymKey};
use rekindle_types::subscription_events::{
    ConversationRef, SocialEvent, SubscriptionEvent, WorkspaceEvent,
};
use rekindle_types::thread::thread_reply_key;

use super::{received::ReceivedPost, HostChannel};

/// The most replies one read of the thread record looks through.
const REPLY_SCAN: u32 = 200;

impl HostChannel {
    /// Deliver a reply whose original mesh notice could not open its body
    /// while the cut was held.
    pub(super) async fn publish_admitted_reply(&self, post: &ReceivedPost, parent: &str) {
        if let Err(error) = self.deliver_admitted_reply(post, parent).await {
            tracing::warn!(%error, "admitted thread reply projection failed");
        }
    }

    async fn deliver_admitted_reply(
        &self,
        post: &ReceivedPost,
        parent: &str,
    ) -> Result<(), ChannelError> {
        let (Some(parent), Some(message_id)) =
            (ChannelId::from_hex(parent), &post.message.message_id)
        else {
            return Err(ChannelError::InvalidId(post.channel_id.clone()));
        };
        let author = PseudonymKey::from_hex_lossy(&post.message.sender_pseudonym);
        let keys = self.keys();
        let at = post.body_at();
        let position = rekindle_channel::send::BodyPosition {
            anchor: at.anchor,
            channel_id: &post.channel_id,
            author: &author.0,
            stream_place: at.stream_place,
        };
        let Some(body) = rekindle_channel::outbox_seal::open_entry_body(
            &*keys,
            &post.community_id,
            keys.scope_for_text(&post.community_id, parent),
            post.message.mek_generation,
            position,
            &post.message.ciphertext,
        )
        .and_then(|body| String::from_utf8(body).ok()) else {
            return Ok(());
        };
        let reply = Reply {
            community: post.community_id.clone(),
            thread_id: post.channel_id.clone(),
            message_id: message_id.clone(),
            author: post.message.sender_pseudonym.clone(),
            body,
            time: post.time,
            stream_place: at.stream_place,
            mentions_me: rekindle_channel::mentions::message_mentions_me(
                self,
                &post.community_id,
                &post.message,
            ),
        };
        let event = reply.posted();
        if self.store_reply(reply).await? {
            self.ctx().publish_event(SubscriptionEvent::Social(event));
            self.publish_thread_unread(&post.community_id, &post.channel_id)
                .await;
        }
        Ok(())
    }

    /// A reply was stored in `thread_id`: publish what is unread there.
    async fn publish_thread_unread(&self, community_id: &str, thread_id: &str) {
        let thread = ConversationRef::thread(community_id, thread_id);
        let host = crate::host::adapters::friends::HostFriends::of(self.ctx());
        rekindle_transport::operations::reading::publish_unread(&host, &thread).await;
    }

    /// Store one thread control message of `community_id` from its
    /// authenticated `sender`; the event the shell shows, or `None` when it
    /// is no thread message, its row could not be stored, or no verified
    /// reply backs it. The envelope is only a hint (threat model: unsigned
    /// frames never change state): a reply is materialised only from the
    /// verified outbox entry for its `message_id` whose author is `sender`,
    /// and shows that author, body and commit time; an envelope naming
    /// another author, or one no readable entry of its sender backs, stores
    /// nothing and publishes nothing.
    pub async fn on_thread_control(
        &self,
        community_id: &str,
        sender: &str,
        payload: &ControlPayload,
        scope: &SessionScope,
    ) -> Option<SocialEvent> {
        let ControlPayload::ThreadMessageReceived {
            thread_id,
            message_id,
            sender_pseudonym: claimed,
            ..
        } = payload
        else {
            return None;
        };
        if !claimed.eq_ignore_ascii_case(sender) {
            tracing::debug!(
                community_id,
                "thread reply dropped: the notice names another author than its sender"
            );
            return None;
        }
        let Some(verified) = self
            .verified_reply(community_id, thread_id, message_id, sender, scope)
            .await
        else {
            tracing::debug!(
                community_id,
                "thread reply dropped: no readable verified entry of its sender backs it"
            );
            return None;
        };
        let reply = Reply {
            community: community_id.to_owned(),
            thread_id: thread_id.clone(),
            message_id: message_id.clone(),
            author: verified.sender_pseudonym,
            body: verified.body,
            time: verified.time,
            stream_place: verified.stream_place,
            mentions_me: verified.mentions_me,
        };
        let event = reply.posted();
        match self.store_reply(reply).await {
            Ok(true) => {}
            Ok(false) => return None,
            Err(error) => {
                tracing::warn!(%error, "a verified thread reply was not stored");
                return None;
            }
        }
        self.publish_thread_unread(community_id, thread_id).await;
        Some(event)
    }

    /// Publish our durably queued reply to our own frontends. Its local
    /// search row is a projection of the outbox, so a write failure there
    /// does not suppress the echo.
    pub(crate) async fn publish_own_reply(
        &self,
        community_id: &str,
        thread_id: &str,
        body: &str,
        sent: rekindle_channel::ThreadReplySent,
    ) {
        let reply = Reply {
            community: community_id.to_owned(),
            thread_id: thread_id.to_owned(),
            message_id: sent.message_id,
            author: sent.sender_pseudonym,
            body: body.to_owned(),
            time: sent.time,
            stream_place: sent.stream_place,
            mentions_me: false,
        };
        let event = reply.posted();
        if let Err(error) = self.store_reply(reply).await {
            tracing::warn!(%error, "own thread reply projection was not stored");
        }
        self.ctx().publish_event(SubscriptionEvent::Social(event));
    }

    /// Store `reply` under its author, and say so when that makes the user
    /// follow its thread. Whether it was new.
    async fn store_reply(&self, reply: Reply) -> Result<bool, ChannelError> {
        let (owner, db) = self.owner_and_db()?;
        let (community, thread_id) = (reply.community.clone(), reply.thread_id.clone());
        let me = self.my_pseudonym_hex(&community);
        let concerns_me = me
            .zip(self.thread_state(&community, &thread_id))
            .is_some_and(|(me, thread)| {
                [&thread.creator, &thread.starter.author]
                    .map(PseudonymKey::to_hex)
                    .contains(&me)
            });
        let stored = db
            .call(move |conn| {
                let row = ThreadMessageRow {
                    thread_id: &reply.thread_id,
                    message_id: &reply.message_id,
                    sender_pseudonym: &reply.author,
                    body: &reply.body,
                    time: reply.time,
                    stream_place: reply.stream_place,
                    reply_to_id: None,
                    mentions_me: reply.mentions_me,
                    concerns_me,
                };
                threads::insert_message(conn, &owner, &reply.community, &row)
            })
            .await
            .map_err(|e| ChannelError::Adapter(format!("store: {e}")))?;
        if stored.now_followed {
            let changed = WorkspaceEvent::ThreadFollowChanged {
                community,
                thread_id,
                following: true,
            };
            self.ctx()
                .publish_event(SubscriptionEvent::Workspace(changed));
        }
        Ok(stored.new)
    }

    /// The verified reply `message_id` of `sender` in `thread_id`, read
    /// from the thread record on the shared backoff until it is readable
    /// and opens (the notice can outrun the write or the key), or `None`
    /// once the retries end or the scope stops.
    async fn verified_reply(
        &self,
        community_id: &str,
        thread_id: &str,
        message_id: &str,
        sender: &str,
        scope: &SessionScope,
    ) -> Option<ThreadMessageView> {
        let stop = scope.token();
        for attempt in 0..rekindle_records::retry::MAX_RETRIES {
            if let Ok(messages) = rekindle_channel::load_thread_messages(
                self,
                community_id,
                thread_id,
                REPLY_SCAN,
                None,
            )
            .await
            {
                if let Some(reply) = sender_reply(messages, message_id, sender) {
                    return Some(reply);
                }
            }
            let wait = rekindle_records::retry::backoff_duration(attempt);
            stop.run_until_cancelled(tokio::time::sleep(wait)).await?;
        }
        None
    }
}

/// The reply `message_id` among the verified `replies` (each naming its
/// outbox's author) whose author is `sender` and whose body opened.
fn sender_reply(
    replies: Vec<ThreadMessageView>,
    message_id: &str,
    sender: &str,
) -> Option<ThreadMessageView> {
    replies.into_iter().find(|m| {
        m.server_message_id.as_deref() == Some(message_id)
            && m.sender_pseudonym.eq_ignore_ascii_case(sender)
            && !m.decryption_failed
            && m.admission.is_none()
    })
}

/// A reply whose author is known: read from their verified outbox, or ours.
struct Reply {
    community: String,
    thread_id: String,
    /// The raw outbox id, which is its author's own.
    message_id: String,
    author: String,
    body: String,
    time: HybridTime,
    stream_place: StreamPlace,
    mentions_me: bool,
}

impl Reply {
    /// What the frontends are told, at the place its history will list it.
    fn posted(&self) -> SocialEvent {
        SocialEvent::ThreadMessagePosted {
            community: self.community.clone(),
            thread_id: self.thread_id.clone(),
            message_id: thread_reply_key(&self.author, &self.message_id),
            sender_pseudonym: self.author.clone(),
            place: HistoryPlace::of(self.time, &self.author, Some(self.stream_place), 0),
            timestamp: self.time.wall_ms,
            body: self.body.clone(),
            reply_to_id: None,
        }
    }
}

#[cfg(test)]
#[path = "thread_receive_tests.rs"]
mod tests;
