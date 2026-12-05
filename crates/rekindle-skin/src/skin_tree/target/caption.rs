//! Make room for right-aligned caption controls whose authored sprites
//! are too close together for the ordinary target solver.

use rekindle_types::dto::skin_tree::{Anchor, NodeRole, NodeSpan, SkinNode, SkinTree, TargetRule};

use super::{hit_area, overlap, small, targets, Laid, HIT};

/// Preserve the authored row whenever disjoint press boxes can contain
/// its sprites. Otherwise, keep the trailing button in place and spread
/// the row inward. A nearby action below the row may need to give it
/// vertical room. The ordinary solver checks the resulting geometry.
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
/// window edge, contain all the sprites on the row? With the art on one
/// line, two such rectangles must be disjoint horizontally.
fn fits_in_place(row: &[(&mut SkinNode, &Laid)], mut edge: i32) -> bool {
    row.iter().all(|(_, laid)| {
        let [x, _, width, _] = laid.art;
        let right = edge.min(x + width.max(HIT));
        edge = right - width.max(HIT);
        edge >= 0 && right >= x + width
    })
}

fn spread_rows(nodes: &mut [SkinNode], laid: &[Laid], window: (i32, i32), rows: &mut Vec<Row>) {
    let mut row: Vec<_> = nodes
        .iter_mut()
        .filter(|n| matches!(n.role, NodeRole::WindowButton(_)))
        .filter_map(|n| laid.iter().find(|b| b.id == n.id).map(|b| (n, b)))
        .collect();
    if row.len() >= 2
        && row.iter().any(|(_, b)| small(b.area))
        && row.iter().all(|(n, b)| {
            matches!(
                n.x,
                NodeSpan::Fixed {
                    at: Anchor::End(_),
                    ..
                }
            ) && b.art[1] == row[0].1.art[1]
                && b.art[3] == row[0].1.art[3]
        })
    {
        row.sort_by_key(|(_, b)| std::cmp::Reverse(b.art[0]));
        if !fits_in_place(&row, window.0) {
            if let Some(fit) = spread(row, window) {
                rows.push(fit);
            }
        }
    }
    for node in nodes {
        spread_rows(&mut node.children, laid, window, rows);
    }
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
