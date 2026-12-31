//! Reactions, threads and polls on the Host (plan E3.1 E3), on both modes:
//! each runs the `rekindle_channel` pipeline over [`HostChannel`] after the
//! permission the request needs. A reaction, poll or vote is a write to our
//! slot of the channel record plus a gossip; a thread is a governance entry
//! and, from its first message, its own record. Every reader takes them
//! from the record (the history merge, `get_poll_results`, the thread page).

use rekindle_channel::error::ChannelError;
use rekindle_channel::{ChannelMessagingDeps, NewThread, NewThreadReply};
use rekindle_db::repo::history_epochs;
use rekindle_db::repo::messages::channel_admission;
use rekindle_types::draft::SentDraft;
use rekindle_types::dto::channel_message::ChannelMessageView;
use rekindle_types::dto::community_capability::ChannelCapability;
use rekindle_types::history_place::{HistoryCursor, HistoryPage};
use rekindle_types::permissions;
use rekindle_types::subscription_events::ConversationRef;
use rekindle_types::thread::{thread_reply_key, ChannelCopy, ThreadInfo, ThreadReplyOutcome};

use super::HostChannel;

/// A poll to attach to our message.
pub(crate) struct NewPoll<'a> {
    pub channel_id: &'a str,
    pub message_id: &'a str,
    pub question: &'a str,
    pub answers: Vec<String>,
    pub multi_select: bool,
    pub duration_seconds: Option<u64>,
}

pub(super) fn message_view(view: rekindle_channel::ThreadMessageView) -> ChannelMessageView {
    let place = view.place();
    let server_message_id = view
        .server_message_id
        .map(|message_id| thread_reply_key(&view.sender_pseudonym, &message_id));
    ChannelMessageView {
        admission: view.admission,
        id: 0,
        place,
        sender_id: view.sender_pseudonym,
        body: view.body,
        decryption_failed: view.decryption_failed,
        undecryptable: None,
        automod_blurred: false,
        timestamp: view.time.wall_ms_i64(),
        is_own: view.is_own,
        server_message_id,
        // A reply stays with its thread; it answers no single message in it.
        reply_to_id: None,
        reactions: None,
        pinned: None,
        poll: None,
        forwarded_from_author: None,
        forwarded_from_name: None,
        broadcast_of: None,
        attachment: None,
        flags: 0,
        send_state: view.send_state,
        failure_reason: None,
        edited_at: None,
        removed_by: None,
        history_gap_through: None,
    }
}

impl HostChannel {
    /// The parent channel of `thread_id`.
    ///
    /// # Errors
    /// The merged governance of `community_id` holds no such thread.
    pub(crate) fn thread_parent(
        &self,
        community_id: &str,
        thread_id: &str,
    ) -> Result<String, ChannelError> {
        self.thread_state(community_id, thread_id)
            .map(|thread| thread.parent_channel_id.to_hex())
            .ok_or_else(|| ChannelError::InvalidId("thread not found".to_owned()))
    }

    pub(super) fn require(
        &self,
        community_id: &str,
        channel_id: &str,
        bits: u64,
    ) -> Result<(), ChannelError> {
        // Reads of a community we were removed from stay open; every
        // write is refused (plan E3.2 S9 own removal).
        if bits != permissions::VIEW_CHANNELS {
            self.refuse_removed(community_id)?;
        }
        self.require_channel_permission(community_id, Some(channel_id), bits)
    }

    /// Add (`added`) or take off our reaction `emoji` on `message_id`.
    ///
    /// # Errors
    /// We may not send messages here, or the write and the gossip failed.
    pub(crate) async fn react(
        &self,
        community_id: &str,
        channel_id: &str,
        message_id: &str,
        emoji: &str,
        added: bool,
    ) -> Result<(), ChannelError> {
        self.require(community_id, channel_id, permissions::SEND_MESSAGES)?;
        rekindle_channel::persist_reaction(
            self,
            community_id,
            channel_id,
            message_id,
            emoji,
            added,
        )
        .await?;
        self.publish_own_reaction(community_id, channel_id, message_id, emoji, added);
        Ok(())
    }

