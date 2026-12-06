//! Share a title row's pointer space without changing its artwork.

use rekindle_types::dto::skin_action::{EngineMenu, SkinAction};
use rekindle_types::dto::skin_tree::{NodeRole, SkinNode};

use super::super::validate::{hit_area, overlap, HIT};
use super::{small, under};

pub(in crate::skin_tree) fn window_control(node: &SkinNode) -> bool {
    matches!(node.role, NodeRole::WindowButton(_))
        || node.triggers.iter().any(|trigger| {
            trigger.presses()
                && matches!(
                    trigger.run,
                    SkinAction::Minimize | SkinAction::Maximize | SkinAction::Close
                )
        })
}

pub(in crate::skin_tree) fn menu_control(node: &SkinNode) -> bool {
    node.triggers.iter().any(|trigger| {
        trigger.presses()
            && matches!(trigger.run, SkinAction::Menu(menu) if menu != EngineMenu::Status)
    })
}

fn starts(buttons: &[(usize, [i32; 4])], width: i32, edge: i32) -> Option<Vec<i32>> {
    let mut out = Vec::new();
    let mut end = 0;
    for &(_, art) in buttons {
        let centre_floor = art[0] + art[2] / 2;
        let centre_ceil = art[0] + (art[2] + 1) / 2;
        let first = end.max(centre_ceil - HIT + edge);
        if first > centre_floor || first + HIT > width {
            return None;
        }
        out.push(first);
        end = first + HIT;
    }
    Some(out)
}

/// Apportion a row horizontally. Allow room for WebKit to round the
/// artwork's centre to a whole pixel when the row can fit it. Drawing
/// and pointer placement remain independent.
fn window_row(area: &mut [[i32; 4]], live: &[(&SkinNode, [i32; 4])], window: (i32, i32)) {
    let mut buttons: Vec<_> = live
        .iter()
        .enumerate()
        .filter(|(_, (node, _))| window_control(node))
        .map(|(i, (_, art))| (i, *art))
        .collect();
    if !buttons.iter().any(|&(i, _)| small(area[i])) {
        return;
    }
    let row_top = buttons.iter().map(|(_, art)| art[1]).max();
    let row_bottom = buttons.iter().map(|(_, art)| art[1] + art[3]).min();
    if row_top >= row_bottom {
        return;
    }
    buttons.sort_by_key(|&(_, art)| art[0] + art[2] / 2);
    let Some(starts) = starts(&buttons, window.0, 1).or_else(|| starts(&buttons, window.0, 0))
    else {
        return;
    };
    let mut next = window.0;
    for (&(i, art), &first) in buttons.iter().zip(&starts).rev() {
        let ideal = hit_area(art, window);
        let x = ideal[0].clamp(first, (next - HIT).min(art[0] + art[2] / 2));
        let top = ideal[1];
        area[i] = [x, top, HIT, ideal[3]];
        next = x;
    }
    for (i, (node, art)) in live.iter().enumerate() {
        if window_control(node) {
            continue;
        }
        let before = area[i];
        for &(j, _) in &buttons {
            let rect = area[j];
            under(&mut area[i], *art, rect);
        }
        if before != area[i] && small(area[i]) {
            let [x, y, w, h] = area[i];
            let below = [x, y, w, h.max(HIT)];
            if y + below[3] <= window.1
                && area
                    .iter()
                    .enumerate()
                    .all(|(j, rect)| i == j || !overlap(below, *rect))
            {
                area[i] = below;
            }
        }
    }
}

/// Menu triggers often share their location with a label. Find the closest
/// 24 px box that keeps the label's centre clickable.
fn menu_targets(
    area: &mut [[i32; 4]],
    live: &[(&SkinNode, [i32; 4])],
    window: (i32, i32),
    views: &[[i32; 4]],
) {
    for (i, (node, art)) in live.iter().enumerate() {
        if !menu_control(node) || !small(area[i]) {
            continue;
        }
        let [_, _, width, height] = hit_area(*art, window);
        let [ideal_x, ideal_y, _, _] = area[i];
        let positions = |centre: i32, length: i32, ideal: i32, available: i32| {
            (centre - length + 1).max(0).max(ideal - HIT)
                ..=centre.min(available - length).min(ideal + HIT)
        };
        let xs = positions(art[0] + art[2] / 2, width, ideal_x, window.0);
        let ys = positions(art[1] + art[3] / 2, height, ideal_y, window.1);
        let mut candidates: Vec<_> = xs
            .flat_map(|x| ys.clone().map(move |y| [x, y, width, height]))
            .collect();
        candidates.sort_by_key(|rect| {
            let dx = (rect[0] - ideal_x).abs();
            (dx + (rect[1] - ideal_y).abs(), dx)
        });
        if let Some(target) = candidates.into_iter().find(|&target| {
            views.iter().all(|view| !overlap(target, *view))
                && area
                    .iter()
                    .enumerate()
                    .all(|(j, other)| i == j || !overlap(target, *other))
        }) {
            area[i] = target;
        }
    }
}

pub(super) fn distribute(
    area: &mut [[i32; 4]],
    live: &[(&SkinNode, [i32; 4])],
    frame: [i32; 4],
    views: &[[i32; 4]],
) {
    // A popup menu rail can carry the same actions as a titlebar menu but
    // its controls belong to the rail's own stack and sizing.
    if !live.iter().any(|(node, _)| window_control(node)) {
        return;
    }
    let [left, top, width, height] = frame;
    let local = |[x, y, w, h]: [i32; 4]| [x - left, y - top, w, h];
    let placed: Vec<_> = live.iter().map(|&(node, art)| (node, local(art))).collect();
    let views: Vec<_> = views.iter().copied().map(local).collect();
    for rect in area.iter_mut() {
        *rect = local(*rect);
    }
    window_row(area, &placed, (width, height));
    menu_targets(area, &placed, (width, height), &views);
    for rect in area {
        rect[0] += left;
        rect[1] += top;
    }
}
