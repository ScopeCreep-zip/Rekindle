//! How the terminals place a session's open panes. The desktop places
//! windows and keeps its own; neither reads the other's.

use std::collections::{BTreeMap, VecDeque};

use serde::{Deserialize, Serialize};

use crate::layout::{Border, Layout, LayoutError, PaneId, Side};
use crate::session::Session;
use crate::target::TabKey;

/// The most layouts of one tab that can be put back.
pub const MAX_UNDO: usize = 20;

/// One running client, by the number the Host gave it when it attached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ClientId(pub u64);

/// A change to where the panes of one tab are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum LayoutOp {
    /// Exchange `pane` with `with`.
    Swap {
        pane: PaneId,
        with: PaneId,
    },
    ToEdge {
        pane: PaneId,
        side: Side,
    },
    Minimise(PaneId),
    Restore(PaneId),
    /// Move `pane`'s border by `step` thousandths of the stage.
    Resize {
        pane: PaneId,
        side: Side,
        step: u16,
    },
    /// Give what is before `border` this many thousandths of both sides.
    Drag {
        border: Border,
        share: u16,
    },
    EvenRow(Border),
    Equalise,
    /// Keep this pane large and stack the others beside it.
    MainAndStack(PaneId),
    /// Put every pane in a column of its own.
    Columns,
}

/// A change that is one gesture however often it is repeated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Gesture {
    Swap(PaneId),
    Resize(PaneId),
    Drag(Border),
}

impl LayoutOp {
    fn applied(self, layout: &Layout) -> Result<Layout, LayoutError> {
        match self {
            Self::Swap { pane, with } => layout.swap(pane, with),
            Self::ToEdge { pane, side } => layout.to_edge(pane, side),
            Self::Minimise(pane) => layout.minimise(pane),
            Self::Restore(pane) => layout.restore(pane),
            Self::Resize { pane, side, step } => layout.resize(pane, side, step),
            Self::Drag { border, share } => layout.drag(border, share),
            Self::EvenRow(border) => layout.even_row(border),
            Self::Equalise => Ok(layout.equalised()),
            Self::MainAndStack(main) => layout.main_and_stack(main),
            Self::Columns => Ok(layout.in_columns()),
        }
    }

    const fn gesture(self) -> Option<Gesture> {
        match self {
            Self::Swap { pane, .. } => Some(Gesture::Swap(pane)),
            Self::Resize { pane, .. } => Some(Gesture::Resize(pane)),
            Self::Drag { border, .. } => Some(Gesture::Drag(border)),
            Self::ToEdge { .. }
            | Self::Minimise(_)
            | Self::Restore(_)
            | Self::EvenRow(_)
            | Self::Equalise
            | Self::MainAndStack(_)
            | Self::Columns => None,
        }
    }
}

/// One tab's layout and the ones before it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Placed {
    layout: Layout,
    /// The most recent last.
    earlier: VecDeque<Layout>,
    /// What made the last change, while repeating it would continue it.
    gesture: Option<(ClientId, Gesture)>,
}

impl Placed {
    /// This tab holding exactly `open`. Opening and closing are not undone
    /// here, but they do end a gesture.
    fn holding(&self, open: &[PaneId]) -> Self {
        let layout = self.layout.holding(open);
        let gesture = self.gesture.filter(|_| layout == self.layout);
        Self {
            layout,
            earlier: self.earlier.clone(),
            gesture,
        }
    }
}

/// A layout for each tab of one session.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Vec<StoredTab>", into = "Vec<StoredTab>")]
pub struct Arrangement {
    tabs: BTreeMap<TabKey, Placed>,
}

impl Arrangement {
    /// The layout of `tab`; empty when nothing is placed there.
    #[must_use]
    pub fn layout(&self, tab: &TabKey) -> Layout {
        self.tabs
            .get(tab)
            .map(|placed| placed.layout.clone())
            .unwrap_or_default()
    }

    /// This arrangement, holding exactly the panes `session` has open: closed
    /// ones leave, and ones opened elsewhere (the desktop, another terminal)
    /// join at the right end of their tab. A closed tab's layout stays for as
    /// long as the session can open the tab again.
    #[must_use]
    pub fn reconciled(&self, session: &Session) -> Self {
        let open = session.tabs().map(|tab| {
            let placed = self.tabs.get(&tab).cloned().unwrap_or_default();
            let placed = placed.holding(&open_panes(session, &tab));
            (tab, placed)
        });
        let closed = self
            .tabs
            .iter()
            .filter(|(tab, _)| session.offers(tab))
            .map(|(tab, placed)| (tab.clone(), placed.clone()));
        Self {
            tabs: open.chain(closed).collect(),
        }
    }

