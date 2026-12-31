//! The `channel_post` stream (plan E3.3, D22): our community channel post
//! is a row of its channel's stream `channel_post:<community>:<channel>`,
//! with the post's `messages` row as its echo. The stream's sender
//! (`HostChannel`'s `ChannelPostSender`, modelled on the `governance_op`
//! sender) drains the due rows in queue order onto our member record's
//! channel outbox (`M`/4); a row settles `sent` when the head we published
//! names its chain seq, and the outbox retries the rest. The user's Retry
//! of a failed post queues the same row again (the engine's retry).
//!
//! A post composed before we held its channel's key waits on its row in
//! state `awaiting_key` (plan E3.2 S7l, F9-1) until the key's install
//! releases it ([`ChannelPosts::release`]), its deadline (one day from
//! composition) fails it, or our departure discards it
//! ([`ChannelPosts::discard_community`]); a lock keeps it. A released or
//! retried post whose key is absent again is deferred by the sender.
//!
//! An attachment message is a post of the same stream (slice 7), its offer
//! on the row.

use std::sync::Arc;

use rekindle_channel::deps::PendingThreadReply;
use rekindle_db::repo::messages::channel::ChannelMessageInsert;
use rekindle_db::repo::{channels, drafts, outbox as repo, time_floors};
use rekindle_db::rusqlite::{self, Connection};
use rekindle_outbox::{
    Deadline, Entry, Outbox, OutboxError, OutboxRow, StateChange, StreamKind, OUTBOX_DEADLINE,
};
use rekindle_types::draft::SentDraft;
use rekindle_types::epoch::StreamPlace;
use rekindle_types::hybrid_time::TimeScope;
use rekindle_types::message::{ChannelPost, PostEntry, SendState};
use rekindle_types::own_post::OwnPost;

use super::{new_row::new_row, storage, HostOutbox, OutboxSlot};
use crate::host::runtime::Host;

/// The unlocked identity's `channel_post` stream.
pub struct ChannelPosts(pub(super) Arc<Outbox<HostOutbox>>);

/// The post a `channel_post` row carries.
///
/// # Errors
/// The row's payload is not a post.
pub fn post_of_row(row: &OutboxRow) -> Result<ChannelPost, String> {
    serde_json::from_slice(&row.payload).map_err(|e| format!("unreadable channel post row: {e}"))
}

pub(super) fn post_entry(post: &ChannelPost, deadline: Deadline) -> Result<Entry, OutboxError> {
    Ok(Entry {
        kind: StreamKind::ChannelPost,
        scope: post.scope(),
        client_id: post.message.clone(),
        payload: serde_json::to_vec(post).map_err(|e| storage(&e))?,
        deadline,
    })
}

/// A post's place in its stream. Every `channel_post` stream has an epoch, so
/// a row without one is a fault of the store.
pub(crate) fn placed(place: Option<StreamPlace>) -> Result<StreamPlace, OutboxError> {
    place.ok_or_else(|| OutboxError::Storage("a channel post's stream has no epoch".into()))
}

/// Read row-less echoes on exactly this thread's stream.
pub(crate) async fn pending_thread_replies(
    db: &rekindle_db::Db,
    owner: String,
    community: &str,
    thread: &str,
) -> Result<Vec<PendingThreadReply>, OutboxError> {
    let stream = StreamKind::ChannelPost.stream(&format!("{community}:{thread}"));
    let rows = db
        .call(move |conn| repo::pending_stream_rows(conn, &owner, &stream))
        .await
        .map_err(|e| storage(&e))?;
    let mut replies = Vec::new();
    for row in rows {
        let row = super::row_of(row)?;
        let post = post_of_row(&row).map_err(|e| storage(&e))?;
        if let PostEntry::ThreadReply { body, .. } = post.entry {
            replies.push(PendingThreadReply {
                message_id: post.message,
                body,
                time: post.time,
                stream_place: placed(row.place())?,
                send_state: row.state,
            });
        }
    }
    Ok(replies)
}

