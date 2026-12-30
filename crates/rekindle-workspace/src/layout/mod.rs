//! A tab's pane layout: a split tree of every pane, and the ones minimised.
//!
//! The layout knows shares, never cells. Terminals of different sizes share
//! one layout, so whether a pane is too small to use is a client's question
//! about its own screen, not a reason to refuse an operation here.

mod geometry;
mod node;
mod stored;

pub use geometry::{Area, Cell};

use serde::{Deserialize, Serialize};

use node::{BorderMove, Node, Shift};
use stored::StoredLayout;

/// The most panes one layout holds, minimised or not.
pub const MAX_PANES: usize = 64;

/// A pane's id, unique within its session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PaneId(pub u64);

/// How a split places its children.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Axis {
    /// Side by side, left to right.
    Row,
    /// Stacked, top to bottom.
    Column,
}

/// A direction on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Side {
    Left,
    Right,
    Up,
    Down,
}

impl Side {
    pub const ALL: [Self; 4] = [Self::Left, Self::Right, Self::Up, Self::Down];

    /// The axis a step this way runs along.
    #[must_use]
    pub const fn axis(self) -> Axis {
        match self {
            Self::Left | Self::Right => Axis::Row,
            Self::Up | Self::Down => Axis::Column,
        }
    }

    #[must_use]
    pub const fn opposite(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
            Self::Up => Self::Down,
            Self::Down => Self::Up,
        }
    }

    /// Whether this side comes after a pane in reading order.
    const fn is_after(self) -> bool {
        matches!(self, Self::Right | Self::Down)
    }
}

/// The border between two panes, named by a pane on each side of it. A
/// position would point at another border once a pane opens or closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Border {
    /// A pane to the left of the border, or above it.
    pub before: PaneId,
    /// A pane to the right of the border, or below it.
    pub after: PaneId,
}

/// Why a layout operation was refused. The layout is unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[serde(rename_all = "camelCase")]
pub enum LayoutError {
    #[error("the pane already spans that edge")]
    AtEdge,
    #[error("no such pane in this layout")]
    NoSuchPane,
    #[error("the pane is already in this layout")]
    PaneExists,
    #[error("the layout holds the most panes it can ({MAX_PANES})")]
    Full,
    #[error("the pane is minimised")]
    Minimised,
    #[error("the pane is not minimised")]
    NotMinimised,
    #[error("no border to move on that axis")]
    NoBorder,
    #[error("the pane giving space is at its smallest share")]
    SmallestShare,
}

/// A tab's panes. Every value upholds:
///
/// - a pane appears once in the tree, and a minimised one keeps its place;
/// - a split has two or more children, none a split on its own axis;
/// - every share is positive, and shares are in lowest terms, so equal
///   layouts compare equal.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "StoredLayout", into = "StoredLayout")]
pub struct Layout {
    root: Option<Node>,
    /// In the order they were minimised, which is the order of the dock.
    minimised: Vec<PaneId>,
}

impl Layout {
    /// A layout with no panes.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Every pane in reading order, minimised or not.
    #[must_use]
    pub fn panes(&self) -> Vec<PaneId> {
        self.root.as_ref().map_or_default(Node::panes)
    }

    /// The panes on the stage, in reading order.
    #[must_use]
    pub fn tiled(&self) -> Vec<PaneId> {
        let mut panes = self.panes();
        panes.retain(|pane| !self.is_minimised(*pane));
        panes
    }

    /// The minimised panes, the first minimised first.
    #[must_use]
    pub fn minimised(&self) -> &[PaneId] {
        &self.minimised
    }

    #[must_use]
    pub fn contains(&self, pane: PaneId) -> bool {
        self.root.as_ref().is_some_and(|root| root.contains(pane))
    }

    #[must_use]
    pub fn is_tiled(&self, pane: PaneId) -> bool {
        self.contains(pane) && !self.is_minimised(pane)
    }

    #[must_use]
    pub fn is_minimised(&self, pane: PaneId) -> bool {
        self.minimised.contains(&pane)
    }

