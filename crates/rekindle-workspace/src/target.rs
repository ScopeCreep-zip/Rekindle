//! What a pane shows. A pane names its target and never holds its content.

use std::fmt;

use rekindle_types::key_format::{self, KeyFormatError};
use rekindle_types::subscription_events::ConversationRef;
use serde::{Deserialize, Serialize};

/// A checked id. It reads back only in the form the Host produces, and
/// never prints itself: ids stay out of logs.
macro_rules! checked_id {
    ($(#[$doc:meta])* $name:ident, $check:expr) => {
        $(#[$doc])*
        #[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);

        impl $name {
            #[must_use]
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl TryFrom<String> for $name {
            type Error = KeyFormatError;

            fn try_from(text: String) -> Result<Self, Self::Error> {
                let check: fn(&str) -> Result<(), KeyFormatError> = $check;
                check(&text)?;
                Ok(Self(text))
            }
        }

        impl From<$name> for String {
            fn from(id: $name) -> Self {
                id.0
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(concat!(stringify!($name), "(..)"))
            }
        }
    };
}
pub(crate) use checked_id;

checked_id!(
    /// A community, by its governance record key.
    Community,
    |text| key_format::record_key(text).map(drop)
);
checked_id!(
    /// A channel of a community.
    Channel,
    |text| key_format::hex16_id(text).map(drop)
);
checked_id!(
    /// A thread of a community.
    Thread,
    |text| key_format::hex16_id(text).map(drop)
);
checked_id!(
    /// A person we exchange direct messages with, by identity key.
    Peer,
    |text| key_format::public_key_hex(text).map(drop)
);
checked_id!(
    /// A group conversation.
    Group,
    |text| key_format::hex16_id(text).map(drop)
);

/// What a pane shows.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Target {
    Channel {
        community: Community,
        channel: Channel,
    },
    Thread {
        community: Community,
        thread: Thread,
    },
    Voice {
        community: Community,
        channel: Channel,
    },
    Members {
        community: Community,
    },
    Direct {
        peer: Peer,
    },
    Group {
        group: Group,
    },
    /// The threads we follow, unread first.
    Threads,
    /// What happened while we were away.
    Activity,
    /// What was here could not be read back. The pane keeps its place and its
    /// size and says so, until the user closes it or shows something else.
    Unreadable {
        tab: TabKey,
    },
}

/// What shows a conversation. A voice room's text is its channel's, so a
/// channel is meant here.
impl TryFrom<&ConversationRef> for Target {
    type Error = KeyFormatError;

    fn try_from(of: &ConversationRef) -> Result<Self, Self::Error> {
        Ok(match of.clone() {
            ConversationRef::Channel { community, channel } => Self::Channel {
                community: community.try_into()?,
                channel: channel.try_into()?,
            },
            ConversationRef::Thread { community, thread } => Self::Thread {
                community: community.try_into()?,
                thread: thread.try_into()?,
            },
            ConversationRef::Dm { peer_key } => Self::Direct {
                peer: peer_key.try_into()?,
            },
            ConversationRef::GroupDm { group_id } => Self::Group {
                group: group_id.try_into()?,
            },
        })
    }
}

/// Which tab something belongs to.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TabKey {
    /// Direct and group messages, followed threads and activity.
    Home,
    Community(Community),
}

impl Target {
    /// Whether this names something to show, rather than a notice in its
    /// place.
    #[must_use]
    pub const fn is_readable(&self) -> bool {
        !matches!(self, Self::Unreadable { .. })
    }

    /// The tab a pane showing this belongs to.
    #[must_use]
    pub fn tab(&self) -> TabKey {
        match self {
            Self::Channel { community, .. }
            | Self::Thread { community, .. }
            | Self::Voice { community, .. }
            | Self::Members { community } => TabKey::Community(community.clone()),
            Self::Direct { .. } | Self::Group { .. } | Self::Threads | Self::Activity => {
                TabKey::Home
            }
            Self::Unreadable { tab } => tab.clone(),
        }
    }

    /// The conversation shown, for a target that has one. A voice room's
    /// text is its channel's.
    #[must_use]
    pub fn conversation(&self) -> Option<ConversationRef> {
        match self {
            Self::Channel { community, channel } | Self::Voice { community, channel } => {
                Some(ConversationRef::Channel {
                    community: community.clone().into(),
                    channel: channel.clone().into(),
                })
            }
            Self::Thread { community, thread } => Some(ConversationRef::Thread {
                community: community.clone().into(),
                thread: thread.clone().into(),
            }),
            Self::Direct { peer } => Some(ConversationRef::Dm {
                peer_key: peer.clone().into(),
            }),
            Self::Group { group } => Some(ConversationRef::GroupDm {
                group_id: group.clone().into(),
            }),
            Self::Members { .. } | Self::Threads | Self::Activity | Self::Unreadable { .. } => None,
        }
    }
}

#[cfg(test)]
#[path = "target_tests.rs"]
mod tests;
