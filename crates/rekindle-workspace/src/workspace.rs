//! A session together with where the terminals place it, and the one way
//! either changes. The Host applies changes one at a time; each accepted one
//! raises the session's revision by one, so a client that misses one knows.

use serde::{Deserialize, Serialize};

use crate::arrangement::{Arrangement, ClientId, LayoutOp};
use crate::layout::{LayoutError, PaneId, Side};
use crate::session::{Op, Refusal, Session};
use crate::target::{TabKey, Target};

/// A change a terminal may ask for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Change {
    /// What is open. New panes join at the right end of their tab.
    Session(Op),
    /// Open a pane next to another of the same tab. One change, so no client
    /// sees a pane that is open and has no place.
    OpenBeside {
        target: Target,
        kept: bool,
        beside: PaneId,
        side: Side,
    },
    /// Where the panes of a tab are.
    Layout { tab: TabKey, op: LayoutOp },
    /// Put a tab's panes back where they were a step ago.
    UndoLayout(TabKey),
}

/// Why a change was refused. Nothing has changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[serde(rename_all = "camelCase")]
pub enum Refused {
    #[error(transparent)]
    Session(#[from] Refusal),
    #[error(transparent)]
    Layout(#[from] LayoutError),
    #[error("there is no earlier layout to go back to")]
    NothingToUndo,
}

/// An accepted change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Changed {
    pub workspace: Workspace,
    /// The panes it opened, in order.
    pub opened: Vec<PaneId>,
}

/// A session and its arrangement, holding exactly the same panes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "StoredWorkspace", into = "StoredWorkspace")]
pub struct Workspace {
    session: Session,
    arrangement: Arrangement,
}

impl Workspace {
    /// `session` with its panes where `arrangement` puts them. When the two
    /// disagree about what is open, the session is right.
    #[must_use]
    pub fn new(session: Session, arrangement: &Arrangement) -> Self {
        let arrangement = arrangement.reconciled(&session);
        Self {
            session,
            arrangement,
        }
    }

    #[must_use]
    pub const fn session(&self) -> &Session {
        &self.session
    }

    #[must_use]
    pub const fn arrangement(&self) -> &Arrangement {
        &self.arrangement
    }

    /// This workspace with `change`, asked for by `by`, one revision later.
    ///
    /// # Errors
    /// The change does not fit; the workspace stays as it is.
    pub fn apply(&self, change: Change, by: ClientId) -> Result<Changed, Refused> {
        match change {
            Change::Session(op) => {
                let applied = self.session.apply(op)?;
                let arrangement = self.arrangement.renamed(&applied.replaced);
                Ok(Changed {
                    workspace: Self::new(applied.session, &arrangement),
                    opened: applied.opened,
                })
            }
            Change::OpenBeside {
                target,
                kept,
                beside,
                side,
            } => self.open_beside(target, kept, beside, side),
            Change::Layout { tab, op } => {
                self.session.panes(&tab).ok_or(Refusal::NoSuchTab)?;
                let arrangement = self
                    .arrangement
                    .placed(&tab, op, by)?
                    .ok_or(Refusal::Unchanged)?;
                Ok(self.rearranged(arrangement))
            }
            Change::UndoLayout(tab) => {
                self.session.panes(&tab).ok_or(Refusal::NoSuchTab)?;
                let arrangement = self
                    .arrangement
                    .undone(&self.session, &tab)
                    .ok_or(Refused::NothingToUndo)?;
                Ok(self.rearranged(arrangement))
            }
        }
    }

    fn open_beside(
        &self,
        target: Target,
        kept: bool,
        beside: PaneId,
        side: Side,
    ) -> Result<Changed, Refused> {
        let tab = target.tab();
        let neighbour = self.session.pane(beside).ok_or(Refusal::NoSuchPane)?;
        if neighbour.target.tab() != tab {
            return Err(Refusal::OtherTab.into());
        }
        let applied = self.session.apply(Op::OpenPane { target, kept })?;
        let mut arrangement = self.arrangement.clone();
        for new in &applied.opened {
            arrangement = arrangement.opened(&tab, beside, side, *new)?;
        }
        Ok(Changed {
            workspace: Self::new(applied.session, &arrangement),
            opened: applied.opened,
        })
    }

    fn rearranged(&self, arrangement: Arrangement) -> Changed {
        Changed {
            workspace: Self {
                session: self.session.revised(),
                arrangement,
            },
            opened: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StoredWorkspace {
    session: Session,
    arrangement: Arrangement,
}

impl From<StoredWorkspace> for Workspace {
    fn from(stored: StoredWorkspace) -> Self {
        Self::new(stored.session, &stored.arrangement)
    }
}

impl From<Workspace> for StoredWorkspace {
    fn from(workspace: Workspace) -> Self {
        Self {
            session: workspace.session,
            arrangement: workspace.arrangement,
        }
    }
}

#[cfg(test)]
#[path = "workspace_tests.rs"]
mod tests;