    /// Open a thread; its id. The governance merge refuses a thread type
    /// we may not create.
    ///
    /// # Errors
    /// Refused by governance, or the entry failed.
    pub(crate) async fn create_thread(
        &self,
        community_id: &str,
        thread: NewThread<'_>,
    ) -> Result<String, ChannelError> {
        self.require_thread_capability(
            community_id,
            thread.channel_id,
            ChannelCapability::CreatePublicThreads,
        )?;
        rekindle_channel::create_thread(self, community_id, thread).await
    }

    /// Archive `thread_id`.
    ///
    /// # Errors
    /// We may not manage threads, or the entry failed.
    pub(crate) async fn archive_thread(
        &self,
        community_id: &str,
        thread_id: &str,
    ) -> Result<(), ChannelError> {
        let channel = self.thread_parent(community_id, thread_id)?;
        self.require(community_id, &channel, permissions::MANAGE_THREADS)?;
        rekindle_channel::archive_thread(self, community_id, thread_id).await
    }

    /// Reopen `thread_id`: the governance validation admits a writer who
    /// manages threads or created this one, as every reader does.
    ///
    /// # Errors
    /// The thread is unknown, we may do neither, or the entry failed.
    pub(crate) async fn unarchive_thread(
        &self,
        community_id: &str,
        thread_id: &str,
    ) -> Result<(), ChannelError> {
        self.thread_parent(community_id, thread_id)?;
        rekindle_channel::unarchive_thread(self, community_id, thread_id).await
    }

    /// `channel_id`'s threads (only the open ones when `active_only`).
    ///
    /// # Errors
    /// We may not view the channel, or its governance is not loaded.
    pub(crate) async fn threads(
        &self,
        community_id: &str,
        channel_id: &str,
        active_only: bool,
    ) -> Result<Vec<ThreadInfo>, ChannelError> {
        self.require(community_id, channel_id, permissions::VIEW_CHANNELS)?;
        if active_only {
            rekindle_channel::list_active_threads(self, community_id, channel_id).await
        } else {
            rekindle_channel::list_threads(self, community_id, channel_id).await
        }
    }

    /// The latest `limit` messages of `thread_id`, only those that stand
    /// before `before` when given, oldest first.
    ///
    /// # Errors
    /// We may not view the parent channel, or the record read failed.
    pub(crate) async fn thread_messages(
        &self,
        community_id: &str,
        thread_id: &str,
        limit: u32,
        before: Option<HistoryCursor>,
    ) -> Result<HistoryPage<ChannelMessageView>, ChannelError> {
        let channel = self.thread_parent(community_id, thread_id)?;
        self.require(community_id, &channel, permissions::VIEW_CHANNELS)?;
        let (owner, db) = self.owner_and_db()?;
        let community = community_id.to_owned();
        let thread = thread_id.to_owned();
        let limit = limit.min(200);
        let read = db
            .call(move |conn| {
                let Some(open) = history_epochs::open(conn, &owner, before)? else {
                    return Ok(None);
                };
                let placeholders = channel_admission::page(
                    conn,
                    &owner,
                    &community,
                    &thread,
                    open.before.as_ref(),
                    limit,
                )?;
                Ok(Some((open, placeholders)))
            })
            .await
            .map_err(|e| ChannelError::Adapter(format!("store: {e}")))?;
        let Some((open, placeholders)) = read else {
            return Ok(HistoryPage::Reset);
        };
        let views = rekindle_channel::load_thread_messages(
            self,
            community_id,
            thread_id,
            limit,
            open.before.as_ref(),
        )
        .await?;
        let messages = views.into_iter().map(message_view).collect();
        Ok(HistoryPage::Messages {
            epoch: open.epoch,
            messages: super::history::with_placeholders(messages, placeholders, true, limit),
        })
    }

