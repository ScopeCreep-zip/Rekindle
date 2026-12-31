//! The split tree. [`join`] is the only way a split is made, so every tree
//! is canonical: two or more children per split, no split directly inside
//! one on its own axis, and shares in lowest terms.
//!
//! The tree holds every pane, minimised ones too, so each keeps its place and
//! its share. Functions that care take the minimised panes as `hidden`.

use std::num::NonZeroU32;

use super::{Axis, Border, LayoutError, PaneId, Side};

/// The largest share kept. Merging splits multiplies shares; past this they
/// are rounded, which moves a border by less than a cell on any screen.
pub(super) const MAX_WEIGHT: u64 = 1 << 20;
/// The whole stage, as the measure of a split's part of it.
pub(super) const STAGE: u64 = 1 << 32;
/// Resize steps and dragged shares are thousandths.
pub(super) const STEPS_PER_STAGE: u64 = 1000;
/// Shares are scaled up to at least this sum before a border moves, so a
/// small step is not lost to rounding. Twice this is below [`MAX_WEIGHT`].
const RESIZE_UNITS: u64 = 500_000;
/// A border move leaves the giving pane at least one part in this many.
const SMALLEST_PART: u64 = 20;

/// A share and the node that holds it, outside a split.
pub(super) type Part = (u64, Node);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Node {
    Pane(PaneId),
    Split(Split),
}

/// Two or more children along one axis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Split {
    axis: Axis,
    first: Child,
    second: Child,
    rest: Vec<Child>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Child {
    weight: NonZeroU32,
    node: Box<Node>,
}

/// Which way a border move changes the pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Shift {
    Grow,
    Shrink,
}

/// A border to move: the one of `pane` on `side`.
#[derive(Debug, Clone, Copy)]
pub(super) struct BorderMove<'a> {
    pub(super) pane: PaneId,
    pub(super) side: Side,
    pub(super) shift: Shift,
    /// Thousandths of the stage.
    pub(super) step: u64,
    pub(super) hidden: &'a [PaneId],
}

impl From<Part> for Child {
    fn from((weight, node): Part) -> Self {
        let weight = u32::try_from(weight).unwrap_or(u32::MAX);
        Self {
            weight: NonZeroU32::new(weight).unwrap_or(NonZeroU32::MIN),
            node: Box::new(node),
        }
    }
}

impl From<Child> for Part {
    fn from(child: Child) -> Self {
        (u64::from(child.weight.get()), *child.node)
    }
}

impl Split {
    pub(super) const fn axis(&self) -> Axis {
        self.axis
    }

    fn children(&self) -> impl Iterator<Item = &Child> {
        [&self.first, &self.second].into_iter().chain(&self.rest)
    }

    /// Each child's share and node, in order.
    pub(super) fn shares(&self) -> impl Iterator<Item = (u64, &Node)> {
        self.children()
            .map(|child| (u64::from(child.weight.get()), child.node.as_ref()))
    }

    pub(super) fn into_parts(self) -> Vec<Part> {
        [self.first, self.second]
            .into_iter()
            .chain(self.rest)
            .map(Part::from)
            .collect()
    }
}

impl Node {
    fn axis(&self) -> Option<Axis> {
        match self {
            Self::Pane(_) => None,
            Self::Split(split) => Some(split.axis),
        }
    }

    pub(super) fn contains(&self, pane: PaneId) -> bool {
        match self {
            Self::Pane(id) => *id == pane,
            Self::Split(split) => split.shares().any(|(_, node)| node.contains(pane)),
        }
    }

    /// Whether anything in here is drawn.
    pub(super) fn is_shown(&self, hidden: &[PaneId]) -> bool {
        match self {
            Self::Pane(id) => !hidden.contains(id),
            Self::Split(split) => split.shares().any(|(_, node)| node.is_shown(hidden)),
        }
    }

    /// The first pane drawn in here, in reading order.
    pub(super) fn first_shown(&self, hidden: &[PaneId]) -> Option<PaneId> {
        match self {
            Self::Pane(id) => (!hidden.contains(id)).then_some(*id),
            Self::Split(split) => split
                .shares()
                .find_map(|(_, node)| node.first_shown(hidden)),
        }
    }

