//! The epoch: an uninterrupted segment of time, and the numbers given out in
//! it. No two epochs of one scope overlap, and inside one time only moves
//! forward. A number is compared only after its epoch.

use serde::{Deserialize, Serialize};

/// An uninterrupted segment of time. What belongs to a later epoch replaces
/// what belongs to an earlier one. Only the node's time authority begins one,
/// and it is stored before anything carries it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Epoch(u64);

impl Epoch {
    /// The epoch that begins at `now_ms`, after `last`. It is the start time,
    /// so that an author whose store is lost still begins a later one with
    /// nobody to ask; or the number after `last` when the clock is behind it.
    #[must_use]
    pub fn begin(last: Option<Self>, now_ms: u64) -> Self {
        Self(last.map_or(now_ms, |Self(held)| now_ms.max(held.saturating_add(1))))
    }

    /// An epoch read back from storage, or from a verified message.
    #[must_use]
    pub const fn restored(epoch: u64) -> Self {
        Self(epoch)
    }

    /// As it is stored and sent.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// A number in one author's stream, with the epoch it was given in. A bare
/// number says nothing: a stream that begins again begins at 1. Compared by the
/// epoch, then by the number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamPlace {
    pub epoch: Epoch,
    /// Counted from 1 within the epoch.
    pub seq: u64,
}

#[cfg(test)]
#[path = "epoch_tests.rs"]
mod tests;
