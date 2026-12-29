//! Thread listing.

use rekindle_types::thread::ThreadInfo;

use super::info::thread_info;
use super::policy::is_thread_archived;
use super::support::thread_activity;
use crate::deps::ChannelMessagingDeps;
use crate::error::ChannelError;

/// Phase 19.e — list threads (with archival status computed via
/// `is_thread_archived`).
pub async fn list_threads<D: ChannelMessagingDeps>(
    deps: &D,
    community_id: &str,
    channel_id: &str,
) -> Result<Vec<ThreadInfo>, ChannelError> {
    let gov_state = deps
        .governance_state(community_id)
        .ok_or_else(|| ChannelError::Adapter("governance state not loaded".into()))?;
    let mut out = Vec::new();
    let now = deps.now_secs();

    for (thread_id, thread) in gov_state
        .threads
        .iter()
        .filter(|(_, thread)| hex::encode(thread.parent_channel_id.0) == channel_id)
    {
        let mut dto = thread_info(deps, community_id, *thread_id, thread).await?;
        let archived_op = thread.archived.map(|stamp| hex::encode(stamp.hash.0));
        let activity = thread_activity(
            deps,
            community_id,
            &dto.id,
            archived_op.as_deref(),
            dto.created_at,
        )
        .await?;
        dto.last_message_at = activity.last_activity;
        dto.message_count = activity.message_count;
        dto.archived = is_thread_archived(
            archived_op.is_some() && !activity.revived,
            activity.last_activity,
            thread.auto_archive_seconds,
            now,
        );
        out.push(dto);
    }

    out.sort_by(|a, b| {
        b.last_message_at
            .cmp(&a.last_message_at)
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(out)
}

/// Phase 19.e — list only non-archived threads.
pub async fn list_active_threads<D: ChannelMessagingDeps>(
    deps: &D,
    community_id: &str,
    channel_id: &str,
) -> Result<Vec<ThreadInfo>, ChannelError> {
    let threads = list_threads(deps, community_id, channel_id).await?;
    Ok(threads.into_iter().filter(|t| !t.archived).collect())
}
