//! Shared private helpers for the thread pipeline.

use std::collections::HashSet;

use rekindle_codec::community::channel_record::{ChannelMessage, ChannelRecordEntry};
use rekindle_types::id::ChannelId;

use crate::deps::{ChannelMessagingDeps, OutboxItem, PendingThreadReply};
use crate::error::ChannelError;

pub(super) fn hex_to_id_16(hex_str: &str) -> [u8; 16] {
    hex::decode(hex_str)
        .ok()
        .and_then(|bytes| bytes.try_into().ok())
        .unwrap_or([0u8; 16])
}

/// Look up parent channel type so create_thread can pick the right
/// auto-archive default. Returns "forum_post" when parent is a forum
/// channel, "public" otherwise.
pub(super) fn parent_thread_type<D: ChannelMessagingDeps>(
    deps: &D,
    community_id: &str,
    channel_id: &str,
) -> Result<String, ChannelError> {
    let gov_state = deps
        .governance_state(community_id)
        .ok_or_else(|| ChannelError::Adapter("governance state not loaded".into()))?;
    let channel = gov_state
        .channels
        .get(&ChannelId(hex_to_id_16(channel_id)))
        .ok_or_else(|| ChannelError::ChannelNotFound(channel_id.into()))?;
    Ok(if channel.channel_type == "forum" {
        "forum_post".to_string()
    } else {
        "public".to_string()
    })
}

pub(super) struct ThreadReplies {
    pub verified: Vec<(OutboxItem, ChannelMessage)>,
    pub pending: Vec<PendingThreadReply>,
    pub my_pseudonym: Option<String>,
}

/// The replies of `thread_id`: each message entry of the thread's stream
/// across its authors' outboxes, naming its own author. A verified entry
/// may still need causal admission.
pub(super) async fn thread_replies<D: ChannelMessagingDeps>(
    deps: &D,
    community_id: &str,
    thread_id: &str,
) -> Result<ThreadReplies, ChannelError> {
    let my_pseudonym = deps.my_pseudonym_hex(community_id);
    // Read the durable echoes before the network, so a reply landing
    // during the read remains visible. Prefer its verified copy if read.
    let mut pending = if my_pseudonym.is_some() {
        deps.pending_thread_replies(community_id, thread_id).await?
    } else {
        Vec::new()
    };
    let verified: Vec<_> = deps
        .read_outbox_entries(community_id, thread_id)
        .await
        .into_iter()
        .filter_map(|item| match &item.entry {
            ChannelRecordEntry::Message(m) if m.sender_pseudonym == hex::encode(item.author.0) => {
                let message = m.clone();
                Some((item, message))
            }
            _ => None,
        })
        .collect();
    if !pending.is_empty() {
        let own_ids: HashSet<_> = verified
            .iter()
            .filter(|(_, message)| my_pseudonym.as_deref() == Some(&message.sender_pseudonym))
            .filter_map(|(_, message)| message.message_id.as_deref())
            .collect();
        pending.retain(|reply| !own_ids.contains(reply.message_id.as_str()));
    }
    Ok(ThreadReplies {
        verified,
        pending,
        my_pseudonym,
    })
}

/// A thread's activity as its replies leave it.
pub(super) struct ThreadActivity {
    /// The newest counted reply's activity time in seconds, or creation time.
    pub last_activity: u64,
    pub message_count: u32,
    /// A reply names the standing archive passed in: the thread is live.
    pub revived: bool,
}

/// The activity of `thread_id`, judging its replies against the standing
/// manual archive `archived_op` (op hash hex).
pub(super) async fn thread_activity<D: ChannelMessagingDeps>(
    deps: &D,
    community_id: &str,
    thread_id: &str,
    archived_op: Option<&str>,
    created_at: u64,
) -> Result<ThreadActivity, ChannelError> {
    let mut replies = thread_replies(deps, community_id, thread_id).await?;
    replies
        .verified
        .retain(|(item, _)| item.admission.is_none());
    let last_activity = replies
        .verified
        .iter()
        .map(|(item, _)| item.time.wall_ms / 1000)
        .chain(
            replies
                .pending
                .iter()
                .map(|reply| reply.time.wall_ms / 1000),
        )
        .max()
        .unwrap_or(created_at);
    let revived = archived_op.is_some_and(|op| {
        replies
            .verified
            .iter()
            .any(|(_, message)| message.revives.as_deref() == Some(op))
    });
    Ok(ThreadActivity {
        last_activity,
        message_count: u32::try_from(replies.verified.len() + replies.pending.len())
            .unwrap_or(u32::MAX),
        revived,
    })
}
