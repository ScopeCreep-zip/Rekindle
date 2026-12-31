//! The pipeline's events on the Host bus (plan E3.1 E2c): the echo of our
//! own post as a `ChannelMessageEvent::New`, and its delivery state as a
//! `ChannelMessageEvent::ChannelSendStatus`, which every frontend's windows
//! read on both modes; and a poll's change (`SocialEvent::PollChanged`).

use rekindle_channel::deps::SentChannelMessageEcho;
use rekindle_types::history_place::HistoryPlace;
use rekindle_types::key_format::pseudonym_hex;
use rekindle_types::message::SendState;
use rekindle_types::subscription_events::{ChannelMessageEvent, SocialEvent, SubscriptionEvent};

use rekindle_types::thread::thread_reply_key;

use super::HostChannel;
use crate::host::adapters::governance::community_profile::member_shown_name;

impl HostChannel {
    /// Our queued reaction to our own frontends, as a receiver of its gossip
    /// is told: the mesh never echoes a frame to its sender.
    pub(super) fn publish_own_reaction(
        &self,
        community_id: &str,
        channel_id: &str,
        message_id: &str,
        emoji: &str,
        added: bool,
    ) {
        let Some(reactor_pseudonym) = self.my_pseudonym_impl(community_id) else {
            return;
        };
        let (community, channel) = (community_id.to_owned(), channel_id.to_owned());
        let (message_id, emoji) = (message_id.to_owned(), emoji.to_owned());
        let event = if added {
            SocialEvent::ReactionAdded {
                community,
                channel,
                message_id,
                emoji,
                reactor_pseudonym,
            }
        } else {
            SocialEvent::ReactionRemoved {
                community,
                channel,
                message_id,
                emoji,
                reactor_pseudonym,
            }
        };
        self.ctx().publish_event(SubscriptionEvent::Social(event));
    }

    pub(super) fn echo_impl(&self, echo: &SentChannelMessageEcho) {
        self.ctx().publish_event(SubscriptionEvent::ChannelMessage(
            ChannelMessageEvent::New {
                community: echo.community_id.clone(),
                channel: echo.channel_id.clone(),
                message_id: echo.message_id.clone(),
                sender_pseudonym: echo.sender_pseudonym.clone(),
                place: HistoryPlace::of(
                    echo.time,
                    &echo.sender_pseudonym,
                    Some(echo.stream_place),
                    0,
                ),
                timestamp: echo.time.wall_ms,
                body: Some(echo.body.clone()),
                reply_to_message_id: echo.reply_to.clone(),
                forwarded_from_author: echo.forwarded_from_author.clone(),
                forwarded_from_name: self
                    .forward_name(&echo.community_id, echo.forwarded_from_author.as_deref()),
                broadcast_of: (echo.broadcast_of.as_ref())
                    .map(|reply| reply.keyed(&echo.sender_pseudonym)),
                automod_blurred: false,
                undecryptable: None,
            },
        ));
    }

    /// A forward's original `author` as `community_id` names a sender
    /// (plan E3.3): the member list's name, never the raw key. The echo,
    /// the ingest and history all name it here.
    pub(super) fn forward_name(&self, community_id: &str, author: Option<&str>) -> Option<String> {
        let author = author?;
        pseudonym_hex(author).ok()?;
        Some(member_shown_name(
            &self.ctx().communities,
            community_id,
            author,
        ))
    }

    /// Our post's `state` on the bus, with why it failed (`reason`, as the
    /// user reads it) when it did not go.
    pub(super) fn send_state_impl(
        &self,
        community_id: &str,
        channel_id: &str,
        message_id: &str,
        state: SendState,
        reason: Option<String>,
    ) {
        self.ctx().publish_event(SubscriptionEvent::ChannelMessage(
            ChannelMessageEvent::ChannelSendStatus {
                community: community_id.to_string(),
                channel: channel_id.to_string(),
                message_id: message_id.to_string(),
                state,
                reason,
            },
        ));
    }

    /// Row-less thread replies use the same status event as other posts.
    /// The event is keyed by the thread id from the composite stream scope.
    pub(super) fn thread_send_status(&self, change: &rekindle_outbox::StateChange) -> bool {
        if change.kind != rekindle_outbox::StreamKind::ChannelPost
            || !rekindle_channel::is_thread_reply_id(&change.client_id)
        {
            return false;
        }
        if let Some((community, thread)) = change
            .stream
            .strip_prefix("channel_post:")
            .and_then(|scope| scope.rsplit_once(':'))
        {
            let Ok(author) = self.pseudonym_credentials_impl(community) else {
                return true;
            };
            let message_id = thread_reply_key(&author.pseudonym.to_hex(), &change.client_id);
            let reason = match (&change.wedge_reason, change.state) {
                (None, SendState::Failed) => Some("the thread reply was discarded".to_owned()),
                (reason, _) => reason.clone(),
            };
            self.send_state_impl(community, thread, &message_id, change.state, reason);
        }
        true
    }

    /// A poll op of `poll_id` in `channel_id` landed on our outbox or was
    /// read from an author's: the poll's aggregate changed (plan E3.3 8c,
    /// `rekindle_channel::history::poll_states`), and a frontend re-reads
    /// the channel to show it. Nothing else tells it: a poll has no row
    /// and no gossip, and its create, vote and close are queued, so the
    /// read the frontend makes when its call returns precedes the write
    /// (walk 23 M53).
    pub(super) fn poll_changed(&self, community_id: &str, channel_id: &str, poll_id: &[u8; 16]) {
        self.ctx()
            .publish_event(SubscriptionEvent::Social(SocialEvent::PollChanged {
                community: community_id.to_owned(),
                channel: channel_id.to_owned(),
                poll_id: hex::encode(poll_id),
            }));
    }
}
