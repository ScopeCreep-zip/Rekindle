//! A session as it is stored and sent. Reading one checks everything
//! [`Session`] promises, and one pane that cannot be read costs only itself.

use std::collections::{BTreeSet, VecDeque};

use serde::de::IgnoredAny;
use serde::{Deserialize, Deserializer, Serialize};

use super::{
    Closed, CommunityTab, OpenPane, Revision, Session, SessionId, SessionName, MAX_CLOSED,
    MAX_PANES, MAX_TABS,
};
use crate::layout::PaneId;
use crate::target::{Community, TabKey, Target};

/// Why stored data is not a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(super) enum StoredSessionError {
    #[error("a community has two tabs")]
    RepeatedTab,
    #[error("a pane id is used twice, or was never given out")]
    BadPaneId,
    #[error("a pane shows something from another tab")]
    MisplacedPane,
    #[error("more tabs, panes or closed entries than a session holds")]
    TooMany,
}

/// A value that may be unreadable without costing what is around it: `None`
/// when it was.
#[derive(Debug, Clone, Serialize)]
#[serde(transparent)]
struct Salvaged<T>(Option<T>);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Salvaged<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // Only a format that marks where a value ends can step over one it
        // does not understand. The bus is not one, and carries nothing that
        // another build wrote.
        if !deserializer.is_human_readable() {
            return Option::deserialize(deserializer).map(Self);
        }
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Attempt<T> {
            Read(T),
            Unreadable(IgnoredAny),
        }
        Ok(Self(match Attempt::deserialize(deserializer)? {
            Attempt::Read(value) => Some(value),
            Attempt::Unreadable(_) => None,
        }))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct StoredSession {
    id: SessionId,
    name: SessionName,
    revision: Revision,
    next_pane: u64,
    home: Vec<StoredPane>,
    communities: Vec<StoredTab>,
    closed: VecDeque<Salvaged<Closed>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StoredTab {
    community: Community,
    panes: Vec<StoredPane>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StoredPane {
    id: PaneId,
    target: Salvaged<Target>,
    kept: bool,
}

impl From<OpenPane> for StoredPane {
    fn from(pane: OpenPane) -> Self {
        Self {
            id: pane.id,
            target: Salvaged(Some(pane.target)),
            kept: pane.kept,
        }
    }
}

impl StoredPane {
    /// The pane as part of `tab`. A target from another tab is as wrong as
    /// one that cannot be read, and leaves the same notice.
    fn read_in(self, tab: &TabKey) -> OpenPane {
        let target = self.target.0.filter(|target| target.tab() == *tab);
        OpenPane {
            id: self.id,
            target: target.unwrap_or_else(|| Target::Unreadable { tab: tab.clone() }),
            kept: self.kept,
        }
    }
}

fn read_all(panes: Vec<StoredPane>, tab: &TabKey) -> Vec<OpenPane> {
    panes.into_iter().map(|pane| pane.read_in(tab)).collect()
}

impl From<Session> for StoredSession {
    fn from(session: Session) -> Self {
        let Session {
            id,
            name,
            revision,
            next_pane,
            home,
            communities,
            closed,
        } = session;
        Self {
            id,
            name,
            revision,
            next_pane,
            home: home.into_iter().map(StoredPane::from).collect(),
            communities: communities
                .into_iter()
                .map(|tab| StoredTab {
                    community: tab.community,
                    panes: tab.panes.into_iter().map(StoredPane::from).collect(),
                })
                .collect(),
            closed: closed
                .into_iter()
                .map(|closed| Salvaged(Some(closed)))
                .collect(),
        }
    }
}

impl TryFrom<StoredSession> for Session {
    type Error = StoredSessionError;

    fn try_from(stored: StoredSession) -> Result<Self, Self::Error> {
        let session = Self {
            id: stored.id,
            name: stored.name,
            revision: stored.revision,
            next_pane: stored.next_pane,
            home: read_all(stored.home, &TabKey::Home),
            communities: stored
                .communities
                .into_iter()
                .map(|tab| {
                    let key = TabKey::Community(tab.community.clone());
                    CommunityTab {
                        community: tab.community,
                        panes: read_all(tab.panes, &key),
                    }
                })
                .collect(),
            // Nothing on screen shows these, so one that cannot be read is
            // simply no longer offered.
            closed: stored
                .closed
                .into_iter()
                .filter_map(|closed| closed.0)
                .collect(),
        };
        session.check()?;
        Ok(session)
    }
}

impl Session {
    pub(super) fn check(&self) -> Result<(), StoredSessionError> {
        if self.communities.len() > MAX_TABS || self.closed.len() > MAX_CLOSED {
            return Err(StoredSessionError::TooMany);
        }
        let mut tabs = BTreeSet::new();
        let mut ids = BTreeSet::new();
        for tab in self.tabs() {
            let panes = self.panes(&tab).unwrap_or_default();
            if panes.len() > MAX_PANES {
                return Err(StoredSessionError::TooMany);
            }
            for pane in panes {
                if pane.target.tab() != tab {
                    return Err(StoredSessionError::MisplacedPane);
                }
                if pane.id.0 >= self.next_pane || !ids.insert(pane.id) {
                    return Err(StoredSessionError::BadPaneId);
                }
            }
            if !tabs.insert(tab) {
                return Err(StoredSessionError::RepeatedTab);
            }
        }
        // A closed tab holds only its own targets, so reopening it cannot
        // spill into another.
        for closed in &self.closed {
            if let Closed::Tab {
                community, panes, ..
            } = closed
            {
                let tab = TabKey::Community(community.clone());
                if panes.len() > MAX_PANES {
                    return Err(StoredSessionError::TooMany);
                }
                if panes.iter().any(|(_, target)| target.tab() != tab) {
                    return Err(StoredSessionError::MisplacedPane);
                }
            }
        }
        Ok(())
    }
}
