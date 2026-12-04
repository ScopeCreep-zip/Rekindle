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

pub(in crate::skin_tree) fn help_control(node: &SkinNode) -> bool {
    node.triggers.iter().any(|trigger| {
        trigger.presses()
            && matches!(
                trigger.run,
                SkinAction::Menu(EngineMenu::Help | EngineMenu::CwHelp | EngineMenu::GcHelp)
            )
    })
}

fn starts(buttons: &[(usize, [i32; 4])], width: i32, edge: i32) -> Option<Vec<i32>> {
    let mut out = Vec::new();
    let mut end = 0;
    for &(_, art) in buttons {
        let centre = art[0] + art[2] / 2;
        let first = end.max(centre - HIT + edge);
        if first > centre || first + HIT > width {
            return None;
        }
        out.push(first);
        end = first + HIT;
    }
    Some(out)
}

/// Apportion a row horizontally. The artwork's centre must land on its
/// own target or its boundary, even when glyphs are only half a target
/// apart. Drawing and pointer placement remain independent.
fn window_row((area, live): (&mut [[i32; 4]], &[(&SkinNode, [i32; 4])]), window: (i32, i32)) {
    let mut buttons: Vec<_> = live
        .iter()
        .enumerate()
        .filter(|(_, (node, _))| window_control(node))
        .map(|(i, (_, art))| (i, *art))
        .collect();
    if !buttons.iter().any(|&(i, _)| small(area[i])) {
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

/// A short Help trigger often shares its art with a label; try the
/// available vertical slack before taking space from another control.
fn help_targets((area, live): (&mut [[i32; 4]], &[(&SkinNode, [i32; 4])]), window: (i32, i32)) {
    for (i, (node, art)) in live.iter().enumerate() {
        if !help_control(node) || !small(area[i]) {
            continue;
        }
        let [x, ideal_y, width, height] = hit_area(*art, window);
        let y_min = (art[1] + art[3] - height).max(0);
        let y_max = art[1].min(window.1 - height);
        let best = (y_min..=y_max)
            .filter(|&y| {
                area.iter()
                    .enumerate()
                    .all(|(j, other)| i == j || !overlap([x, y, width, height], *other))
            })
            .min_by_key(|&y| (y - ideal_y).abs());
        if let Some(y) = best {
            area[i] = [x, y, width, height];
        }
    }
}

pub(super) fn distribute(
    area: &mut [[i32; 4]],
    live: &[(&SkinNode, [i32; 4])],
    window: (i32, i32),
) {
    window_row((area, live), window);
    help_targets((area, live), window);
}