    /// The panes in reading order.
    pub(super) fn panes(&self) -> Vec<PaneId> {
        match self {
            Self::Pane(id) => vec![*id],
            Self::Split(split) => split.shares().flat_map(|(_, node)| node.panes()).collect(),
        }
    }

    /// This node and `new`, half each.
    pub(super) fn beside(self, side: Side, new: PaneId) -> Option<Self> {
        let (old, new) = ((1, self), (1, Self::Pane(new)));
        let parts = if side.is_after() {
            vec![old, new]
        } else {
            vec![new, old]
        };
        join(side.axis(), parts)
    }

    /// Give half of `at` to `new`. Where `at` stands in a row along the
    /// split whose shares are all equal, nobody set them, and they stay
    /// equal with `new` among them: the third pane of a row makes thirds.
    pub(super) fn split_pane(self, at: PaneId, side: Side, new: PaneId) -> Option<Self> {
        match self {
            Self::Pane(id) if id == at => Self::Pane(id).beside(side, new),
            Self::Pane(id) => Some(Self::Pane(id)),
            Self::Split(split) => {
                let axis = split.axis;
                let place = split.shares().position(|(_, node)| *node == Self::Pane(at));
                let equal = split.shares().all(|(weight, _)| weight == 1);
                if let (true, true, Some(place)) = (axis == side.axis(), equal, place) {
                    let mut parts = split.into_parts();
                    let beside = place + usize::from(side.is_after());
                    parts.insert(beside, (1, Self::Pane(new)));
                    return join(axis, parts);
                }
                let parts = split
                    .into_parts()
                    .into_iter()
                    .filter_map(|(weight, node)| Some((weight, node.split_pane(at, side, new)?)))
                    .collect();
                join(axis, parts)
            }
        }
    }

    /// The tree without `pane`. The shares of its siblings stay, so they take
    /// its space in proportion.
    pub(super) fn without(self, pane: PaneId) -> Option<Self> {
        match self {
            Self::Pane(id) => (id != pane).then_some(Self::Pane(id)),
            Self::Split(split) => {
                let axis = split.axis;
                let parts = split
                    .into_parts()
                    .into_iter()
                    .filter_map(|(weight, node)| Some((weight, node.without(pane)?)))
                    .collect();
                join(axis, parts)
            }
        }
    }

    /// The same tree with every pane id passed through `rename`, which must
    /// give different panes different ids.
    pub(super) fn renamed(self, rename: &impl Fn(PaneId) -> PaneId) -> Self {
        match self {
            Self::Pane(id) => Self::Pane(rename(id)),
            Self::Split(split) => {
                let child = |child: Child| Child {
                    weight: child.weight,
                    node: Box::new(child.node.renamed(rename)),
                };
                Self::Split(Split {
                    axis: split.axis,
                    first: child(split.first),
                    second: child(split.second),
                    rest: split.rest.into_iter().map(child).collect(),
                })
            }
        }
    }

    /// Whether `pane` alone spans the edge of this node on `side`, as drawn.
    pub(super) fn is_edge(&self, pane: PaneId, side: Side, hidden: &[PaneId]) -> bool {
        match self {
            Self::Pane(id) => *id == pane,
            Self::Split(split) => {
                let mut shown = split
                    .shares()
                    .map(|(_, node)| node)
                    .filter(|node| node.is_shown(hidden));
                let outermost = if side.is_after() {
                    shown.last()
                } else {
                    shown.next()
                };
                split.axis == side.axis() && outermost == Some(&Self::Pane(pane))
            }
        }
    }

