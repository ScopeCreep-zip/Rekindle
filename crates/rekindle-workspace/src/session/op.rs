//! Every change a client may ask of a session. The Host applies them one at
//! a time, so all clients see one order.

use serde::{Deserialize, Serialize};

use super::{Closed, CommunityTab, OpenPane, Session, SessionName, MAX_PANES, MAX_TABS};
use crate::layout::PaneId;
use crate::target::{Community, Peer, TabKey, Target};

/// A change. Panes and tabs are named, never counted from a position a
/// client may see differently.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Op {
    Rename(SessionName),
    OpenTab(Community),
    CloseTab(Community),
    /// Put a community's tab at `to`, counted among community tabs; past the
    /// end means last.
    MoveTab {
        community: Community,
        to: usize,
    },
    /// Open a pane, and its community's tab if that is closed.
    OpenPane {
        target: Target,
        kept: bool,
    },
    ClosePane(PaneId),
    /// Show another target of the same tab in an open pane.
    Show {
        pane: PaneId,
        target: Target,
    },
    /// Stop reusing a pane for the next thing browsed.
    Keep(PaneId),
    /// Open again what was closed last.
    Reopen,
    /// We left: close the tab and offer none of it again.
    Forget(Community),
    /// A friend goes on under another identity key.
    Rekey {
        from: Peer,
        to: Peer,
    },
}

/// Why a change was refused. The session is unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[serde(rename_all = "camelCase")]
pub enum Refusal {
    #[error("that community is not open in this session")]
    NoSuchTab,
    #[error("that community is already open in this session")]
    TabOpen,
    #[error("that pane is closed")]
    NoSuchPane,
    #[error("a pane cannot leave its tab")]
    OtherTab,
    #[error("this tab holds the most panes it can ({MAX_PANES})")]
    TabFull,
    #[error("this session holds the most tabs it can ({MAX_TABS})")]
    SessionFull,
    #[error("nothing was closed")]
    NothingClosed,
    #[error("nothing would change")]
    Unchanged,
    #[error("there is nothing there to show")]
    NothingToShow,
}

/// An accepted change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    pub session: Session,
    /// The panes it opened, in order.
    pub opened: Vec<PaneId>,
    /// For a reopened tab, each pane's id before it closed and its id now, so
    /// that a frontend can put it back where it was.
    pub replaced: Vec<(PaneId, PaneId)>,
}

/// The panes a change opened.
#[derive(Default)]
struct Opened {
    opened: Vec<PaneId>,
    replaced: Vec<(PaneId, PaneId)>,
}

impl From<PaneId> for Opened {
    fn from(pane: PaneId) -> Self {
        Self {
            opened: vec![pane],
            replaced: Vec::new(),
        }
    }
}

impl Session {
    /// This session with `op` applied, one revision later.
    ///
    /// # Errors
    /// The change does not fit; the session stays as it is.
    pub fn apply(&self, op: Op) -> Result<Applied, Refusal> {
        let mut next = self.revised();
        let Opened { opened, replaced } = next.change(op)?;
        Ok(Applied {
            session: next,
            opened,
            replaced,
        })
    }

    /// This session one revision later, for a change kept beside it: a layout
    /// is stored with its session and shares its order.
    pub(crate) fn revised(&self) -> Self {
        Self {
            revision: self.revision.next(),
            ..self.clone()
        }
    }

