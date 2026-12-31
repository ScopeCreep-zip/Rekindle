//! A session: a named workspace that says what is open and in which order.
//!
//! It never says where things are placed. Each kind of frontend keeps its
//! own [`Arrangement`](crate::arrangement::Arrangement) of the same session.

mod op;
mod stored;

pub use op::{Applied, Op, Refusal};

use std::collections::VecDeque;
use std::fmt;

use rekindle_types::key_format::{self, KeyFormatError};
use rekindle_types::subscription_events::ConversationRef;
use serde::{Deserialize, Serialize};

use crate::layout::{PaneId, MAX_PANES};
use crate::target::{checked_id, Community, TabKey, Target};
use stored::StoredSession;

/// The most community tabs one session holds.
pub const MAX_TABS: usize = 64;
/// How many closed tabs and panes can be opened again.
pub const MAX_CLOSED: usize = 20;
/// The longest session name, in characters: it shares one row with others.
pub const MAX_SESSION_NAME: usize = 40;

checked_id!(
    /// A session, by the random id the Host gave it.
    SessionId,
    |text| key_format::hex16_id(text).map(drop)
);

/// A session's name: trimmed, not empty, free of control characters.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SessionName(String);

impl SessionName {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for SessionName {
    type Error = KeyFormatError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        key_format::name(&text, MAX_SESSION_NAME).map(|name| Self(name.to_owned()))
    }
}

impl From<SessionName> for String {
    fn from(name: SessionName) -> Self {
        name.0
    }
}

/// The user chose it, so it stays out of logs.
impl fmt::Debug for SessionName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SessionName(..)")
    }
}

/// Counts a session's accepted changes. A client applies revisions in order
/// and asks for a fresh copy when one is missing.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Revision(pub u64);

impl Revision {
    #[must_use]
    pub const fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }
}

/// An open pane and what it shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenPane {
    pub id: PaneId,
    pub target: Target,
    /// Whether browsing leaves it alone. One that is not kept is reused for
    /// the next thing browsed, so looking around leaves no trail of panes.
    pub kept: bool,
}

/// A community open in a session. It may have no panes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommunityTab {
    pub community: Community,
    pub panes: Vec<OpenPane>,
}

/// Something closed that can be opened again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Closed {
    Tab {
        community: Community,
        position: usize,
        /// What it showed, under the ids the panes had.
        panes: Vec<(PaneId, Target)>,
    },
    Pane(Target),
}

impl Closed {
    fn is_of(&self, community: &Community) -> bool {
        match self {
            Self::Tab { community: own, .. } => own == community,
            Self::Pane(target) => target.tab() == TabKey::Community(community.clone()),
        }
    }
}

/// What is open. Every value upholds:
///
/// - the home tab exists, comes first and cannot be closed;
/// - a community has at most one tab;
/// - a pane id is used once, ever, in a session;
/// - a pane shows a target of the tab it is in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "StoredSession", into = "StoredSession")]
pub struct Session {
    id: SessionId,
    name: SessionName,
    revision: Revision,
    /// The id the next pane takes.
    next_pane: u64,
    home: Vec<OpenPane>,
    communities: Vec<CommunityTab>,
    /// The most recently closed last.
    closed: VecDeque<Closed>,
}

impl Session {
    /// A session with only its home tab.
    #[must_use]
    pub const fn new(id: SessionId, name: SessionName) -> Self {
        Self {
            id,
            name,
            revision: Revision(0),
            next_pane: 1,
            home: Vec::new(),
            communities: Vec::new(),
            closed: VecDeque::new(),
        }
    }

    #[must_use]
    pub const fn id(&self) -> &SessionId {
        &self.id
    }

    #[must_use]
    pub const fn name(&self) -> &SessionName {
        &self.name
    }

    #[must_use]
    pub const fn revision(&self) -> Revision {
        self.revision
    }

    /// The tabs in order, home first.
    pub fn tabs(&self) -> impl Iterator<Item = TabKey> + '_ {
        std::iter::once(TabKey::Home).chain(
            self.communities
                .iter()
                .map(|tab| TabKey::Community(tab.community.clone())),
        )
    }

    /// The panes open in `tab`; `None` when the tab is not open.
    #[must_use]
    pub fn panes(&self, tab: &TabKey) -> Option<&[OpenPane]> {
        match tab {
            TabKey::Home => Some(&self.home),
            TabKey::Community(community) => self
                .communities
                .iter()
                .find(|tab| tab.community == *community)
                .map(|tab| tab.panes.as_slice()),
        }
    }

    /// Every open pane, tab by tab.
    pub fn all_panes(&self) -> impl Iterator<Item = &OpenPane> {
        self.home
            .iter()
            .chain(self.communities.iter().flat_map(|tab| &tab.panes))
    }

    /// The conversations its panes show, each once, in the order they are
    /// open.
    #[must_use]
    pub fn conversations(&self) -> Vec<ConversationRef> {
        let mut shown = Vec::new();
        for of in self
            .all_panes()
            .filter_map(|pane| pane.target.conversation())
        {
            if !shown.contains(&of) {
                shown.push(of);
            }
        }
        shown
    }

    /// The pane `id`, if it is open.
    #[must_use]
    pub fn pane(&self, id: PaneId) -> Option<&OpenPane> {
        self.all_panes().find(|pane| pane.id == id)
    }

    /// Whether there is something to open again.
    #[must_use]
    pub fn can_reopen(&self) -> bool {
        !self.closed.is_empty()
    }

    /// Whether `tab` is closed and can be opened again as it was.
    pub(crate) fn offers(&self, tab: &TabKey) -> bool {
        let TabKey::Community(key) = tab else {
            return false;
        };
        self.position(key).is_none()
            && self
                .closed
                .iter()
                .any(|closed| matches!(closed, Closed::Tab { community, .. } if community == key))
    }

    fn position(&self, community: &Community) -> Option<usize> {
        self.communities
            .iter()
            .position(|tab| tab.community == *community)
    }

    fn panes_mut(&mut self, tab: &TabKey) -> Option<&mut Vec<OpenPane>> {
        match tab {
            TabKey::Home => Some(&mut self.home),
            TabKey::Community(community) => self
                .communities
                .iter_mut()
                .find(|tab| tab.community == *community)
                .map(|tab| &mut tab.panes),
        }
    }

    fn remember(&mut self, closed: Closed) {
        if self.closed.len() == MAX_CLOSED {
            self.closed.pop_front();
        }
        self.closed.push_back(closed);
    }
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