    /// The tree with the row that `border` divides changed by `change`, which
    /// gets the row's parts and the places of the two beside the border.
    ///
    /// # Errors
    /// The two panes no longer have a border between them.
    fn with_row(
        &self,
        border: Border,
        hidden: &[PaneId],
        change: impl FnOnce(&mut [Part], usize, usize),
    ) -> Result<Option<Self>, LayoutError> {
        let Self::Split(split) = self else {
            return Err(LayoutError::NoBorder);
        };
        let axis = split.axis;
        let mut parts = split.clone().into_parts();
        let holding = |pane| parts.iter().position(|(_, node)| node.contains(pane));
        let (Some(before), Some(after)) = (holding(border.before), holding(border.after)) else {
            return Err(LayoutError::NoBorder);
        };
        if before == after {
            let inner = parts[before].1.with_row(border, hidden, change)?;
            let Some(inner) = inner else {
                return Err(LayoutError::NoBorder);
            };
            parts[before].1 = inner;
            return Ok(join(axis, parts));
        }
        let shown = |index: usize| parts[index].1.is_shown(hidden);
        let adjacent =
            before < after && shown(before) && shown(after) && !(before + 1..after).any(shown);
        if !adjacent {
            return Err(LayoutError::NoBorder);
        }
        change(&mut parts, before, after);
        Ok(join(axis, parts))
    }

    /// The tree with `border` placed so that the part before it holds `share`
    /// thousandths of the two beside it. Nothing else in the row changes.
    ///
    /// # Errors
    /// The two panes no longer have a border between them.
    pub(super) fn dragged(
        &self,
        border: Border,
        share: u64,
        hidden: &[PaneId],
    ) -> Result<Option<Self>, LayoutError> {
        self.with_row(border, hidden, |parts, before, after| {
            let units = shown_total(parts, hidden).max(1);
            let scale = RESIZE_UNITS.div_ceil(units);
            for (weight, _) in parts.iter_mut() {
                *weight *= scale;
            }
            let both = parts[before].0 + parts[after].0;
            let smallest = (units * scale / SMALLEST_PART).min(both / 2);
            let first = (both * share.min(STEPS_PER_STAGE) / STEPS_PER_STAGE)
                .clamp(smallest, both - smallest);
            parts[before].0 = first;
            parts[after].0 = both - first;
        })
    }

    /// The tree with equal shares in the row that `border` divides.
    ///
    /// # Errors
    /// The two panes no longer have a border between them.
    pub(super) fn evened(
        &self,
        border: Border,
        hidden: &[PaneId],
    ) -> Result<Option<Self>, LayoutError> {
        self.with_row(border, hidden, |parts, _, _| {
            for (weight, _) in parts {
                *weight = 1;
            }
        })
    }

    /// The tree with one border moved, or `None` when the pane has none on
    /// that side. The innermost such border moves, and the other borders of
    /// its row stay. A part beside it that is itself split is resized whole,
    /// so borders inside that part move in proportion. `part` is how much of
    /// [`STAGE`] this node spans along the border's axis.
    ///
    /// # Errors
    /// The giving pane is at its smallest share.
    pub(super) fn shifted(
        &self,
        border: BorderMove<'_>,
        part: u64,
    ) -> Result<Option<Self>, LayoutError> {
        let Self::Split(split) = self else {
            return Ok(None);
        };
        let axis = split.axis;
        let along = axis == border.side.axis();
        let mut parts = split.clone().into_parts();
        let Some(at) = parts
            .iter()
            .position(|(_, node)| node.contains(border.pane))
        else {
            return Ok(None);
        };
        let shown = shown_total(&parts, border.hidden).max(1);
        let inner_part = if along {
            part * parts[at].0 / shown
        } else {
            part
        };
        if let Some(inner) = parts[at].1.shifted(border, inner_part)? {
            parts[at].1 = inner;
            return Ok(join(axis, parts));
        }
        if !along {
            return Ok(None);
        }
        let is_shown = |index: &usize| parts[*index].1.is_shown(border.hidden);
        let neighbour = if border.side.is_after() {
            (at + 1..parts.len()).find(is_shown)
        } else {
            (0..at).rev().find(is_shown)
        };
        let Some(neighbour) = neighbour else {
            return Ok(None);
        };
        // Every share is multiplied alike, so only the two that change move.
        let scale = RESIZE_UNITS.div_ceil(total(&parts).max(1));
        for (weight, _) in &mut parts {
            *weight *= scale;
        }
        let units = shown * scale;
        let step = in_units(border.step, units, part);
        let (giver, taker) = match border.shift {
            Shift::Grow => (neighbour, at),
            Shift::Shrink => (at, neighbour),
        };
        let moved = parts[giver]
            .0
            .saturating_sub(units / SMALLEST_PART)
            .min(step);
        if moved == 0 {
            return Err(LayoutError::SmallestShare);
        }
        parts[giver].0 -= moved;
        parts[taker].0 += moved;
        Ok(join(axis, parts))
    }

