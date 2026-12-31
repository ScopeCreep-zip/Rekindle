//! A layout on one client's screen: where each tiled pane falls, which pane
//! lies in a direction, and which border is under the pointer.

use serde::{Deserialize, Serialize};

use super::node::{Node, Split, STEPS_PER_STAGE};
use super::{Axis, Border, Layout, PaneId, Side};

/// A cell of the screen, as `(x, y)`.
pub type Cell = (u16, u16);

/// A rectangle of cells.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Area {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

impl Area {
    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }

    #[must_use]
    pub fn contains(self, cell: Cell) -> bool {
        [Axis::Row, Axis::Column].into_iter().all(|axis| {
            let (start, length) = self.span(axis);
            let at = along(cell, axis);
            at >= start && at - start < length
        })
    }

    /// Start and length along `axis`.
    const fn span(self, axis: Axis) -> (u16, u16) {
        match axis {
            Axis::Row => (self.x, self.width),
            Axis::Column => (self.y, self.height),
        }
    }

    /// This area with another start and length along `axis`.
    const fn with_span(self, axis: Axis, start: u16, length: u16) -> Self {
        match axis {
            Axis::Row => Self {
                x: start,
                width: length,
                ..self
            },
            Axis::Column => Self {
                y: start,
                height: length,
                ..self
            },
        }
    }
}

impl Layout {
    /// Each tiled pane's area in `stage`, in reading order. The areas cover
    /// the stage exactly, and every pane has a cell while the stage has room
    /// for one each ([`extent`] both ways). On a smaller stage some areas are
    /// empty; a client shows one pane at a time long before that.
    #[must_use]
    pub fn place(&self, stage: Area) -> Vec<(PaneId, Area)> {
        let mut placed = Vec::new();
        if let Some(root) = &self.root {
            place(root, stage, &self.minimised, &mut placed);
        }
        placed
    }

    /// The pane next to `from` toward `side` on `stage`: of those that touch
    /// it there, the one earliest in `used`, which lists panes from the most
    /// recently focused, so going one way and back returns to the same pane.
    /// When none was used, the one level with `cursor`, or with the middle of
    /// `from` when the cursor is elsewhere.
    #[must_use]
    pub fn neighbour(
        &self,
        from: PaneId,
        side: Side,
        stage: Area,
        used: &[PaneId],
        cursor: Option<Cell>,
    ) -> Option<PaneId> {
        let placed = self.place(stage);
        // A pane with no cell on this stage is beside nothing, as nothing is
        // beside it: the rule is the same both ways.
        let (_, own) = placed
            .iter()
            .find(|(pane, area)| *pane == from && !area.is_empty())?;
        let across = match side.axis() {
            Axis::Row => Axis::Column,
            Axis::Column => Axis::Row,
        };
        let level = match cursor {
            Some(cell) if own.contains(cell) => along(cell, across),
            _ => {
                let (start, length) = own.span(across);
                start.saturating_add(length / 2)
            }
        };
        placed
            .iter()
            .filter(|(pane, area)| *pane != from && !area.is_empty())
            .filter(|(_, area)| touches(*own, *area, side) && overlaps(*own, *area, across))
            .min_by_key(|(pane, area)| {
                let last_used = used.iter().position(|other| other == pane);
                (
                    last_used.unwrap_or(usize::MAX),
                    distance(level, *area, across),
                )
            })
            .map(|(pane, _)| *pane)
    }

    /// The border drawn at `cell`. A pane's border is its last column or row,
    /// so an outer edge of the stage has none.
    #[must_use]
    pub fn border_at(&self, stage: Area, cell: Cell) -> Option<Border> {
        border_at(self.root.as_ref()?, stage, &self.minimised, cell)
    }

    /// The share for [`Layout::drag`] that puts `border` at `cell`. `None`
    /// when the two panes no longer have a border between them.
    #[must_use]
    pub fn share_at(&self, border: Border, stage: Area, cell: Cell) -> Option<u16> {
        share_at(self.root.as_ref()?, stage, &self.minimised, border, cell)
    }
}

/// The fewest cells along `axis` in which every drawn pane of `node` has one:
/// a pane needs one, a split along `axis` the sum of its children, a split
/// across it the most any child needs. Along a row it is the most panes side
/// by side.
pub(super) fn extent(node: &Node, axis: Axis, hidden: &[PaneId]) -> usize {
    match node {
        Node::Pane(pane) => usize::from(!hidden.contains(pane)),
        Node::Split(split) => {
            let within = split.shares().map(|(_, child)| extent(child, axis, hidden));
            if split.axis() == axis {
                within.sum()
            } else {
                within.max().unwrap_or(0)
            }
        }
    }
}