impl ChannelPosts {
    /// Store `posts` at the end of their streams, each with the message it
    /// shows here, and empty the draft they were typed as, in one transaction.
    /// Returns each one's place in its stream.
    ///
    /// # Errors
    /// The draft is not the one stored any more, or the storage failed.
    /// Nothing was stored.
    pub async fn commit(
        &self,
        posts: Vec<OwnPost>,
        draft: Option<SentDraft>,
    ) -> Result<Vec<StreamPlace>, OutboxError> {
        use rekindle_outbox::OutboxDeps as _;
        let mut rows = Vec::with_capacity(posts.len());
        for own in posts {
            let deadline = own.waits_until.map_or(Deadline::Horizon, Deadline::At);
            rows.push((self.0.new_row(post_entry(&own.post, deadline)?), own));
        }
        let (db, owner) = self.0.deps().db()?;
        let clock = Arc::clone(&self.0.deps().clock);
        let committed = db
            .call(move |conn| {
                let tx = conn.unchecked_transaction()?;
                if let Some(draft) = &draft {
                    if !drafts::take(&tx, &owner, draft, clock.now_ms())? {
                        return Ok(None);
                    }
                }
                let mut stored = Vec::with_capacity(rows.len());
                for (row, own) in rows {
                    let new = new_row(&tx, &clock, &owner, &row, None)?;
                    let place = store(&tx, &new, &own)?;
                    stored.push((row, own.shown.is_some(), place));
                }
                tx.commit()?;
                Ok(Some(stored))
            })
            .await
            .map_err(|e| storage(&e))?
            .ok_or(OutboxError::StaleDraft)?;
        let mut places = Vec::with_capacity(committed.len());
        for (row, is_shown, place) in committed {
            places.push(place);
            if is_shown {
                // Its echo tells the frontends of it.
                continue;
            }
            self.0.deps().publish(StateChange {
                stream: row.stream,
                stream_seq: i64::try_from(place.seq).map_err(|e| storage(&e))?,
                client_id: row.client_id,
                kind: row.kind,
                state: SendState::Queued,
                wedge_reason: None,
                retry: None,
            });
        }
        self.0.wake();
        Ok(places)
    }

    /// The posts waiting for their channel's key, of `community` only when
    /// given, each channel's first-composed first.
    ///
    /// # Errors
    /// The storage failed.
    pub async fn waiting(&self, community: Option<&str>) -> Result<Vec<ChannelPost>, OutboxError> {
        let (db, owner) = self.0.deps().db()?;
        let rows = db
            .call(move |conn| repo::waiting_for_key(conn, &owner))
            .await
            .map_err(|e| storage(&e))?;
        Ok(rows
            .into_iter()
            .filter_map(|row| post_of(&super::row_of(row).ok()?))
            .filter(|post| community.is_none_or(|c| post.community == c))
            .collect())
    }

    /// Release the waiting post `message` to its stream: `queued`, due now,
    /// with a write's deadline from now. `false` when it was not waiting.
    ///
    /// # Errors
    /// The storage failed.
    pub async fn release(&self, message: &str) -> Result<bool, OutboxError> {
        let now = self.0.deps().clock.now_ms_i64();
        let deadline =
            now.saturating_add(i64::try_from(OUTBOX_DEADLINE.as_millis()).unwrap_or(i64::MAX));
        let (db, owner) = self.0.deps().db()?;
        let message = message.to_owned();
        let changed = db
            .call(move |conn| repo::release_waiting(conn, &owner, &message, (now, deadline)))
            .await
            .map_err(|e| storage(&e))?;
        self.0.wake();
        Ok(changed)
    }

    /// We left `community`, or were removed from it: its posts still
    /// waiting for the key are discarded (as `mek_transfer`'s
    /// [`super::mek_transfer::DEPARTED`]). Returns them.
    ///
    /// # Errors
    /// The storage failed.
    pub async fn discard_community(
        &self,
        community: &str,
    ) -> Result<Vec<ChannelPost>, OutboxError> {
        let mut discarded = Vec::new();
        for post in self.waiting(Some(community)).await? {
            if self.0.discard(&post.message).await? {
                discarded.push(post);
            }
        }
        Ok(discarded)
    }

