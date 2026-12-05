//! Make room for right-aligned caption controls whose authored sprites
//! are too close together for the ordinary target solver.

use rekindle_types::dto::skin_tree::{Anchor, NodeRole, NodeSpan, SkinNode, SkinTree, TargetRule};

use super::{hit_area, overlap, small, targets, Laid, HIT};
use crate::skin_tree::reflow::window_control;

/// Preserve the authored row whenever disjoint press boxes can contain
/// its sprites. Otherwise, keep the trailing button in place and spread
/// the row inward. A nearby action below the row may need to give it
/// vertical room. The ordinary solver checks the resulting geometry.
///
/// A caption control is a `WindowButton` or a button whose first press
/// minimizes, maximizes or closes the window ([`window_control`]:
/// StealthX's `WndMin`, `WndMax`, `WndClose`).
pub(super) fn fit(tree: &mut SkinTree, window: (i32, i32)) {
    let before = targets(tree, window);
    let mut trial = tree.clone();
    let mut rows = Vec::new();
    spread_rows(&mut trial.root, &before, window, &mut rows);
    if rows.is_empty() {
        return;
    }
    clear_below(&mut trial.root, &before, &rows, window);
    let after = targets(&trial, window);
    if after.iter().all(|target| {
        if rows.iter().any(|row| row.buttons.contains(&target.id)) {
            !small(target.area)
        } else {
            target.rule != TargetRule::Short
                || before
                    .iter()
                    .any(|old| old.id == target.id && old.rule == target.rule)
        }
    }) {
        *tree = trial;
    }
}

struct Row {
    buttons: Vec<String>,
    band: [i32; 4],
    art_bottom: i32,
}

/// Can rectangles with a minimum width of HIT, ending at or before the
/// window edge, contain all the sprites on the row (art boxes, trailing
/// first)? With the art on one line, two such rectangles must be disjoint
/// horizontally.
fn fits_in_place(arts: &[[i32; 4]], mut edge: i32) -> bool {
    arts.iter().all(|&[x, _, width, _]| {
        let right = edge.min(x + width.max(HIT));
        edge = right - width.max(HIT);
        edge >= 0 && right >= x + width
    })
}

/// Whether the caption controls laid at `laid` form one crowded row: two
/// or more on one line, one of them short, whose sprites no disjoint full
/// targets can hold where they lie.
fn crowded(laid: &[&Laid], window: (i32, i32)) -> bool {
    let Some(first) = laid.first() else {
        return false;
    };
    let mut arts: Vec<[i32; 4]> = laid.iter().map(|b| b.art).collect();
    arts.sort_by_key(|art| std::cmp::Reverse(art[0]));
    laid.len() >= 2
        && laid.iter().any(|b| small(b.area))
        && laid
            .iter()
            .all(|b| b.art[1] == first.art[1] && b.art[3] == first.art[3])
        && !fits_in_place(&arts, window.0)
}

fn spread_rows(nodes: &mut Vec<SkinNode>, laid: &[Laid], window: (i32, i32), rows: &mut Vec<Row>) {
    lift_rows(nodes, laid, window);
    let mut row: Vec<_> = nodes
        .iter_mut()
        .filter(|n| window_control(n))
        .filter_map(|n| laid.iter().find(|b| b.id == n.id).map(|b| (n, b)))
        .collect();
    let at_end = row.iter().all(|(n, _)| {
        matches!(
            n.x,
            NodeSpan::Fixed {
                at: Anchor::End(_),
                ..
            }
        )
    });
    let boxes: Vec<&Laid> = row.iter().map(|(_, b)| *b).collect();
    if at_end && crowded(&boxes, window) {
        row.sort_by_key(|(_, b)| std::cmp::Reverse(b.art[0]));
        if let Some(fit) = spread(row, window) {
            rows.push(fit);
        }
    }
    for node in nodes {
        spread_rows(&mut node.children, laid, window, rows);
    }
}

/// A crowded caption row the pack places from the start of a group
/// anchored at the window's end (Alloy's and Simple X's `TopButtonBar`)
/// moves with that group, but the group's box (and Alloy's plate art in
/// it) has no room to spread the row. Its buttons leave the group for the
/// group's level, right after it, anchored at the end where they lie and
/// stacked where the group stacked them; the group keeps its box and art.
/// The row then spreads as any end-anchored row.
fn lift_rows(nodes: &mut Vec<SkinNode>, laid: &[Laid], window: (i32, i32)) {
    let mut i = 0;
    while i < nodes.len() {
        let lifted = lift(&mut nodes[i], laid, window).unwrap_or_default();
        let after = i + 1;
        i = after + lifted.len();
        nodes.splice(after..after, lifted);
    }
}