/// The drawn children of `split` and their areas within `area`. Minimised
/// panes are skipped, so the others in their row share the space in
/// proportion. A child is never given fewer cells than its panes need
/// ([`extent`]) while the area has that many: a small share is a narrow
/// pane, never one that is not there.
fn children<'a>(split: &'a Split, area: Area, hidden: &[PaneId]) -> Vec<(&'a Node, Area)> {
    let axis = split.axis();
    let shown: Vec<(u64, &Node)> = split
        .shares()
        .filter(|(_, child)| child.is_shown(hidden))
        .collect();
    let (start, length) = area.span(axis);
    let all = shown.iter().map(|(weight, _)| weight).sum::<u64>().max(1);
    let cells = |count: usize| u16::try_from(count).unwrap_or(u16::MAX);
    let needs: Vec<u16> = shown
        .iter()
        .map(|(_, child)| cells(extent(child, axis, hidden)))
        .collect();
    // What the children from each one on need together.
    let mut still: Vec<u32> = vec![0; needs.len() + 1];
    for (at, need) in needs.iter().enumerate().rev() {
        still[at] = still[at + 1] + u32::from(*need);
    }
    let roomy = u32::from(length) >= still[0];
    // Each border goes to the nearest cell from the running total, so
    // rounding never accumulates and the last border is the area's own.
    let nearest = |share: u64| {
        let cells = (u64::from(length) * share + all / 2) / all;
        u16::try_from(cells).unwrap_or(length)
    };
    let mut before = 0;
    let mut from = 0_u16;
    shown
        .into_iter()
        .enumerate()
        .map(|(at, (weight, child))| {
            before += weight;
            let mut to = nearest(before).max(from);
            if roomy {
                // Room for this child, and for all that follow it.
                let least = from.saturating_add(needs[at]);
                let most = cells(usize::try_from(u32::from(length) - still[at + 1]).unwrap_or(0));
                to = to.clamp(least, most.max(least));
            }
            let placed = area.with_span(axis, start.saturating_add(from), to - from);
            from = to;
            (child, placed)
        })
        .collect()
}

fn place(node: &Node, area: Area, hidden: &[PaneId], placed: &mut Vec<(PaneId, Area)>) {
    match node {
        Node::Pane(pane) if hidden.contains(pane) => {}
        Node::Pane(pane) => placed.push((*pane, area)),
        Node::Split(split) => {
            for (child, area) in children(split, area, hidden) {
                place(child, area, hidden, placed);
            }
        }
    }
}

fn border_at(node: &Node, area: Area, hidden: &[PaneId], cell: Cell) -> Option<Border> {
    let Node::Split(split) = node else {
        return None;
    };
    let axis = split.axis();
    let children = children(split, area, hidden);
    let at = children.iter().position(|(_, area)| area.contains(cell))?;
    let (child, area) = children[at];
    let (start, length) = area.span(axis);
    let on_last_cell = along(cell, axis) - start == length - 1;
    match children.get(at + 1) {
        Some((next, _)) if on_last_cell => Some(Border {
            before: child.first_shown(hidden)?,
            after: next.first_shown(hidden)?,
        }),
        _ => border_at(child, area, hidden, cell),
    }
}

fn share_at(node: &Node, area: Area, hidden: &[PaneId], border: Border, cell: Cell) -> Option<u16> {
    let Node::Split(split) = node else {
        return None;
    };
    let children = children(split, area, hidden);
    let holding = |pane| children.iter().find(|(child, _)| child.contains(pane));
    let (before, first) = holding(border.before)?;
    let (after, second) = holding(border.after)?;
    if std::ptr::eq(*before, *after) {
        return share_at(before, *first, hidden, border, cell);
    }
    let axis = split.axis();
    let (start, first_length) = first.span(axis);
    let both = u32::from(first_length) + u32::from(second.span(axis).1);
    let cells = u32::from(along(cell, axis).saturating_sub(start)) + 1;
    let both = u64::from(both.max(1));
    // The nearest share, as placing the border takes the nearest cell.
    let share = (u64::from(cells).min(both) * STEPS_PER_STAGE + both / 2) / both;
    u16::try_from(share).ok()
}

const fn along(cell: Cell, axis: Axis) -> u16 {
    match axis {
        Axis::Row => cell.0,
        Axis::Column => cell.1,
    }
}

/// Cells between `level` and `area` along `axis`; zero when level with it.
fn distance(level: u16, area: Area, axis: Axis) -> u16 {
    let (start, length) = area.span(axis);
    let last = start.saturating_add(length.saturating_sub(1));
    level.abs_diff(level.clamp(start, last))
}

/// Whether `other` starts where `own` ends, toward `side`.
fn touches(own: Area, other: Area, side: Side) -> bool {
    let (own_start, own_length) = own.span(side.axis());
    let (start, length) = other.span(side.axis());
    match side {
        Side::Right | Side::Down => own_start.saturating_add(own_length) == start,
        Side::Left | Side::Up => start.saturating_add(length) == own_start,
    }
}

fn overlaps(a: Area, b: Area, axis: Axis) -> bool {
    let (a_start, a_length) = a.span(axis);
    let (b_start, b_length) = b.span(axis);
    a_start < b_start.saturating_add(b_length) && b_start < a_start.saturating_add(a_length)
}
