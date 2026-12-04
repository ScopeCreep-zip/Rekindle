//! Host sizing policy for a served window and its live authored layout.

use rekindle_types::dto::skin::{SkinWindow, WindowLayout, WindowSizeHints};
use rekindle_types::dto::skin_tree::{NodeRole, SlotKey};

use super::{content_area, min_window, MAX_WINDOW_HEIGHT, MAX_WINDOW_WIDTH};

/// The row a conversation lays above its transcript in the chat area: one
/// line of the shell's `--chrome-height` (28 px), a direct chat's status row
/// or a group's header, which holds its lobby's idle action on the same
/// line (skin-tree.css). The lead (ADR 0024, Linux crit49): a Host minimum
/// never raises a pack above its declared size, so the authored chat area
/// gives the transcript its room from the Host's rows, not by growing the
/// window (7261dd626 asked a group's header and lobby bar stacked, 76 px,
/// and raised Symbiosis's chat from 301 px to 341 px).
pub const CONVERSATION_CHROME: u16 = 28;

/// The transcript's reserved height (`.chat-message-area`, 4rem in
/// skin-tree.css and skin-reflow.css): two message lines and the log's
/// padding, never cut by the rows above it or the composer below it.
pub const TRANSCRIPT_MINIMUM: u16 = 64;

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
        // Height: the conversation's rows above the transcript and the
        // transcript's reserved height.
        SkinWindow::Chat => (CONVERSATION_WIDTH, CONVERSATION_CHROME + TRANSCRIPT_MINIMUM),
        // The two nonshrinking rails are 170 px (.community-sidebar,
        // 14-sidebar-sections-servers-events.css) and 200 px (.right-panel,
        // 12-channel-settings-inline-slowmode-t.css). The middle keeps the
        // conversation width for chat or the stage request card and actions.
        // Keep the existing 500 px community height floor for the 32 px
        // channel header and the stage hero, status and stacked stage sections.
        SkinWindow::Community => (170 + CONVERSATION_WIDTH + 200, 500),
    }
}

/// The smallest window (logical px) the desktop lets a `window` take,
/// whatever its skin: the native minimum it holds against any resize. A
/// pack whose served minimum is above it lays reflowed between the two
/// (ADR 0024). Served on each shell (`SkinShell::floor_width`).
///
/// Each axis is the larger of the smallest built-in authored minimum for
/// the kind and the smallest size every built-in's reflowed flow is usable
/// in (`skin_tree::reflow_rows`, whose tests pin it): no outer scroll, no
/// control cut at its row's edge, tabs on one row. Buddy list: XGlow's 287
/// wide, and 472 tall for Total Chaos's reflowed flow (its title row and
/// actions wrap at that width; Linux crit49 T38 saw the list scroll as a
/// page at 287 x 270). A floor above a pack's
/// authored minimum never forces it off its authored layout; it lays
/// authored at the floor. Chat: Onyx's 396 wide, and 323 tall for
/// Symbiosis's reflowed group conversation (Linux crit49: its body needed
/// 307 px of a 285 px window body at 301 tall). Community: Onyx's 766 wide
/// and StealthX's 608 tall. Each is above the kind's [`content_minimum`].
#[must_use]
pub const fn window_floor(window: SkinWindow) -> (u16, u16) {
    match window {
        SkinWindow::Main => (287, 472),
        SkinWindow::Chat => (396, 323),
        SkinWindow::Community => (766, 608),
    }
}

/// The frame's CSS content box and the tree mount both constrain the app.
/// With no matching tree mount the app renders in the CSS content box.
pub(crate) fn aperture(
    window: SkinWindow,
    layout: &WindowLayout,
    width: u16,
    height: u16,
) -> (i64, i64) {
    let (_, _, mut w, mut h) = content_area(layout, u32::from(width), u32::from(height));
    let role = match window {
        SkinWindow::Main => NodeRole::Views,
        SkinWindow::Chat | SkinWindow::Community => NodeRole::Slot(SlotKey::ChatArea),
    };
    if let Some(tree) = &layout.tree {
        for (node, [x, y, slot_w, slot_h]) in tree.boxes(i32::from(width), i32::from(height)) {
            if node.role == role {
                let [x, y, slot_w, slot_h] = [x, y, slot_w, slot_h].map(i64::from);
                w = w.min((x + slot_w).min(i64::from(width)) - x.max(0));
                h = h.min((y + slot_h).min(i64::from(height)) - y.max(0));
            }
        }
    }
    (w, h)
}

/// Evaluate both axes independently. CSS insets and tree spans on one
/// axis depend only on the canvas extent on that axis.
fn fitting_axes(
    window: SkinWindow,
    layout: &WindowLayout,
    design: (u16, u16),
    width: u16,
    height: u16,
) -> (bool, bool) {
    let (w, h) = aperture(window, layout, width, height);
    let (content_w, content_h) = content_minimum(window);
    (
        width >= design.0 && w >= i64::from(content_w),
        height >= design.1 && h >= i64::from(content_h),
    )
}

/// Smallest canvas within the authored geometry budget where the pack
/// frame and the Host's window content fit on both axes.
#[must_use]
pub fn authored_minimum(window: SkinWindow, layout: &WindowLayout) -> Option<(u16, u16)> {
    let design = min_window(layout)?;
    let (content_w, content_h) = content_minimum(window);
    let (_, _, inset_w, inset_h) = content_area(layout, 0, 0);
    // Skip extents that cannot fit the frame or even the CSS content box.
    let first_w = design
        .0
        .max(u16::try_from(i64::from(content_w) - inset_w).ok()?);
    let first_h = design
        .1
        .max(u16::try_from(i64::from(content_h) - inset_h).ok()?);
    let width = (first_w..=u16::try_from(MAX_WINDOW_WIDTH).ok()?)
        .find(|&w| fitting_axes(window, layout, design, w, first_h).0)?;
    let height = (first_h..=u16::try_from(MAX_WINDOW_HEIGHT).ok()?)
        .find(|&h| fitting_axes(window, layout, design, width, h).1)?;
    Some((width, height))
}

/// Whether the actual CSS extent fits the frame and content on both axes
/// within the authored geometry budget, and is within the served maximum
/// ([`max_window`]): above it the skin lays reflowed (ADR 0024).
#[must_use]
pub fn authored_extent(window: SkinWindow, layout: &WindowLayout, width: u32, height: u32) -> bool {
    let within = |size: u32, max: Option<u16>| max.is_none_or(|m| size <= u32::from(m));
    match max_window(window, layout) {
        Some((max_w, max_h)) if within(width, max_w) && within(height, max_h) => {}
        _ => return false,
    }
    if width > MAX_WINDOW_WIDTH || height > MAX_WINDOW_HEIGHT {
        return false;
    }
    let (Ok(width), Ok(height), Some(design)) = (
        u16::try_from(width),
        u16::try_from(height),
        min_window(layout),
    ) else {
        return false;
    };
    let (width_fits, height_fits) = fitting_axes(window, layout, design, width, height);
    width_fits && height_fits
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

/// `layout`'s served maximum: [`max_size`] at its [`authored_minimum`].
#[must_use]
pub fn max_window(window: SkinWindow, layout: &WindowLayout) -> Option<(Option<u16>, Option<u16>)> {
    Some(max_size(
        window,
        authored_minimum(window, layout)?,
        &layout.size_hints,
    ))
}

#[cfg(test)]
#[path = "sizing_tests.rs"]
mod tests;