    /// The same panes with `main` on the left and the others stacked on its
    /// right, in the order they had.
    pub(super) fn main_and_stack(&self, main: PaneId) -> Option<Self> {
        let others = self.panes().into_iter().filter(|pane| *pane != main);
        let stack = join(
            Axis::Column,
            others.map(|pane| (1, Self::Pane(pane))).collect(),
        );
        let parts = [Some((3, Self::Pane(main))), stack.map(|stack| (2, stack))];
        join(Axis::Row, parts.into_iter().flatten().collect())
    }

    /// The same panes side by side, in the order they had.
    pub(super) fn in_columns(&self) -> Option<Self> {
        let panes = self.panes().into_iter();
        join(Axis::Row, panes.map(|pane| (1, Self::Pane(pane))).collect())
    }

    pub(super) fn equalised(self) -> Option<Self> {
        match self {
            Self::Pane(id) => Some(Self::Pane(id)),
            Self::Split(split) => {
                let axis = split.axis;
                let parts = split
                    .into_parts()
                    .into_iter()
                    .filter_map(|(_, node)| Some((1, node.equalised()?)))
                    .collect();
                join(axis, parts)
            }
        }
    }
}

/// `step` thousandths of the stage, in a split of `units` shares that spans
/// `part` of it. At least one, so a key press is never lost.
fn in_units(step: u64, units: u64, part: u64) -> u64 {
    let stage_steps = u128::from(step) * u128::from(STAGE) * u128::from(units);
    let moved = stage_steps / (u128::from(STEPS_PER_STAGE) * u128::from(part.max(1)));
    u64::try_from(moved).unwrap_or(u64::MAX).max(1)
}

fn total(parts: &[Part]) -> u64 {
    parts.iter().map(|(weight, _)| weight).sum()
}

fn shown_total(parts: &[Part], hidden: &[PaneId]) -> u64 {
    parts
        .iter()
        .filter(|(_, node)| node.is_shown(hidden))
        .map(|(weight, _)| weight)
        .sum()
}

/// `parts` along `axis` as one canonical node; `None` for no parts.
///
/// The nodes in `parts` are canonical already.
pub(super) fn join(axis: Axis, mut parts: Vec<Part>) -> Option<Node> {
    reduce(&mut parts);
    while let Some(at) = parts.iter().position(|(_, node)| node.axis() == Some(axis)) {
        let (outer, node) = parts.remove(at);
        let inner = match node {
            Node::Split(split) => split.into_parts(),
            Node::Pane(id) => vec![(1, Node::Pane(id))],
        };
        let all = total(&inner);
        for (weight, _) in &mut parts {
            *weight *= all;
        }
        let run = inner
            .into_iter()
            .map(|(weight, node)| (weight * outer, node));
        parts.splice(at..at, run).for_each(drop);
        reduce(&mut parts);
    }
    let mut parts = parts.into_iter();
    let first = parts.next()?;
    let Some(second) = parts.next() else {
        return Some(first.1);
    };
    Some(Node::Split(Split {
        axis,
        first: first.into(),
        second: second.into(),
        rest: parts.map(Child::from).collect(),
    }))
}

/// Bring shares to lowest terms, none above [`MAX_WEIGHT`] and none zero.
fn reduce(parts: &mut [Part]) {
    divide_by_common(parts);
    let largest = parts.iter().map(|(weight, _)| *weight).max().unwrap_or(0);
    if largest > MAX_WEIGHT {
        let divisor = largest.div_ceil(MAX_WEIGHT);
        for (weight, _) in parts.iter_mut() {
            *weight = (*weight / divisor).max(1);
        }
        divide_by_common(parts);
    }
}

fn divide_by_common(parts: &mut [Part]) {
    let common = parts
        .iter()
        .fold(0, |common, (weight, _)| gcd(common, *weight));
    if common > 1 {
        for (weight, _) in parts {
            *weight /= common;
        }
    }
}

const fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}
