//! Host sizing policy for a served window and its live authored layout.

use rekindle_types::dto::skin::{SkinWindow, WindowLayout, WindowSizeHints};
use rekindle_types::dto::skin_tree::{NodeRole, SlotKey};

use super::{content_area, min_window, MAX_WINDOW_HEIGHT, MAX_WINDOW_WIDTH};

/// CSS pixels required by the app's layout inside the pack's aperture.
/// Direct and group chat share a shell and use the conversation floor.
#[must_use]
pub const fn content_minimum(window: SkinWindow) -> (u16, u16) {
    const CONVERSATION_WIDTH: u16 = 380;
    match window {
        // The Files view has 64 px and 96 px fixed columns, two 6 px
        // gaps and two 6 px insets. Leave at least 24 px for the name.
        // Height leaves room for the friends search, group heading and row.
        SkinWindow::Main => (64 + 96 + 2 * 6 + 2 * 6 + 24, 96),
        // The conversation layout's existing 380 px width includes room
        // for the group member labels and actions in the single-line header.
        // Allow the chrome row plus a message and its log padding.
        SkinWindow::Chat => (CONVERSATION_WIDTH, 100),
        // The two nonshrinking rails are 170 px (.community-sidebar,
        // 14-sidebar-sections-servers-events.css) and 200 px (.right-panel,
        // 12-channel-settings-inline-slowmode-t.css). The middle keeps the
        // conversation width for chat or the stage request card and actions.
        // Keep the existing 500 px community height floor for the 32 px
        // channel header and the stage hero, status and stacked stage sections.
        SkinWindow::Community => (170 + CONVERSATION_WIDTH + 200, 500),
    }
}

/// The frame's CSS content box and the tree mount both constrain the app.
/// With no matching tree mount the app renders in the CSS content box.
fn aperture(window: SkinWindow, layout: &WindowLayout, width: u16, height: u16) -> (i64, i64) {
    let (_, _, mut w, mut h) = content_area(layout, u32::from(width), u32::from(height));
    let role = match window {
        SkinWindow::Main => NodeRole::Views,
        SkinWindow::Chat | SkinWindow::Community => NodeRole::Slot(SlotKey::ChatArea),
    };
    let (width, height) = (i32::from(width), i32::from(height));
    if let Some(tree) = &layout.tree {
        for (node, [x, y, slot_w, slot_h]) in tree.boxes(width, height) {
            if node.role == role {
                w = w.min(i64::from((x + slot_w).min(width) - x.max(0)));
                h = h.min(i64::from((y + slot_h).min(height) - y.max(0)));
            }
        }
    }
    (w, h)
}

/// The design minimum or the canvas needed for the CSS content box,
/// whichever is larger. This is also the preferred-size floor for a tree
/// with a fixed undersized slot (which always presents reflowed).
fn canvas_minimum(window: SkinWindow, layout: &WindowLayout) -> Option<(u16, u16)> {
    let (w, h) = min_window(layout)?;
    let (content_w, content_h) = content_minimum(window);
    let (_, _, inset_w, inset_h) = content_area(layout, 0, 0);
    Some((
        w.max(u16::try_from(i64::from(content_w) - inset_w).ok()?),
        h.max(u16::try_from(i64::from(content_h) - inset_h).ok()?),
    ))
}

/// First extent with enough space on this axis. Slot spans are fixed,
/// stretched or proportional to the available extent, independently per axis.
fn slot_minimum(min: u16, limit: u16, fits: impl Fn(u16) -> bool) -> u16 {
    if min >= limit || fits(min) || !fits(limit) {
        return min;
    }
    let (mut lo, mut hi) = (min + 1, limit);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if fits(mid) {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    lo
}

/// Smallest preferred canvas for the pack and the Host's window content.
/// The actual allocation is still checked against the geometry budget and
/// the live aperture, including a slot that cannot grow to its content floor.
#[must_use]
pub fn served_minimum(window: SkinWindow, layout: &WindowLayout) -> Option<(u16, u16)> {
    let (w, h) = canvas_minimum(window, layout)?;
    let (content_w, content_h) = content_minimum(window);
    Some((
        slot_minimum(w, u16::try_from(MAX_WINDOW_WIDTH).ok()?, |width| {
            aperture(window, layout, width, h).0 >= i64::from(content_w)
        }),
        slot_minimum(h, u16::try_from(MAX_WINDOW_HEIGHT).ok()?, |height| {
            aperture(window, layout, w, height).1 >= i64::from(content_h)
        }),
    ))
}

/// Whether the actual CSS extent meets both the design and content minima
/// within the authored geometry budget.
#[must_use]
pub fn authored_extent(window: SkinWindow, layout: &WindowLayout, width: u32, height: u32) -> bool {
    if width > MAX_WINDOW_WIDTH || height > MAX_WINDOW_HEIGHT {
        return false;
    }
    let (Ok(width), Ok(height), Some((min_w, min_h))) = (
        u16::try_from(width),
        u16::try_from(height),
        min_window(layout),
    ) else {
        return false;
    };
    if width < min_w || height < min_h {
        return false;
    }
    let (w, h) = aperture(window, layout, width, height);
    let (content_w, content_h) = content_minimum(window);
    w >= i64::from(content_w) && h >= i64::from(content_h)
}

/// Rekindle's ceiling for the buddy list (`SkinWindow::Main`), the narrow
/// vertical window: at most 400 x 900 logical px, unless the pack's own
/// minimum or default asks for more.
pub const MAIN_CEILING: (u16, u16) = (400, 900);

fn ceiling(window: SkinWindow) -> Option<(u16, u16)> {
    (window == SkinWindow::Main).then_some(MAIN_CEILING)
}

/// One axis: the ceiling raised to `minimum` and the pack's `default`,
/// then lowered to the pack's `maximum`, never below `minimum`.
fn axis(
    minimum: u16,
    ceiling: Option<u16>,
    default: Option<u16>,
    maximum: Option<u16>,
) -> Option<u16> {
    let ceiling = ceiling.map(|c| c.max(minimum).max(default.unwrap_or(0)));
    match (ceiling, maximum) {
        (Some(a), Some(b)) => Some(a.min(b).max(minimum)),
        (a, b) => a.or(b).map(|limit| limit.max(minimum)),
    }
}

/// `window`'s maximum (width, height) at `minimum` under the pack's
/// `hints`; `None` on an axis with no limit.
#[must_use]
pub fn max_size(
    window: SkinWindow,
    minimum: (u16, u16),
    hints: &WindowSizeHints,
) -> (Option<u16>, Option<u16>) {
    let ceiling = ceiling(window);
    (
        axis(
            minimum.0,
            ceiling.map(|c| c.0),
            hints.default_width,
            hints.max_width,
        ),
        axis(
            minimum.1,
            ceiling.map(|c| c.1),
            hints.default_height,
            hints.max_height,
        ),
    )
}

/// `layout`'s served maximum: [`max_size`] at its [`served_minimum`].
#[must_use]
pub fn max_window(window: SkinWindow, layout: &WindowLayout) -> Option<(Option<u16>, Option<u16>)> {
    Some(max_size(
        window,
        served_minimum(window, layout)?,
        &layout.size_hints,
    ))
}

#[cfg(test)]
#[path = "sizing_tests.rs"]
mod tests;
