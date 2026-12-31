//! Where this client is in a session. It belongs to this terminal alone and
//! is never sent: another terminal on the same session has its own.

use std::collections::{HashMap, HashSet, VecDeque};

use ratatui::layout::Rect;
use rekindle_types::history_place::HistoryPlace;
use rekindle_workspace::layout::{Layout, PaneId};
use rekindle_workspace::session::{OpenPane, SessionId};
use rekindle_workspace::target::{TabKey, Target};
use rekindle_workspace::workspace::Workspace;

use crate::overlay::page::Page;
use crate::pane::list::List;
use crate::pane::Pane;

/// The most jumps remembered.
const MAX_JUMPS: usize = 100;

/// When the focused pane is scrolled to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reveal {
    No,
    /// It takes keys, which must not go to a pane nobody sees.
    IfHidden,
    /// It was clicked: moved now, it would slip out from under the pointer.
    OnRelease,
    /// It was gone to.
    Now,
}

#[derive(Debug)]
pub struct Viewpoint {
    pub tab: TabKey,
    /// Panes by id, the one used last first. The focus is worked out from it,
    /// so it cannot name a pane that is gone.
    used: Vec<PaneId>,
    /// The stage shows the focused pane alone.
    pub zoomed: bool,
    pub in_sidebar: bool,
    /// How far each tab's strip is scrolled.
    scrolled: HashMap<TabKey, u16>,
    pub reveal: Reveal,
    /// The focused pane, its place and the stage, as last drawn.
    pub followed: Option<(PaneId, Rect, Rect)>,
    panes: HashMap<PaneId, Pane>,
    sidebars: HashMap<TabKey, List>,
    /// The headings of the sidebar that are shut.
    pub folded: HashSet<String>,
}

impl Default for Viewpoint {
    fn default() -> Self {
        Self {
            tab: TabKey::Home,
            used: Vec::new(),
            zoomed: false,
            in_sidebar: false,
            scrolled: HashMap::new(),
            reveal: Reveal::No,
            followed: None,
            panes: HashMap::new(),
            sidebars: HashMap::new(),
            folded: HashSet::new(),
        }
    }
}

impl Viewpoint {
    #[must_use]
    pub fn layout(&self, workspace: &Workspace) -> Layout {
        workspace.arrangement().layout(&self.tab)
    }

    /// The pane that has the focus: of the ones on the stage, the one used
    /// last, else the first in reading order.
    #[must_use]
    pub fn focused<'a>(&self, workspace: &'a Workspace) -> Option<&'a OpenPane> {
        let tiled = self.layout(workspace).tiled();
        let id = self
            .used
            .iter()
            .find(|pane| tiled.contains(pane))
            .or(tiled.first())?;
        workspace.session().pane(*id)
    }

    #[must_use]
    pub fn used(&self) -> &[PaneId] {
        &self.used
    }

    /// The pane used before the focused one, of those on the stage.
    #[must_use]
    pub fn last_used(&self, workspace: &Workspace) -> Option<PaneId> {
        let focused = self.focused(workspace)?.id;
        let tiled = self.layout(workspace).tiled();
        self.used
            .iter()
            .copied()
            .find(|pane| *pane != focused && tiled.contains(pane))
    }

    /// Go to `pane`, in whichever tab it is.
    pub fn focus(&mut self, pane: &OpenPane) {
        self.used.retain(|used| *used != pane.id);
        self.used.insert(0, pane.id);
        self.tab = pane.target.tab();
        self.in_sidebar = false;
        self.reveal = Reveal::Now;
    }

    /// How far the strip of the tab shown is scrolled.
    #[must_use]
    pub fn scrolled(&self) -> u16 {
        self.scrolled.get(&self.tab).copied().unwrap_or(0)
    }

    pub fn scroll_to(&mut self, offset: u16) {
        self.scrolled.insert(self.tab.clone(), offset);
    }

    /// Take a new copy of the session. What is gone from it is forgotten, and
    /// a tab that is gone gives way to the one used before it.
    pub fn settle(&mut self, workspace: &Workspace) {
        let session = workspace.session();
        self.used.retain(|pane| session.pane(*pane).is_some());
        self.panes.retain(|pane, _| session.pane(*pane).is_some());
        self.scrolled.retain(|tab, _| session.panes(tab).is_some());
        if session.panes(&self.tab).is_none() {
            self.tab = self
                .used
                .first()
                .and_then(|pane| session.pane(*pane))
                .map_or(TabKey::Home, |pane| pane.target.tab());
        }
        if self.layout(workspace).tiled().len() < 2 {
            self.zoomed = false;
        }
    }

    pub fn pane(&mut self, id: PaneId) -> &mut Pane {
        self.panes.entry(id).or_default()
    }

    #[must_use]
    pub fn peek(&self, id: PaneId) -> Option<&Pane> {
        self.panes.get(&id)
    }

    /// The list in the sidebar of the tab shown.
    pub fn sidebar(&mut self) -> &mut List {
        self.sidebars.entry(self.tab.clone()).or_default()
    }

    /// Whether the keys go to the sidebar: it was chosen, or there is no
    /// pane to give them to.
    #[must_use]
    pub fn sidebar_has_keys(&self, workspace: &Workspace) -> bool {
        self.in_sidebar || self.focused(workspace).is_none()
    }

    pub fn fold(&mut self, heading: String) {
        if !self.folded.remove(&heading) {
            self.folded.insert(heading);
        }
    }

    /// The open pane that shows `target` already, the one used last first.
    #[must_use]
    pub fn showing<'a>(&self, target: &Target, workspace: &'a Workspace) -> Option<&'a OpenPane> {
        let shows = |pane: &&OpenPane| pane.target == *target;
        let session = workspace.session();
        self.used
            .iter()
            .filter_map(|pane| session.pane(*pane))
            .find(shows)
            .or_else(|| session.all_panes().find(shows))
    }
}