    /// Add `new` at the right end of the whole layout, or as its only pane.
    ///
    /// # Errors
    /// `new` is already here, or the layout is full.
    pub fn add(&self, new: PaneId) -> Result<Self, LayoutError> {
        self.admit(new)?;
        Ok(self.with_root(match self.root.clone() {
            Some(root) => root.beside(Side::Right, new),
            None => Some(Node::Pane(new)),
        }))
    }

    /// Put `new` on `side` of `at`. In a row along `side` whose shares are
    /// all equal the row stays equal: three across are thirds. Anywhere
    /// else `new` takes half of `at` and no other pane moves.
    ///
    /// # Errors
    /// `at` is not tiled, `new` is already here, or the layout is full.
    pub fn split(&self, at: PaneId, side: Side, new: PaneId) -> Result<Self, LayoutError> {
        let root = self.tiled_root(at)?;
        self.admit(new)?;
        Ok(self.with_root(root.split_pane(at, side, new)))
    }

    /// Remove `pane`. The others in its row or column take its space in
    /// proportion to their own.
    ///
    /// # Errors
    /// `pane` is not here.
    pub fn close(&self, pane: PaneId) -> Result<Self, LayoutError> {
        let root = match &self.root {
            Some(root) if root.contains(pane) => root.clone(),
            _ => return Err(LayoutError::NoSuchPane),
        };
        let mut next = self.with_root(root.without(pane));
        next.minimised.retain(|other| *other != pane);
        Ok(next)
    }

    /// Exchange two tiled panes; every share stays where it is.
    ///
    /// # Errors
    /// Either pane is not tiled.
    pub fn swap(&self, a: PaneId, b: PaneId) -> Result<Self, LayoutError> {
        self.tiled_root(a)?;
        let root = self.tiled_root(b)?;
        let exchanged = root.renamed(&|pane| match pane {
            pane if pane == a => b,
            pane if pane == b => a,
            pane => pane,
        });
        Ok(self.with_root(Some(exchanged)))
    }

    /// This layout with each pane in `replaced`, a list of old and new ids,
    /// under its new id. The new ids are not in the layout yet.
    pub(crate) fn renamed(&self, replaced: &[(PaneId, PaneId)]) -> Self {
        let rename = |pane: PaneId| {
            replaced
                .iter()
                .find_map(|(before, now)| (*before == pane).then_some(*now))
                .unwrap_or(pane)
        };
        Self {
            root: self.root.clone().map(|root| root.renamed(&rename)),
            minimised: self.minimised.iter().copied().map(rename).collect(),
        }
    }

    /// Take `pane` off the stage. It keeps its place and its share.
    ///
    /// # Errors
    /// `pane` is not tiled.
    pub fn minimise(&self, pane: PaneId) -> Result<Self, LayoutError> {
        self.tiled_root(pane)?;
        let mut next = self.clone();
        next.minimised.push(pane);
        Ok(next)
    }

    /// Put a minimised pane back where it was.
    ///
    /// # Errors
    /// `pane` is not here, or not minimised.
    pub fn restore(&self, pane: PaneId) -> Result<Self, LayoutError> {
        if !self.contains(pane) {
            return Err(LayoutError::NoSuchPane);
        }
        if !self.is_minimised(pane) {
            return Err(LayoutError::NotMinimised);
        }
        let mut next = self.clone();
        next.minimised.retain(|other| *other != pane);
        Ok(next)
    }

    /// Move `pane`'s border toward `side` by `step` thousandths of the stage,
    /// however deep the pane sits. The last pane of a row has no border after
    /// it, so the one before it moves instead: a key always moves a border in
    /// the direction it names.
    ///
    /// # Errors
    /// `pane` is not tiled, has no border on that axis, or the pane giving
    /// space is at its smallest share.
    pub fn resize(&self, pane: PaneId, side: Side, step: u16) -> Result<Self, LayoutError> {
        let root = self.tiled_root(pane)?;
        let border = BorderMove {
            pane,
            side,
            shift: Shift::Grow,
            step: u64::from(step),
            hidden: &self.minimised,
        };
        if let Some(grown) = root.shifted(border, node::STAGE)? {
            return Ok(self.with_root(Some(grown)));
        }
        let border = BorderMove {
            side: side.opposite(),
            shift: Shift::Shrink,
            ..border
        };
        root.shifted(border, node::STAGE)?
            .map(|shrunk| self.with_root(Some(shrunk)))
            .ok_or(LayoutError::NoBorder)
    }