    /// This arrangement with reopened panes under their new ids, where they
    /// were before they closed.
    pub(crate) fn renamed(&self, replaced: &[(PaneId, PaneId)]) -> Self {
        let mut next = self.clone();
        if replaced.is_empty() {
            return next;
        }
        for placed in next.tabs.values_mut() {
            placed.layout = placed.layout.renamed(replaced);
            for earlier in &mut placed.earlier {
                *earlier = earlier.renamed(replaced);
            }
        }
        next
    }

    /// This arrangement with `new` opened on `side` of `beside`.
    pub(crate) fn opened(
        &self,
        tab: &TabKey,
        beside: PaneId,
        side: Side,
        new: PaneId,
    ) -> Result<Self, LayoutError> {
        let mut placed = self.tabs.get(tab).cloned().unwrap_or_default();
        placed.layout = placed.layout.split(beside, side, new)?;
        placed.gesture = None;
        Ok(self.with(tab, placed))
    }

    /// This arrangement with `op` applied to `tab`; `None` when it changes
    /// nothing. Repeating a gesture adds to the step it began.
    pub(crate) fn placed(
        &self,
        tab: &TabKey,
        op: LayoutOp,
        by: ClientId,
    ) -> Result<Option<Self>, LayoutError> {
        let mut placed = self.tabs.get(tab).cloned().unwrap_or_default();
        let layout = op.applied(&placed.layout)?;
        if layout == placed.layout {
            return Ok(None);
        }
        let gesture = op.gesture().map(|gesture| (by, gesture));
        if gesture.is_none() || gesture != placed.gesture {
            if placed.earlier.len() == MAX_UNDO {
                placed.earlier.pop_front();
            }
            placed.earlier.push_back(placed.layout);
        }
        placed.layout = layout;
        placed.gesture = gesture;
        Ok(Some(self.with(tab, placed)))
    }

    /// This arrangement with `tab` as it was a step before; `None` when no
    /// step would change it. Panes opened since stay open, and closed ones
    /// stay closed, so a step that only moved those is passed over.
    pub(crate) fn undone(&self, session: &Session, tab: &TabKey) -> Option<Self> {
        let mut placed = self.tabs.get(tab)?.clone();
        let open = open_panes(session, tab);
        while let Some(earlier) = placed.earlier.pop_back() {
            let layout = earlier.holding(&open);
            if layout != placed.layout {
                placed.layout = layout;
                placed.gesture = None;
                return Some(self.with(tab, placed));
            }
        }
        None
    }

    fn with(&self, tab: &TabKey, placed: Placed) -> Self {
        let mut next = self.clone();
        next.tabs.insert(tab.clone(), placed);
        next
    }
}

fn open_panes(session: &Session, tab: &TabKey) -> Vec<PaneId> {
    session
        .panes(tab)
        .unwrap_or_default()
        .iter()
        .map(|pane| pane.id)
        .collect()
}

/// A tab as it is stored and sent. A gesture ends with the client making it,
/// so it is not part of this.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StoredTab {
    tab: TabKey,
    layout: Layout,
    earlier: VecDeque<Layout>,
}

impl From<Vec<StoredTab>> for Arrangement {
    fn from(tabs: Vec<StoredTab>) -> Self {
        let tabs = tabs
            .into_iter()
            .map(|stored| {
                let mut earlier = stored.earlier;
                let surplus = earlier.len().saturating_sub(MAX_UNDO);
                earlier.drain(..surplus);
                let placed = Placed {
                    layout: stored.layout,
                    earlier,
                    gesture: None,
                };
                (stored.tab, placed)
            })
            .collect();
        Self { tabs }
    }
}

impl From<Arrangement> for Vec<StoredTab> {
    fn from(arrangement: Arrangement) -> Self {
        arrangement
            .tabs
            .into_iter()
            .map(|(tab, placed)| StoredTab {
                tab,
                layout: placed.layout,
                earlier: placed.earlier,
            })
            .collect()
    }
}

#[cfg(test)]
#[path = "arrangement_tests.rs"]
mod tests;