    /// Post `reply`, typed as the thread's draft at revision `draft` when
    /// given; our own frontends get the reply as a receiver does (plan E7.13
    /// M76), since the mesh never echoes it.
    ///
    /// # Errors
    /// We may not send in the parent channel's threads (`SEND_IN_THREADS`,
    /// Discord's model), or not in the channel when that was asked for too:
    /// then neither is sent. Or the commit failed; a mesh failure after it
    /// still answers `Queued`.
    pub(crate) async fn send_thread_message(
        &self,
        community_id: &str,
        reply: NewThreadReply<'_>,
        draft: Option<u64>,
    ) -> Result<ThreadReplyOutcome, ChannelError> {
        let (thread_id, body) = (reply.thread_id, reply.body);
        let channel = self.thread_parent(community_id, thread_id)?;
        self.require_thread_capability(community_id, &channel, ChannelCapability::SendInThreads)?;
        self.refuse_removed(community_id)?;
        let conversation = ConversationRef::thread(community_id, thread_id);
        let draft = SentDraft::at(draft, conversation, body, None);
        let (sent, copy) =
            rekindle_channel::send_thread_message(self, community_id, reply, draft).await?;
        let outcome = ThreadReplyOutcome {
            message_id: thread_reply_key(&sent.sender_pseudonym, &sent.message_id),
            send_state: sent.send_state,
            channel_copy: copy.map(|copy| ChannelCopy {
                message_id: copy.message_id,
                send_state: copy.state,
            }),
        };
        self.publish_own_reply(community_id, thread_id, body, sent)
            .await;
        Ok(outcome)
    }

    /// Attach a poll to our message; the poll's id.
    ///
    /// # Errors
    /// We may not send polls, or the write failed.
    pub(crate) async fn create_poll(
        &self,
        community_id: &str,
        poll: NewPoll<'_>,
    ) -> Result<String, ChannelError> {
        self.require(community_id, poll.channel_id, permissions::SEND_POLLS)?;
        rekindle_channel::persist_poll_create(
            self,
            community_id,
            poll.channel_id,
            poll.message_id,
            poll.question,
            poll.answers,
            poll.multi_select,
            poll.duration_seconds,
        )
        .await
    }

    /// Vote `selected_answers` in `poll_id`.
    ///
    /// # Errors
    /// We may not send messages here, the vote is not valid for the poll,
    /// or the write failed.
    pub(crate) async fn vote_poll(
        &self,
        community_id: &str,
        channel_id: &str,
        poll_id: &str,
        selected_answers: Vec<u8>,
    ) -> Result<(), ChannelError> {
        self.require(community_id, channel_id, permissions::SEND_MESSAGES)?;
        rekindle_channel::persist_poll_vote(
            self,
            community_id,
            channel_id,
            poll_id,
            selected_answers,
        )
        .await
    }

    /// Close `poll_id`: its author may, and a member who manages messages.
    ///
    /// # Errors
    /// We are neither, or the write failed.
    pub(crate) async fn close_poll(
        &self,
        community_id: &str,
        channel_id: &str,
        poll_id: &str,
    ) -> Result<(), ChannelError> {
        let moderator = self
            .require(community_id, channel_id, permissions::MANAGE_MESSAGES)
            .is_ok();
        rekindle_channel::persist_poll_close(self, community_id, channel_id, poll_id, moderator)
            .await
    }

    /// `poll_id`'s vote count per answer.
    ///
    /// # Errors
    /// We may not view the channel, or the record read failed.
    pub(crate) async fn poll_results(
        &self,
        community_id: &str,
        channel_id: &str,
        poll_id: &str,
    ) -> Result<Vec<u32>, ChannelError> {
        self.require(community_id, channel_id, permissions::VIEW_CHANNELS)?;
        rekindle_channel::get_poll_results(self, community_id, channel_id, poll_id).await
    }
}