    /// Every state change of the outbox from now on.
    #[must_use]
    pub fn changes(&self) -> tokio::sync::broadcast::Receiver<rekindle_outbox::StateChange> {
        self.0.deps().subscribe()
    }

    /// The post of the row `client_id`, while it is on the outbox.
    ///
    /// # Errors
    /// The storage failed.
    pub async fn post(&self, client_id: &str) -> Result<Option<ChannelPost>, OutboxError> {
        use rekindle_outbox::OutboxDeps as _;
        Ok(self
            .0
            .deps()
            .row(client_id)
            .await?
            .as_ref()
            .and_then(post_of))
    }

    /// Every post of ours still unsettled in `community`'s `channel` will
    /// not reach its readers (our removal, plan E3.2 S9 on the outbox,
    /// E3.3): each settles `failed` with `reason`. Returns them.
    ///
    /// # Errors
    /// The storage failed.
    pub async fn fail_channel(
        &self,
        community: &str,
        channel: &str,
        reason: &str,
    ) -> Result<Vec<ChannelPost>, OutboxError> {
        let rows = (self.0)
            .settle_stream(
                StreamKind::ChannelPost,
                &format!("{community}:{channel}"),
                Err(reason.to_owned()),
            )
            .await?;
        Ok(rows.iter().filter_map(post_of).collect())
    }

    /// `message`'s write could not be made: its row settles `failed`.
    ///
    /// # Errors
    /// The storage failed.
    pub async fn fail(&self, message: &str) -> Result<bool, OutboxError> {
        self.0.discard(message).await
    }
}

/// Store `row`, which carries `own`, in the transaction `tx`. A post that shows
/// a message counts for its channel's slowmode.
fn store(tx: &Connection, row: &repo::NewRow<'_>, own: &OwnPost) -> rusqlite::Result<StreamPlace> {
    let (post, owner) = (&own.post, row.owner_key);
    let Some(shown) = &own.shown else {
        // The row is the only place this time is stored, so the floor is
        // raised with it: a restart cannot give the time out again.
        let scope = TimeScope::Community(post.community.clone());
        time_floors::raise(tx, owner, &scope, post.time)?;
        return repo::enqueue_post(tx, row, None, own.state());
    };
    let written = post.time.wall_ms_i64();
    channels::set_last_send(tx, owner, &post.community, &post.channel, written)?;
    let message = ChannelMessageInsert {
        owner_key: owner,
        community_id: &post.community,
        channel_id: &post.channel,
        sender_key: &shown.sender,
        body: &shown.body,
        time: post.time,
        stream_place: None,
        mek_generation: shown
            .mek_generation
            .map(|generation| i64::try_from(generation).unwrap_or(i64::MAX)),
        message_id: &post.message,
        chain: None,
        automod_blurred: false,
        forwarded_from_author: shown.forwarded_from.as_deref(),
        broadcast_of: shown.broadcast_of.as_ref(),
        flags: shown.flags,
        attachment_json: shown.attachment_json.as_deref(),
        send_state: own.state(),
        reply_to: shown.reply_to.as_deref(),
        mentions_me: false,
    };
    repo::enqueue_post(tx, row, Some(&message), own.state())
}

fn post_of(row: &OutboxRow) -> Option<ChannelPost> {
    match post_of_row(row) {
        Ok(post) => Some(post),
        Err(error) => {
            tracing::warn!(%error, client_id = %row.client_id, "channel post not settled");
            None
        }
    }
}

impl OutboxSlot {
    /// The running outbox's `channel_post` stream.
    pub(crate) fn channel_posts(&self) -> Option<ChannelPosts> {
        self.current.read().clone().map(ChannelPosts)
    }

    /// The lock one release of key-waiting posts holds
    /// ([`OutboxSlot::channel_releases`]).
    pub(crate) fn channel_release_lock(&self) -> Arc<tokio::sync::Mutex<()>> {
        Arc::clone(&self.channel_releases)
    }
}

impl Host {
    /// The unlocked identity's `channel_post` stream.
    #[must_use]
    pub fn channel_posts(&self) -> Option<ChannelPosts> {
        self.ctx.outbox.channel_posts()
    }
}
