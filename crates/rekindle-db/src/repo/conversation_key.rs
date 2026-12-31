//! A conversation of any kind as the tables that keep one row for each name
//! it: `kind`, `conversation_id` and, for a channel or a thread,
//! `community_id`, since a member of one community could reuse the id of
//! another's.

use rekindle_types::subscription_events::ConversationRef;
use rusqlite::{params, Connection, OptionalExtension as _};

pub(super) struct Key<'a> {
    pub(super) kind: &'static str,
    pub(super) id: &'a str,
    pub(super) community: Option<&'a str>,
}

impl<'a> Key<'a> {
    pub(super) fn of(conversation: &'a ConversationRef) -> Self {
        let (kind, id) = match conversation {
            ConversationRef::Channel { channel, .. } => ("channel", channel),
            ConversationRef::Thread { thread, .. } => ("thread", thread),
            ConversationRef::Dm { peer_key } => ("dm", peer_key),
            ConversationRef::GroupDm { group_id } => ("group_dm", group_id),
        };
        Self {
            kind,
            id,
            community: conversation.community(),
        }
    }

    /// The name our own messages carry here: our identity key, or our
    /// pseudonym in the community.
    pub(super) fn ourselves(
        &self,
        conn: &Connection,
        owner: &str,
    ) -> rusqlite::Result<Option<String>> {
        let Some(community) = self.community else {
            return Ok(Some(owner.to_owned()));
        };
        let held = conn
            .query_row(
                "SELECT my_pseudonym_key FROM communities WHERE owner_key = ?1 AND id = ?2",
                params![owner, community],
                |row| row.get(0),
            )
            .optional()?;
        Ok(held.flatten())
    }
}

/// The conversation in the columns `kind`, `conversation_id` and
/// `community_id`.
///
/// # Errors
/// A column is missing, or together they name no conversation.
pub(super) fn conversation_in(row: &rusqlite::Row<'_>) -> rusqlite::Result<ConversationRef> {
    let kind: String = row.get("kind")?;
    let id: String = row.get("conversation_id")?;
    let community: Option<String> = row.get("community_id")?;
    match (kind.as_str(), community) {
        ("channel", Some(community)) => Ok(ConversationRef::Channel {
            community,
            channel: id,
        }),
        ("thread", Some(community)) => Ok(ConversationRef::Thread {
            community,
            thread: id,
        }),
        ("dm", None) => Ok(ConversationRef::Dm { peer_key: id }),
        ("group_dm", None) => Ok(ConversationRef::GroupDm { group_id: id }),
        _ => Err(rusqlite::Error::FromSqlConversionFailure(
            row.as_ref().column_index("kind")?,
            rusqlite::types::Type::Text,
            format!("no conversation of kind {kind}").into(),
        )),
    }
}
