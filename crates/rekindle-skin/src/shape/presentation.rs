//! Layout eligibility and input coverage for a live framed viewport.

use rekindle_types::dto::skin::WindowLayout;
use rekindle_types::dto::skin_tree::{NodeRole, SlotKey};

use super::{min_window, Rect, MAX_WINDOW_HEIGHT, MAX_WINDOW_WIDTH, SCALE_ONE};

/// Whether the actual CSS extent lies within the authored geometry budget.
#[must_use]
pub fn authored_extent(layout: &WindowLayout, width: u32, height: u32) -> bool {
    width <= MAX_WINDOW_WIDTH
        && height <= MAX_WINDOW_HEIGHT
        && min_window(layout).is_some_and(|(w, h)| width >= u32::from(w) && height >= u32::from(h))
}

/// All authored interactive boxes, including expanded controls and grips.
/// The native region takes their union across tabs and button bar pages.
/// CSS owns the routing of presses within that union.
#[must_use]
pub fn input_targets(layout: &WindowLayout, width: u32, height: u32, scale: u32) -> Vec<Rect> {
    let (Ok(width), Ok(height), Some(tree)) =
        (i32::try_from(width), i32::try_from(height), &layout.tree)
    else {
        return Vec::new();
    };
    let edge = |css: i32, round: i64| {
        u32::try_from((i64::from(css) * i64::from(scale) + round) / i64::from(SCALE_ONE))
            .unwrap_or(u32::MAX)
    };
    tree.boxes(width, height)
        .into_iter()
        .filter(|(node, _)| {
            node.interactive()
                || node.frame_node()
                || matches!(
                    node.role,
                    NodeRole::WindowButton(_)
                        | NodeRole::Slot(
                            SlotKey::ChatArea
                                | SlotKey::ChatEdit
                                | SlotKey::ChatSend
                                | SlotKey::InfoviewButton
                        )
                )
        })
        .filter_map(|(node, [x, y, w, h])| {
            let [dx, dy, dw, dh] = node.target.map_or([0, 0, w, h], |target| {
                let [tx, ty, tw, th] = target.area;
                if node.resize_edge().is_some() {
                    [tx, ty, tw, th]
                } else {
                    let [ax, ay, aw, ah] = target.art;
                    [-ax, -ay, w + tw - aw, h + th - ah]
                }
            });
            let right = (x + dx + dw).min(width);
            let bottom = (y + dy + dh).min(height);
            let left = (x + dx).max(0);
            let top = (y + dy).max(0);
            if left >= right || top >= bottom {
                return None;
            }
            let x = edge(left, 0);
            let y = edge(top, 0);
            let ceil = i64::from(SCALE_ONE) - 1;
            Some(Rect {
                x,
                y,
                width: edge(right, ceil) - x,
                height: edge(bottom, ceil) - y,
            })
        })
        .collect()
}
