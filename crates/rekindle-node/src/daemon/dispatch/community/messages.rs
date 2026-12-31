//! Channel messages (plan E3.1 E2): send, forward, change and read them, a
//! moderator's deletes, typing and the channel we are in.

use std::future::{ready, Future};

use rekindle_channel::{ChannelSendResult, ForwardChannelMessageParams};
use rekindle_ipc::protocol::community::messages::{
    ChannelMessageAdminDelete, ChannelMessageBulkDelete, ChannelMessageDelete, ChannelMessageEdit,
    ChannelMessageForward, ChannelMessages, ChannelSend, ChannelSetActive, ChannelTyping,
};
use rekindle_ipc::protocol::{Answer, Handle, Refusal};
use rekindle_types::dto::community_acts::ChannelPosted;

use super::Communities;
use crate::daemon::dispatch::DaemonContext;
use crate::host::adapters::channel::changes::MessageChange;
use crate::host::adapters::channel::refusal;
use crate::host::adapters::governance::channel_messages::community_of_channel;

/// The community of `channel` (a channel id).
fn community_of(ctx: &DaemonContext, channel: &str) -> Result<String, Refusal> {
    community_of_channel(ctx, channel).ok_or_else(|| Refusal::new(404, "channel not found"))
}

/// What the Host took for `channel` of `community`, which is synced to it.
fn posted(
    ctx: &DaemonContext,
    community: &str,
    channel: &str,
    sent: ChannelSendResult,
) -> ChannelPosted {
    ctx.communities.mark_channel_synced(community, channel);
    ChannelPosted {
        status: sent.state,
        message_id: sent.message_id,
        timestamp: sent.timestamp_ms,
    }
}

impl Communities<'_> {
    /// A community's anchor and one of its channels' hex id.
    fn target(&self, community: &str, channel: &str) -> Result<(String, String), Refusal> {
        let community = self.anchor(community)?;
        let channel = self.channel_id(&community, channel)?;
        Ok((community, hex::encode(channel.0)))
    }

    /// Edit or delete our message `message_id` in `channel` (plan E3.1 E2):
    /// an entry in our record (plan E3.3).
    async fn change(
        &self,
        channel: &str,
        message_id: &str,
        change: MessageChange,
    ) -> Result<(), Refusal> {
        let community = community_of(self.ctx, channel)?;
        self.channel()
            .change_own_message(&community, channel, message_id, change)
            .await
            .map_err(|e| refusal(&e, "message change"))
    }
}

impl Handle<ChannelSend> for Communities<'_> {
    async fn handle(&self, r: ChannelSend) -> Answer<ChannelSend> {
        let (community, channel) = self.target(&r.community, &r.channel)?;
        let sent = self
            .channel()
            .send(&community, &channel, &r.body, r.reply_to, r.draft)
            .await
            .map_err(|e| refusal(&e, "channel send"))?;
        Ok(posted(self.ctx, &community, &channel, sent))
    }
}

/// The real-app suite's post, which skips our own permission check so that
/// the readers' is what refuses it.
#[cfg(all(feature = "webdriver-test", debug_assertions))]
pub(in crate::daemon::dispatch) async fn post_skipping_local_permission(
    ctx: &DaemonContext,
    channel: &str,
    body: &str,
    reply_to: Option<String>,
) -> Result<ChannelPosted, Refusal> {
    let community = community_of(ctx, channel)?;
    let sent = crate::host::adapters::channel::HostChannel::for_post_skipping_local_permission(ctx)
        .send(&community, channel, body, reply_to, None)
        .await
        .map_err(|e| refusal(&e, "channel send"))?;
    Ok(posted(ctx, &community, channel, sent))
}

impl Handle<ChannelMessageForward> for Communities<'_> {
    async fn handle(&self, r: ChannelMessageForward) -> Answer<ChannelMessageForward> {
        let (source_community, source_channel) =
            self.target(&r.source_community, &r.source_channel)?;
        let (dest_community, dest_channel) = self.target(&r.dest_community, &r.dest_channel)?;
        let sent = self
            .channel()
            .forward(ForwardChannelMessageParams {
                source_community: &source_community,
                source_channel: &source_channel,
                source_message: &r.source_message,
                dest_community: &dest_community,
                dest_channel: &dest_channel,
            })
            .await
            .map_err(|e| refusal(&e, "forward"))?;
        Ok(posted(self.ctx, &dest_community, &dest_channel, sent))
    }
}

impl Handle<ChannelMessageEdit> for Communities<'_> {
    async fn handle(&self, r: ChannelMessageEdit) -> Answer<ChannelMessageEdit> {
        self.change(
            &r.channel,
            &r.message_id,
            MessageChange::Edit { body: r.body },
        )
        .await
    }
}

impl Handle<ChannelMessageDelete> for Communities<'_> {
    async fn handle(&self, r: ChannelMessageDelete) -> Answer<ChannelMessageDelete> {
        self.change(&r.channel, &r.message_id, MessageChange::Delete)
            .await
    }
}

impl Handle<ChannelMessageAdminDelete> for Communities<'_> {
    async fn handle(&self, r: ChannelMessageAdminDelete) -> Answer<ChannelMessageAdminDelete> {
        let (community, channel) = self.target(&r.community, &r.channel)?;
        Ok(self
            .governance()
            .admin_delete_message(&community, &channel, &r.message_id, r.reason.as_deref())
            .await?)
    }
}

impl Handle<ChannelMessageBulkDelete> for Communities<'_> {
    async fn handle(&self, r: ChannelMessageBulkDelete) -> Answer<ChannelMessageBulkDelete> {
        let (community, channel) = self.target(&r.community, &r.channel)?;
        Ok(self
            .governance()
            .bulk_delete_messages(&community, &channel, &r.message_ids, r.reason.as_deref())
            .await?)
    }
}

/// A page of a channel's history (plan E3.1 E2c).
impl Handle<ChannelMessages> for Communities<'_> {
    async fn handle(&self, r: ChannelMessages) -> Answer<ChannelMessages> {
        let channel = self.channel();
        // A withdrawn community's channel reads no history (defect 160): its
        // window keeps what it already shows, and hears no "not found".
        let page = if crate::host::join_withdrawal::holds_channel(self.ctx, &r.channel) {
            channel.empty_page(r.before).await
        } else {
            let community = community_of(self.ctx, &r.channel)?;
            channel
                .history(&community, &r.channel, r.before, r.limit)
                .await
        };
        page.map_err(|e| refusal(&e, "channel history"))
    }
}

impl Handle<ChannelTyping> for Communities<'_> {
    fn handle(&self, r: ChannelTyping) -> impl Future<Output = Answer<ChannelTyping>> + Send {
        ready(
            self.target(&r.community, &r.channel)
                .and_then(|(community, channel)| {
                    self.governance()
                        .report_channel_draft(&community, &channel, r.typing)
                        .map_err(|e| Refusal::new(500, format!("typing: {e}")))
                }),
        )
    }
}

impl Handle<ChannelSetActive> for Communities<'_> {
    fn handle(&self, r: ChannelSetActive) -> impl Future<Output = Answer<ChannelSetActive>> + Send {
        let location = match r.channel {
            Some(channel) => self
                .target(&r.community, &channel)
                .map(|(community, channel)| (community, Some(channel))),
            None => self.anchor(&r.community).map(|community| (community, None)),
        };
        ready(location.and_then(|(community, channel)| {
            self.governance()
                .set_active_channel(&community, channel, r.kind == "voice")
                .map_err(|e| Refusal::new(404, format!("active channel: {e}")))
        }))
    }
}
