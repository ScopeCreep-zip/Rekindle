//! The pack's floor and the budget served at it (ADR 0024): the narrowest
//! size whose flow ([`super::Flow::budget`]) is usable, and that budget for
//! the shell's drift check.

use rekindle_types::dto::skin::SkinWindow;
use rekindle_types::dto::skin_reflow::{ReflowBudget, ReflowRow, ReflowSection};

use super::{size, Budget, Flow};

/// The budget the Host serves at `width` ([`ReflowBudget`]), for the
/// shell's drift check against the laid body. Its content row is raised
/// to the Host's content minimum ([`content_short`]), as the floor is
/// decided from ([`usable_height`]): the served budget describes the body
/// the floor holds, so a window at its floor lays its budget exactly
/// (Linux #83: Classic's community budgeted 122 px of content while its
/// floor, 667 px tall, laid 508).
#[must_use]
pub fn served(
    flow: &Flow<'_>,
    window: rekindle_types::dto::skin::SkinWindow,
    width: u16,
) -> ReflowBudget {
    let b = flow.budget(i32::from(width));
    let short = content_short(&b, window);
    let px = |v: i32| u16::try_from(v.max(0)).unwrap_or(u16::MAX);
    ReflowBudget {
        view: (flow.views.len() > 1).then_some(b.view),
        width,
        height: px(b.height + short),
        sections: b
            .sections
            .iter()
            .map(|&(section, h)| ReflowRow {
                section,
                height: px(if section == ReflowSection::Content {
                    h + short
                } else {
                    h
                }),
            })
            .collect(),
    }
}

/// How far the budget's content section falls below the Host's
/// [`content_minimum`](crate::shape::content_minimum) height for `window`
/// (with its section padding), 0 where it holds it.
fn content_short(b: &Budget, window: rekindle_types::dto::skin::SkinWindow) -> i32 {
    let (_, content_h) = crate::shape::content_minimum(window);
    let content = b
        .sections
        .iter()
        .find(|s| s.0 == ReflowSection::Content)
        .map_or(0, |s| s.1);
    (i32::from(content_h) + 2 * size::SECTION_PAD - content).max(0)
}

/// The height a usable flow needs at this width, including content and
/// grip insets. A usable flow keeps the aperture and every row in bounds.
#[must_use]
pub fn usable_height(
    flow: &Flow<'_>,
    window: rekindle_types::dto::skin::SkinWindow,
    width: u16,
) -> Option<u16> {
    let content_w = i32::from(crate::shape::content_minimum(window).0);
    // The aperture lies in the body's client width, its bar shown.
    let room = i32::from(width) - flow.body_width(i32::from(width)) + 2 * size::SECTION_PAD;
    // Tight chat chrome wraps into a 352 px pane, including between the
    // community's fixed rails. The whole window still keeps its kind's
    // content minimum across.
    let aperture = if flow.tight && window != SkinWindow::Main {
        content_w - size::TIGHT_CONVERSATION_REDUCTION
    } else {
        content_w
    };
    if i32::from(width) < content_w.max(aperture + room) {
        return None;
    }
    let b = flow.budget(i32::from(width));
    if !b.cut.is_empty() {
        return None;
    }
    u16::try_from(b.height + content_short(&b, window) + 2 * flow.inset()).ok()
}

/// The narrowest usable reflow within the authored minimum and smaller on
/// at least one axis (ADR 0024). If no such size fits, use the authored minimum.
#[must_use]
pub fn pack_floor(
    window: rekindle_types::dto::skin::SkinWindow,
    authored: (u16, u16),
    flow: &Flow<'_>,
) -> (u16, u16) {
    let max_width = authored.0.saturating_sub(u16::from(!flow.tight));
    (0..=max_width)
        .find_map(|w| {
            let h = usable_height(flow, window, w)?;
            (h <= authored.1 && (w < authored.0 || h < authored.1)).then_some((w, h))
        })
        .unwrap_or(authored)
}
