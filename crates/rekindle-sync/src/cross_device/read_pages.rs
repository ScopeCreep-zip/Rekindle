//! The pages of what was read, as an identity's devices share them.

use std::collections::BTreeMap;

use rekindle_types::cross_device_sync::{ReadStateEntry, READ_PAGES};
use rekindle_types::dht_layout::MAX_SUBKEY_SIZE;
use rekindle_types::read_position::ReadPosition;
use rekindle_types::subscription_events::ConversationRef;

/// What sealing a page adds to it: the nonce before it and the tag after it
/// (`rekindle_secrets::sync_key`).
const SEALING: usize = 12 + 16;

/// The page `conversation` is on.
#[must_use]
pub fn read_page_of(conversation: &ConversationRef) -> u32 {
    let (kind, community, id) = match conversation {
        ConversationRef::Channel { community, channel } => ("channel", community.as_str(), channel),
        ConversationRef::Thread { community, thread } => ("thread", community.as_str(), thread),
        ConversationRef::Dm { peer_key } => ("dm", "", peer_key),
        ConversationRef::GroupDm { group_id } => ("group_dm", "", group_id),
    };
    let mut hasher = blake3::Hasher::new();
    for part in [kind, community, id.as_str()] {
        // Its length first, so that no two names run into each other alike.
        hasher.update(&part.len().to_le_bytes());
        hasher.update(part.as_bytes());
    }
    let [a, b, c, d, ..] = *hasher.finalize().as_bytes();
    READ_PAGES.start + u32::from_le_bytes([a, b, c, d]) % (READ_PAGES.end - READ_PAGES.start)
}

/// What two devices read, joined, in one order whichever asks.
#[must_use]
pub fn merge_read_page(ours: &[ReadStateEntry], theirs: &[ReadStateEntry]) -> Vec<ReadStateEntry> {
    let mut positions: BTreeMap<&ConversationRef, ReadPosition> = BTreeMap::new();
    for entry in ours.iter().chain(theirs) {
        positions
            .entry(&entry.conversation)
            .or_default()
            .join(&entry.position);
    }
    positions
        .into_iter()
        .map(|(conversation, position)| ReadStateEntry {
            conversation: conversation.clone(),
            position,
        })
        .collect()
}

/// `entries` as a page is written, and how many did not fit: the longest are
/// left out first. The other devices then show those conversations as they
/// know them; a message nobody saw is never taken for read.
///
/// # Errors
/// An entry could not be written as JSON.
pub fn encode_read_page(
    mut entries: Vec<ReadStateEntry>,
) -> Result<(Vec<u8>, usize), serde_json::Error> {
    let mut left_out = 0;
    loop {
        let page = serde_json::to_vec(&entries)?;
        if page.len() + SEALING <= MAX_SUBKEY_SIZE {
            return Ok((page, left_out));
        }
        let longest = entries
            .iter()
            .enumerate()
            .max_by_key(|(_, entry)| entry.position.runs().count())
            .map(|(at, _)| at);
        let Some(longest) = longest else {
            return Ok((page, left_out));
        };
        entries.remove(longest);
        left_out += 1;
    }
}

#[cfg(test)]
#[path = "read_pages_tests.rs"]
mod tests;
