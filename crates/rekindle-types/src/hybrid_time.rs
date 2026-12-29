//! When a message was written, as every member orders it. This is the value
//! only. The node's time authority gives it out; nothing else makes one for a
//! new message.

use serde::{Deserialize, Serialize};

use crate::subscription_events::{ConversationContext, ConversationRef};

/// Conversations that share an order, and in which a person has one name. A
/// community's channels and threads are one scope. The time authority and its
/// stored floors are kept by this.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TimeScope {
    Community(String),
    Dm(String),
    GroupDm(String),
    /// What the Host itself orders for its own user: its event stream, its
    /// history, and the documents this identity's devices share. Nothing of
    /// this scope reaches anyone else.
    Host,
}

impl From<&ConversationRef> for TimeScope {
    fn from(conversation: &ConversationRef) -> Self {
        match conversation {
            ConversationRef::Channel { community, .. }
            | ConversationRef::Thread { community, .. } => Self::Community(community.clone()),
            ConversationRef::Dm { peer_key } => Self::Dm(peer_key.clone()),
            ConversationRef::GroupDm { group_id } => Self::GroupDm(group_id.clone()),
        }
    }
}

impl From<&ConversationContext> for TimeScope {
    fn from(conversation: &ConversationContext) -> Self {
        match conversation {
            ConversationContext::Dm { peer_key } => Self::Dm(peer_key.clone()),
            ConversationContext::GroupDm { group_id } => Self::GroupDm(group_id.clone()),
        }
    }
}

/// A place in a conversation's order: the writer's wall clock, moved past
/// everything the writer had already seen there. An answer therefore always
/// sorts after what it answers. Equal times are settled by the author, then by
/// the author's own stream, so the order is total.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub struct HybridTime {
    /// Milliseconds since the epoch. Compared first.
    pub wall_ms: u64,
    /// Tells apart times within one millisecond, or while the wall clock is
    /// behind what was seen.
    pub tick: u32,
}

impl HybridTime {
    /// A wall time alone, for a frame that nothing orders (typing, an ack, a
    /// control). A message's time comes from the node's time authority.
    #[must_use]
    pub const fn unordered(wall_ms: u64) -> Self {
        Self { wall_ms, tick: 0 }
    }

    /// Its wall part as frontends show it and deadlines are counted from. What
    /// orders messages is the whole value.
    #[must_use]
    pub fn wall_ms_i64(self) -> i64 {
        i64::try_from(self.wall_ms).unwrap_or(i64::MAX)
    }

    /// The first time after this one.
    #[must_use]
    pub const fn next(self) -> Self {
        match self.tick.checked_add(1) {
            Some(tick) => Self {
                wall_ms: self.wall_ms,
                tick,
            },
            None => Self {
                wall_ms: self.wall_ms.saturating_add(1),
                tick: 0,
            },
        }
    }
}

/// The time another writer put on a message whose signature was checked. Only
/// this moves the time authority, so a time read back from storage, or typed
/// in, cannot be mistaken for a reading of someone's clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReceivedTime(HybridTime);

impl ReceivedTime {
    /// The time carried by a message that has been verified.
    #[must_use]
    pub const fn of_verified(time: HybridTime) -> Self {
        Self(time)
    }

    /// The time as its writer gave it.
    #[must_use]
    pub const fn claimed(self) -> HybridTime {
        self.0
    }
}

#[cfg(test)]
#[path = "hybrid_time_tests.rs"]
mod tests;