    /// Place `border` so that what is before it holds `share` thousandths of
    /// the space on both sides of it. The other borders of its row stay.
    /// [`Layout::share_at`] gives the share for a cell of the screen.
    ///
    /// # Errors
    /// The two panes no longer have a border between them.
    pub fn drag(&self, border: Border, share: u16) -> Result<Self, LayoutError> {
        let root = self.root.as_ref().ok_or(LayoutError::NoBorder)?;
        root.dragged(border, u64::from(share), &self.minimised)
            .map(|root| self.with_root(root))
    }

    /// Give equal shares to the row that `border` divides, and to no other.
    ///
    /// # Errors
    /// The two panes no longer have a border between them.
    pub fn even_row(&self, border: Border) -> Result<Self, LayoutError> {
        let root = self.root.as_ref().ok_or(LayoutError::NoBorder)?;
        root.evened(border, &self.minimised)
            .map(|root| self.with_root(root))
    }

    /// Move `pane` to the edge of the stage on `side`, where it spans the
    /// whole edge and takes half of the stage.
    ///
    /// # Errors
    /// `pane` is not tiled, or is alone on that edge already.
    pub fn to_edge(&self, pane: PaneId, side: Side) -> Result<Self, LayoutError> {
        let root = self.tiled_root(pane)?;
        if root.is_edge(pane, side, &self.minimised) {
            return Err(LayoutError::AtEdge);
        }
        let others = root.without(pane).ok_or(LayoutError::AtEdge)?;
        Ok(self.with_root(others.beside(side, pane)))
    }

    /// Keep `main` large on the left, with every other pane stacked beside it.
    ///
    /// # Errors
    /// `main` is not tiled.
    pub fn main_and_stack(&self, main: PaneId) -> Result<Self, LayoutError> {
        let root = self.tiled_root(main)?;
        Ok(self.with_root(root.main_and_stack(main)))
    }

    /// Put every pane in a column of its own.
    #[must_use]
    pub fn in_columns(&self) -> Self {
        self.with_root(self.root.as_ref().and_then(Node::in_columns))
    }

    /// The most panes that stand side by side anywhere on the stage. A client
    /// whose screen is too narrow for them places the layout on a wider stage
    /// and scrolls it sideways.
    #[must_use]
    pub fn columns(&self) -> usize {
        self.root
            .as_ref()
            .map_or(0, |root| geometry::extent(root, Axis::Row, &self.minimised))
    }

    /// Give the children of every split equal shares.
    #[must_use]
    pub fn equalised(&self) -> Self {
        self.with_root(self.root.clone().and_then(Node::equalised))
    }

    /// This layout holding exactly `open`: panes not listed close, and new
    /// ones join at the right end in the order given, up to [`MAX_PANES`].
    #[must_use]
    pub fn holding(&self, open: &[PaneId]) -> Self {
        let kept = self
            .panes()
            .into_iter()
            .filter(|pane| !open.contains(pane))
            .fold(self.clone(), |layout, gone| {
                layout.close(gone).unwrap_or(layout)
            });
        open.iter()
            .fold(kept, |layout, pane| layout.add(*pane).unwrap_or(layout))
    }

    fn with_root(&self, root: Option<Node>) -> Self {
        Self {
            root,
            minimised: self.minimised.clone(),
        }
    }

    /// The tree, when `pane` is on the stage.
    fn tiled_root(&self, pane: PaneId) -> Result<Node, LayoutError> {
        if self.is_minimised(pane) {
            return Err(LayoutError::Minimised);
        }
        match &self.root {
            Some(root) if root.contains(pane) => Ok(root.clone()),
            _ => Err(LayoutError::NoSuchPane),
        }
    }

    fn admit(&self, new: PaneId) -> Result<(), LayoutError> {
        if self.contains(new) {
            return Err(LayoutError::PaneExists);
        }
        if self.panes().len() >= MAX_PANES {
            return Err(LayoutError::Full);
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "layout_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "layout_split_tests.rs"]
mod split_tests;