    fn change(&mut self, op: Op) -> Result<Opened, Refusal> {
        match op {
            Op::Rename(name) if name == self.name => return Err(Refusal::Unchanged),
            Op::Rename(name) => self.name = name,
            Op::OpenTab(community) => self.open_tab(community, usize::MAX)?,
            Op::CloseTab(community) => {
                let position = self.position(&community).ok_or(Refusal::NoSuchTab)?;
                let tab = self.communities.remove(position);
                self.remember(Closed::Tab {
                    community,
                    position,
                    panes: tab
                        .panes
                        .into_iter()
                        .filter(|pane| pane.target.is_readable())
                        .map(|pane| (pane.id, pane.target))
                        .collect(),
                });
            }
            Op::MoveTab { community, to } => {
                let from = self.position(&community).ok_or(Refusal::NoSuchTab)?;
                let to = to.min(self.communities.len() - 1);
                if from == to {
                    return Err(Refusal::Unchanged);
                }
                let tab = self.communities.remove(from);
                self.communities.insert(to, tab);
            }
            Op::OpenPane { target, kept } => return self.open_pane(target, kept).map(Opened::from),
            Op::ClosePane(id) => {
                let target = self.pane(id).ok_or(Refusal::NoSuchPane)?.target.clone();
                if let Some(panes) = self.panes_mut(&target.tab()) {
                    panes.retain(|pane| pane.id != id);
                }
                if target.is_readable() {
                    self.remember(Closed::Pane(target));
                }
            }
            Op::Show { pane, target } => {
                if !target.is_readable() {
                    return Err(Refusal::NothingToShow);
                }
                let open = self.open_mut(pane)?;
                if open.target.tab() != target.tab() {
                    return Err(Refusal::OtherTab);
                }
                if open.target == target {
                    return Err(Refusal::Unchanged);
                }
                open.target = target;
            }
            Op::Keep(pane) => {
                let open = self.open_mut(pane)?;
                if open.kept {
                    return Err(Refusal::Unchanged);
                }
                open.kept = true;
            }
            Op::Reopen => return self.reopen(),
            Op::Forget(community) => {
                let known = self.communities.len() + self.closed.len();
                self.communities.retain(|tab| tab.community != community);
                self.closed.retain(|closed| !closed.is_of(&community));
                if self.communities.len() + self.closed.len() == known {
                    return Err(Refusal::NoSuchTab);
                }
            }
            Op::Rekey { from, to } => {
                let (before, now) = (Target::Direct { peer: from }, Target::Direct { peer: to });
                let open = self.home.iter_mut().map(|pane| &mut pane.target);
                let closed = self.closed.iter_mut().filter_map(|closed| match closed {
                    Closed::Pane(target) => Some(target),
                    Closed::Tab { .. } => None,
                });
                let mut found = false;
                for target in open.chain(closed).filter(|target| **target == before) {
                    *target = now.clone();
                    found = true;
                }
                if !found {
                    return Err(Refusal::Unchanged);
                }
            }
        }
        Ok(Opened::default())
    }

    fn open_mut(&mut self, id: PaneId) -> Result<&mut OpenPane, Refusal> {
        self.home
            .iter_mut()
            .chain(self.communities.iter_mut().flat_map(|tab| &mut tab.panes))
            .find(|pane| pane.id == id)
            .ok_or(Refusal::NoSuchPane)
    }

    fn open_tab(&mut self, community: Community, at: usize) -> Result<(), Refusal> {
        if self.position(&community).is_some() {
            return Err(Refusal::TabOpen);
        }
        if self.communities.len() >= MAX_TABS {
            return Err(Refusal::SessionFull);
        }
        self.communities.insert(
            at.min(self.communities.len()),
            CommunityTab {
                community,
                panes: Vec::new(),
            },
        );
        Ok(())
    }

    fn open_pane(&mut self, target: Target, kept: bool) -> Result<PaneId, Refusal> {
        if !target.is_readable() {
            return Err(Refusal::NothingToShow);
        }
        let tab = target.tab();
        if let TabKey::Community(community) = &tab {
            if self.position(community).is_none() {
                self.open_tab(community.clone(), usize::MAX)?;
            }
        }
        let id = PaneId(self.next_pane);
        let panes = self.panes_mut(&tab).ok_or(Refusal::NoSuchTab)?;
        if panes.len() >= MAX_PANES {
            return Err(Refusal::TabFull);
        }
        panes.push(OpenPane { id, target, kept });
        self.next_pane += 1;
        Ok(id)
    }

    /// A closed tab whose community is open again gives back its panes into
    /// that tab. Reopened panes are new panes, so an old id never returns,
    /// and they are kept: the user asked for each by name or by closing it.
    fn reopen(&mut self) -> Result<Opened, Refusal> {
        match self.closed.pop_back().ok_or(Refusal::NothingClosed)? {
            Closed::Pane(target) => self.open_pane(target, true).map(Opened::from),
            Closed::Tab {
                community,
                position,
                panes,
            } => {
                if self.position(&community).is_none() {
                    self.open_tab(community, position)?;
                }
                let mut reopened = Opened::default();
                for (before, target) in panes {
                    let now = self.open_pane(target, true)?;
                    reopened.opened.push(now);
                    reopened.replaced.push((before, now));
                }
                Ok(reopened)
            }
        }
    }
}
