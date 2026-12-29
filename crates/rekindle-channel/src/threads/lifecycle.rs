//! Thread creation and archival.

use rekindle_types::governance::{GovernanceEntry, ThreadStarter};
use rekindle_types::id::{ChannelId, ThreadId};

use super::policy::{default_auto_archive_seconds, validate_auto_archive_seconds};
use super::support::{hex_to_id_16, parent_thread_type};
use crate::deps::ChannelMessagingDeps;
use crate::error::ChannelError;

/// A thread to open.
pub struct NewThread<'a> {
    pub channel_id: &'a str,
    /// Its title, if it is given one.
    pub name: Option<&'a str>,
    pub starter: ThreadStarter,
    pub forum_tag: Option<String>,
    /// How long it stays open without a reply; its type's default when absent.
    pub auto_archive_seconds: Option<u64>,
}

/// Open `thread`; its id.
///
/// # Errors
/// Its channel is unknown, its timeout is not one offered, or the entry
/// failed.
pub async fn create_thread<D: ChannelMessagingDeps>(
    deps: &D,
    community_id: &str,
    thread: NewThread<'_>,
) -> Result<String, ChannelError> {
    let created = prepare_thread(deps, community_id, thread)?;
    deps.write_governance_entry(community_id, created.entry)
        .await?;
    Ok(created.id)
}

/// A thread's governance entry, before it is written.
pub struct ThreadCreation {
    pub id: String,
    pub entry: GovernanceEntry,
}

pub(super) fn prepare_thread<D: ChannelMessagingDeps>(
    deps: &D,
    community_id: &str,
    thread: NewThread<'_>,
) -> Result<ThreadCreation, ChannelError> {
    let thread_id = rekindle_utils::random::id_bytes_16();
    let thread_type = parent_thread_type(deps, community_id, thread.channel_id)?;
    let auto_archive_seconds = match thread.auto_archive_seconds {
        Some(secs) => validate_auto_archive_seconds(secs)?,
        None => default_auto_archive_seconds(&thread_type),
    };
    Ok(ThreadCreation {
        id: hex::encode(thread_id),
        entry: GovernanceEntry::ThreadCreated {
            thread_id: ThreadId(thread_id),
            parent_channel_id: ChannelId(hex_to_id_16(thread.channel_id)),
            name: thread.name.map(str::to_owned),
            starter: thread.starter,
            thread_type,
            invited: Vec::new(),
            forum_tag: thread.forum_tag,
            auto_archive_seconds,
        },
    })
}

/// Phase 19.e — archive a thread (writes a `ThreadArchived` governance entry).
pub async fn archive_thread<D: ChannelMessagingDeps>(
    deps: &D,
    community_id: &str,
    thread_id: &str,
) -> Result<(), ChannelError> {
    deps.write_governance_entry(
        community_id,
        GovernanceEntry::ThreadArchived {
            thread_id: ThreadId(hex_to_id_16(thread_id)),
        },
    )
    .await
}

/// Reopen `thread_id`: a `ThreadUnarchived` entry, later than its archive.
///
/// # Errors
/// We may neither manage threads nor be its creator, or the entry failed.
pub async fn unarchive_thread<D: ChannelMessagingDeps>(
    deps: &D,
    community_id: &str,
    thread_id: &str,
) -> Result<(), ChannelError> {
    deps.write_governance_entry(
        community_id,
        GovernanceEntry::ThreadUnarchived {
            thread_id: ThreadId(hex_to_id_16(thread_id)),
        },
    )
    .await
}