/// The caption row `group` gives up ([`lift_rows`]), its spans resolved
/// against the group's parent; `None` (and `group` unchanged) when the
/// group holds no crowded row placed from its start.
fn lift(group: &mut SkinNode, laid: &[Laid], window: (i32, i32)) -> Option<Vec<SkinNode>> {
    let (
        NodeSpan::Fixed {
            at: Anchor::End(end),
            size: width,
        },
        NodeSpan::Fixed {
            at: Anchor::Start(top),
            ..
        },
    ) = (&group.x, &group.y)
    else {
        return None;
    };
    let (end, width, top) = (*end, *width, *top);
    let mut spans = Vec::new();
    let mut boxes = Vec::new();
    for c in group.children.iter().filter(|c| window_control(c)) {
        let (
            NodeSpan::Fixed {
                at: Anchor::Start(x),
                size: w,
            },
            NodeSpan::Fixed {
                at: Anchor::Start(y),
                size: h,
            },
        ) = (&c.x, &c.y)
        else {
            return None;
        };
        let far = end
            .checked_add_unsigned(width)?
            .checked_sub(*x)?
            .checked_sub_unsigned(*w)?;
        spans.push((
            NodeSpan::Fixed {
                at: Anchor::End(far),
                size: *w,
            },
            NodeSpan::Fixed {
                at: Anchor::Start(top.checked_add(*y)?),
                size: *h,
            },
        ));
        boxes.push(laid.iter().find(|b| b.id == c.id)?);
    }
    if !crowded(&boxes, window) {
        return None;
    }
    let (row, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut group.children)
        .into_iter()
        .partition(window_control);
    group.children = rest;
    Some(
        row.into_iter()
            .zip(spans)
            .map(|(mut c, (x, y))| {
                c.x = x;
                c.y = y;
                c.z = group.z;
                c.shows_with = c.shows_with.or(group.shows_with);
                c
            })
            .collect(),
    )
}

fn spread(row: Vec<(&mut SkinNode, &Laid)>, window: (i32, i32)) -> Option<Row> {
    let first = row.first()?.1.art;
    let [x, top, width, height] = hit_area(first, window);
    let right = x + width;
    let mut edge = right;
    let mut shifts = Vec::new();
    for (n, b) in row {
        let [x, _, width, _] = hit_area(b.art, window);
        let left = x.min(edge - width);
        let NodeSpan::Fixed {
            at: Anchor::End(offset),
            ..
        } = &mut n.x
        else {
            return None;
        };
        let next = offset.checked_add(i16::try_from(x - left).ok()?)?;
        shifts.push((offset, next, n.id.clone()));
        edge = left;
    }
    if edge < 0 {
        return None;
    }
    let buttons = shifts
        .into_iter()
        .map(|(offset, next, id)| {
            *offset = next;
            id
        })
        .collect();
    Some(Row {
        buttons,
        band: [edge, top, right - edge, height],
        art_bottom: first[1] + first[3],
    })
}

/// A separate action below the caption row keeps its art and press size.
/// If its centred target enters newly reserved caption space, move it
/// down just far enough to clear that space.
fn clear_below(nodes: &mut [SkinNode], laid: &[Laid], rows: &[Row], window: (i32, i32)) {
    for n in nodes {
        if let (
            NodeRole::Button,
            NodeSpan::Fixed {
                at: Anchor::Start(top),
                ..
            },
        ) = (n.role, &mut n.y)
        {
            if let Some(node) = laid.iter().find(|b| b.id == n.id) {
                let want = hit_area(node.art, window);
                let shift = rows
                    .iter()
                    .filter(|row| node.art[1] >= row.art_bottom && overlap(row.band, want))
                    .map(|row| row.band)
                    .map(|band| band[1] + band[3] - want[1])
                    .max()
                    .unwrap_or(0);
                if let Ok(shift) = i16::try_from(shift) {
                    *top = top.saturating_add(shift);
                }
            }
        }
        clear_below(&mut n.children, laid, rows, window);
    }
}

#[cfg(test)]
#[path = "caption_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "caption_packs_tests.rs"]
mod packs_tests;