/// Somewhere this client was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// A page of this client's own, which no session holds.
    Page(Page),
    Session {
        session: SessionId,
        tab: TabKey,
        pane: Option<PaneId>,
        /// The message the cursor was on.
        message: Option<HistoryPlace>,
    },
}

impl Place {
    /// Whether both are the same page or pane, wherever its cursor is.
    fn is_beside(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Page(one), Self::Page(two)) => one == two,
            (
                Self::Session {
                    session, tab, pane, ..
                },
                Self::Session {
                    session: other_session,
                    tab: other_tab,
                    pane: other_pane,
                    ..
                },
            ) => (session, tab, pane) == (other_session, other_tab, other_pane),
            (Self::Page(_), Self::Session { .. }) | (Self::Session { .. }, Self::Page(_)) => false,
        }
    }
}

/// Where the jumps led, across pages, tabs and sessions. It is the one
/// history there is: escape on a page, closing one, and going back all read
/// it. A new jump forgets what was ahead.
#[derive(Debug, Default)]
pub struct Jumps {
    places: VecDeque<Place>,
    at: usize,
}

impl Jumps {
    /// Remember a jump.
    pub fn record(&mut self, from: Place, to: Place) {
        if from == to {
            return;
        }
        self.places.truncate(self.at + 1);
        // One jump may be told twice: when it was asked for, and again when
        // the Host opened its pane.
        let told = self.places.len().checked_sub(2).is_some_and(|before| {
            self.places[before].is_beside(&from) && self.places[before + 1].is_beside(&to)
        });
        if told {
            return;
        }
        // Where the last jump led is where this one leaves, moved within.
        if self.places.back().is_some_and(|held| held.is_beside(&from)) {
            self.places.pop_back();
        }
        self.places.extend([from, to]);
        while self.places.len() > MAX_JUMPS {
            self.places.pop_front();
        }
        self.at = self.places.len() - 1;
    }

    /// The place before or after this one that is still there.
    #[must_use]
    pub fn find(&self, forward: bool, there: impl Fn(&Place) -> bool) -> Option<usize> {
        if forward {
            (self.at + 1..self.places.len()).find(|at| there(&self.places[*at]))
        } else {
            (0..self.at.min(self.places.len()))
                .rev()
                .find(|at| there(&self.places[*at]))
        }
    }

    /// Go to the place [`Self::find`] found.
    pub fn go(&mut self, at: usize) -> Option<Place> {
        let place = self.places.get(at)?.clone();
        self.at = at;
        Some(place)
    }
}

#[cfg(test)]
#[path = "view_tests.rs"]
mod tests;
