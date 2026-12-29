//! Our entries in channels and threads, committed on the outbox's
//! `channel_post` stream (plan E2.5) with the messages they show here, and the
//! stored rows read back (`rekindle_db::repo::messages::channel`).

use rekindle_channel::deps::{ChannelMessageRow, ChannelPost};
use rekindle_channel::error::ChannelError;
use rekindle_db::repo::messages::channel as rows;
use rekindle_outbox::OutboxError;
use rekindle_types::draft::SentDraft;
use rekindle_types::epoch::StreamPlace;
use rekindle_types::own_post::OwnPost;

use super::HostChannel;
use crate::host::adapters::outbox::ChannelPosts;

fn stored(e: impl std::fmt::Display) -> ChannelError {
    ChannelError::Adapter(format!("store: {e}"))
}

fn outbox(e: &OutboxError) -> ChannelError {
    match e {
        OutboxError::StaleDraft => ChannelError::StaleDraft,
        OutboxError::Storage(_) | OutboxError::NotRetryable(_) => {
            ChannelError::Adapter(format!("outbox: {e}"))
        }
    }
}

impl HostChannel {
    /// Commit `posts` ([`ChannelPosts::commit`]), each with the governance
    /// heads its readers judge it by; then the slowmode of their channels
    /// counts from them, and every frontend is told that the draft is empty.
    pub(super) async fn commit_posts_impl(
        &self,
        mut posts: Vec<OwnPost>,
        draft: Option<SentDraft>,
    ) -> Result<Vec<StreamPlace>, ChannelError> {
        let outgoing = self.channel_posts()?;
        for own in &mut posts {
            self.capture_cut(&mut own.post).await?;
        }
        let shown: Vec<ChannelPost> = (posts.iter())
            .filter(|own| own.shown.is_some())
            .map(|own| own.post.clone())
            .collect();
        let places = outgoing
            .commit(posts, draft.clone())
            .await
            .map_err(|e| outbox(&e))?;
        for post in shown {
            let written = post.time.wall_ms_i64();
            self.mark_last_send_at(&post.community, &post.channel, written);
        }
        if let Some(draft) = draft {
            self.ctx().publish_event(draft.emptied());
        }
        Ok(places)
    }

    pub(super) async fn find_message_impl(
        &self,
        channel_id: &str,
        message_id: &str,
    ) -> Option<ChannelMessageRow> {
        let (owner, db) = self.owner_and_db().ok()?;
        let (channel, message) = (channel_id.to_string(), message_id.to_string());
        let row = db
            .call(move |conn| rows::find_by_message_id(conn, &owner, &channel, &message))
            .await
            .inspect_err(|e| tracing::warn!(error = %e, "channel message lookup failed"))
            .ok()
            .flatten()?;
        Some(ChannelMessageRow {
            sender_key: row.sender_key,
            body: row.body,
            automod_blurred: row.automod_blurred,
            reply_to: row.reply_to,
        })
    }

    pub(super) fn channel_posts(&self) -> Result<ChannelPosts, ChannelError> {
        (self.ctx().outbox.channel_posts())
            .ok_or_else(|| ChannelError::Adapter("no unlocked outbox".into()))
    }

    async fn capture_cut(&self, post: &mut ChannelPost) -> Result<(), ChannelError> {
        if post.entry.needs_governance_cut() {
            post.governance_cut = rekindle_governance_runtime::post_cut::capture_post_cut(
                &self.gov,
                &post.community,
                None,
            )
            .await
            .map_err(stored)?;
        }
        Ok(())
    }

    pub(super) async fn waiting_posts_impl(&self, community_id: &str) -> Vec<ChannelPost> {
        let waiting = match self.channel_posts() {
            Ok(posts) => posts
                .waiting(Some(community_id))
                .await
                .map_err(|e| outbox(&e)),
            Err(error) => Err(error),
        };
        waiting.unwrap_or_else(|error| {
            tracing::warn!(%error, community = community_id, "waiting channel posts not read");
            Vec::new()
        })
    }

    /// Release the waiting post `message` to its stream; `false` when its
    /// row was not waiting.
    pub(super) async fn release_waiting_post_impl(&self, message: &str) -> bool {
        let moved = match self.channel_posts() {
            Ok(posts) => posts.release(message).await.map_err(|e| outbox(&e)),
            Err(error) => Err(error),
        };
        moved.unwrap_or_else(|error| {
            tracing::warn!(%error, message, "waiting channel post not moved");
            false
        })
    }

    pub(super) async fn fail_post_impl(&self, message: &str) {
        let failed = match self.channel_posts() {
            Ok(posts) => posts.fail(message).await.map(drop).map_err(|e| outbox(&e)),
            Err(error) => Err(error),
        };
        if let Err(error) = failed {
            tracing::warn!(%error, message, "failing the channel post failed");
        }
    }
}
