//! A merged thread as the frontends are given it. The list, the event that
//! announces a thread and the Threads view all take it from here.

use rekindle_governance::state::ThreadState;
use rekindle_types::id::ThreadId;
use rekindle_types::read_position::MessageRef;
use rekindle_types::thread::ThreadInfo;

use crate::deps::ChannelMessagingDeps;
use crate::error::ChannelError;

/// The longest part of its first message an untitled thread is shown by.
const TITLE_CHARS: usize = 80;

/// `thread` before any reply: its last activity is its creation.
///
/// # Errors
/// The signed op that created it is not held.
pub async fn thread_info<D: ChannelMessagingDeps>(
    deps: &D,
    community_id: &str,
    id: ThreadId,
    thread: &ThreadState,
) -> Result<ThreadInfo, ChannelError> {
    let created_at = deps
        .thread_created_at(community_id, &thread.created.hash)
        .await?;
    Ok(ThreadInfo {
        id: hex::encode(id.0),
        channel_id: thread.parent_channel_id.to_hex(),
        name: thread_title(deps, thread).await,
        starter: MessageRef {
            author: thread.starter.author.to_hex(),
            message_id: thread.starter.message_id.clone(),
        },
        creator_pseudonym: thread.creator.to_hex(),
        forum_tag: thread.forum_tag.clone(),
        created_at,
        archived: thread.archived.is_some(),
        auto_archive_seconds: u32::try_from(thread.auto_archive_seconds).unwrap_or(u32::MAX),
        last_message_at: created_at,
        message_count: 0,
    })
}

/// What `thread` is called: the title it was given, else how its first message
/// begins. The words are never copied into the signed entry, where they would
/// outlive the message.
pub async fn thread_title<D: ChannelMessagingDeps>(deps: &D, thread: &ThreadState) -> String {
    if let Some(name) = &thread.name {
        return name.clone();
    }
    let channel = thread.parent_channel_id.to_hex();
    deps.find_channel_message_by_id(&channel, &thread.starter.message_id)
        .await
        .filter(|row| !row.automod_blurred && row.sender_key == thread.starter.author.to_hex())
        .and_then(|row| rekindle_utils::text::excerpt(&row.body, TITLE_CHARS))
        .unwrap_or_else(|| "Thread".to_owned())
}
