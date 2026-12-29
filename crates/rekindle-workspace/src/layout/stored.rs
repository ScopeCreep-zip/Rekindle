//! A layout as it is stored and sent. Reading one checks everything
//! [`Layout`] promises, so damaged data is refused here and never drawn.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::node::{join, Node, MAX_WEIGHT};
use super::{Axis, Layout, PaneId, MAX_PANES};

/// Why stored data is not a layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(super) enum StoredLayoutError {
    #[error("a pane is listed twice")]
    RepeatedPane,
    #[error("a minimised pane has no place in the layout")]
    UnplacedPane,
    #[error("more than {MAX_PANES} panes")]
    TooManyPanes,
    #[error("a split has no children")]
    EmptySplit,
    #[error("a share is zero or too large")]
    BadShare,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct StoredLayout {
    root: Option<StoredNode>,
    minimised: Vec<PaneId>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum StoredNode {
    Pane(PaneId),
    Split {
        axis: Axis,
        children: Vec<(u64, StoredNode)>,
    },
}

impl From<&Node> for StoredNode {
    fn from(node: &Node) -> Self {
        match node {
            Node::Pane(pane) => Self::Pane(*pane),
            Node::Split(split) => Self::Split {
                axis: split.axis(),
                children: split
                    .shares()
                    .map(|(weight, node)| (weight, Self::from(node)))
                    .collect(),
            },
        }
    }
}

impl TryFrom<StoredNode> for Node {
    type Error = StoredLayoutError;

    fn try_from(stored: StoredNode) -> Result<Self, Self::Error> {
        let (axis, children) = match stored {
            StoredNode::Pane(pane) => return Ok(Self::Pane(pane)),
            StoredNode::Split { axis, children } => (axis, children),
        };
        if children.len() > MAX_PANES {
            return Err(StoredLayoutError::TooManyPanes);
        }
        let parts = children
            .into_iter()
            .map(|(share, node)| {
                if (1..=MAX_WEIGHT).contains(&share) {
                    Ok((share, Self::try_from(node)?))
                } else {
                    Err(StoredLayoutError::BadShare)
                }
            })
            .collect::<Result<Vec<_>, StoredLayoutError>>()?;
        join(axis, parts).ok_or(StoredLayoutError::EmptySplit)
    }
}

impl From<Layout> for StoredLayout {
    fn from(layout: Layout) -> Self {
        Self {
            root: layout.root.as_ref().map(StoredNode::from),
            minimised: layout.minimised,
        }
    }
}

impl TryFrom<StoredLayout> for Layout {
    type Error = StoredLayoutError;

    fn try_from(stored: StoredLayout) -> Result<Self, Self::Error> {
        let layout = Self {
            root: stored.root.map(Node::try_from).transpose()?,
            minimised: stored.minimised,
        };
        layout.check()?;
        Ok(layout)
    }
}

impl Layout {
    /// What the types alone do not promise.
    pub(super) fn check(&self) -> Result<(), StoredLayoutError> {
        let panes = self.panes();
        if panes.len() > MAX_PANES {
            return Err(StoredLayoutError::TooManyPanes);
        }
        let placed: BTreeSet<PaneId> = panes.iter().copied().collect();
        let minimised: BTreeSet<PaneId> = self.minimised.iter().copied().collect();
        if placed.len() != panes.len() || minimised.len() != self.minimised.len() {
            return Err(StoredLayoutError::RepeatedPane);
        }
        if !minimised.is_subset(&placed) {
            return Err(StoredLayoutError::UnplacedPane);
        }
        Ok(())
    }
}
