//! Where a message stands in its conversation, and how a page of history is
//! asked for and answered. A page is asked for by place, never by time: many
//! messages can share a millisecond, and a page cut at one would drop the rest
//! of it.

use serde::{Deserialize, Serialize};

use crate::epoch::{Epoch, StreamPlace};
use crate::hybrid_time::HybridTime;

/// A message's place in the one order of every conversation: channel, thread,
/// DM and group. The fields are compared in the order they are written here,
/// which is the order the database sorts by. Every message carries its place,
/// and a client asks for the page before the oldest one it holds.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryPlace {
    pub time: HybridTime,
    /// Settles equal times: the sender's key or pseudonym, in hex.
    pub author: String,
    /// Its place in its author's stream; `None` for a row that is only ours
    /// (a gap marker, a timer notice), which comes first.
    pub stream_place: Option<StreamPlace>,
    /// The local row, which tells apart rows that have no stream place; 0 for
    /// one that has. No other member sees it.
    pub row: i64,
}

impl HistoryPlace {
    /// The place of a message of `author`, stored as `row`. A message has one
    /// place, whether a live event or its history tells it, so the row is
    /// kept only where nothing else tells it apart.
    #[must_use]
    pub fn of(
        time: HybridTime,
        author: impl Into<String>,
        stream_place: Option<StreamPlace>,
        row: i64,
    ) -> Self {
        Self {
            time,
            author: author.into(),
            stream_place,
            row: if stream_place.is_some() { 0 } else { row },
        }
    }
}

/// What a client asks an older page with: the place of the oldest message it
/// holds, and the epoch of the page that message came in.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryCursor {
    pub epoch: Epoch,
    pub place: HistoryPlace,
}

/// The answer to a request for history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum HistoryPage<T> {
    /// The messages asked for, oldest first.
    Messages {
        /// The history's epoch, for the cursor of the page before this one.
        epoch: Epoch,
        messages: Vec<T>,
    },
    /// The cursor is from a history this Host does not hold, so its place
    /// means nothing here: drop what is shown and load the newest page.
    Reset,
}

#[cfg(test)]
#[path = "history_place_tests.rs"]
mod tests;
