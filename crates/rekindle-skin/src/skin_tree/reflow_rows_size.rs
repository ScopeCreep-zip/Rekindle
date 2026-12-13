//! The compact layout's sizes (`skin-reflow.css`), CSS px, from which
//! [`super`] budgets the reflowed flow. The stylesheet states each in px,
//! never rem: the app's root font is 12 px (`global.css`), so a rem there
//! is 12 px and would lay every such box at three quarters of its budget.

use rekindle_types::dto::skin_reflow::{ReflowNode, ReflowShow};
use rekindle_types::dto::skin_tree::ShellNode;

use super::{kind, presses};

/// A control's smallest box (`min-block-size: 24px`, WCAG 2.5.8).
pub const TARGET: i32 = 24;
/// A bordered Text control's border, each side.
pub const BORDER: i32 = 1;
/// Gap between items in a row and between rows (`gap: 4px`).
pub const GAP: i32 = 4;
/// A section's padding, each side (`padding: 4px`).
pub const SECTION_PAD: i32 = 4;
/// The body's padding, each side (room for a focus ring).
pub const BODY_PAD: i32 = 4;
/// The scrollbar the reflowed body always reserves (`skin-reflow.css`
/// `.skin-reflow-body { overflow-y: scroll }`, its width `scrollbar.css`'s
/// `::-webkit-scrollbar { width: 8px }`, a test reads that line). Every row
/// is budgeted in the width it leaves, and the window lays that width
/// whether or not the body scrolls: with the bar only while scrolling, a
/// floor that fit only without it was bistable, one overflow showed the
/// bar, the bar wrapped an exactly full row, and the wrap kept the overflow
/// (Total Chaos's buddy list at 304, Mac reflow-fit 2026-12-12).
pub const SCROLLBAR: i32 = 8;
/// The frame's border zone with grips (`--reflow-grip-zone`), else
/// its 1 px border.
pub const GRIP_ZONE: i32 = 8;
/// A label's inline padding, each side (`padding-inline: 4px`).
pub const LABEL_PAD: i32 = 4;
/// The tighter layout keeps two pixels of breathing room around each caption.
pub const TIGHT_LABEL_PAD: i32 = 2;
/// The content section's floor (`min-block-size: 96px`).
pub const CONTENT_MIN: i32 = 96;
/// A view's list (`.skin-tree-view-content`, `min-block-size: 160px`).
pub const VIEW_MIN: i32 = 160;
/// A drag strip's basis (`flex: 1 1 64px`).
pub const DRAG_BASIS: i32 = 64;
/// The composer field (`flex: 1 1 160px`, `min-block-size: 50px`): its
/// block size is the textarea's two rows (2 x 18 px lines, 6 px padding and
/// a 1 px border each side), the height it lays at.
pub const EDIT: (i32, i32) = (160, 50);
/// A compact composer still holds one text line and the native 34 px buttons.
pub const TIGHT_EDIT: i32 = 34;
/// The tight caption band retains its targets with less vertical padding.
pub const TIGHT_TITLE_PAD: i32 = 2;
/// Difference between the authored 380 px and the tight 352 px conversation.
pub const TIGHT_CONVERSATION_REDUCTION: i32 = 28;

fn text_width(words: &str, pad: i32) -> i32 {
    use crate::skin_tree::label_style::{word_units, BOLD_WEIGHT};
    // Reserve 25% above Tahoma Bold's advances for the other faces in the
    // shell's font stack. Both kinds of compact label use this same face size.
    let units = u64::from(word_units(words, BOLD_WEIGHT));
    const SCALED_EM: u64 = 2048 * 4;
    let advance = (units * 11 * 5).div_ceil(SCALED_EM);
    i32::try_from(advance).expect("skin labels fit in i32") + 2 * pad
}

pub(super) fn fixed_extent(n: &ShellNode, r: &ReflowNode, tight: bool) -> Option<[u16; 2]> {
    use rekindle_types::dto::skin_tree::{NodeRole, SlotKey};

    let target = TARGET;
    let label_pad = if tight { TIGHT_LABEL_PAD } else { LABEL_PAD };
    let extent = match r.show {
        ReflowShow::Text => {
            let words = r
                .label
                .as_deref()
                .or_else(|| n.label.as_ref().map(|l| l.text.as_str()))
                .unwrap_or_default();
            let border = if bordered(n) { 2 * BORDER } else { 0 };
            [
                text_width(words, label_pad).max(target) + border,
                target + border,
            ]
        }
        ReflowShow::Icon => {
            if let Some(art) = &r.art {
                [
                    i32::from(art.normal.width).max(target),
                    i32::from(art.normal.height).max(target),
                ]
            } else if let Some(cover) = n.label.as_ref().and_then(|l| l.cover) {
                [
                    i32::from(cover[2]).clamp(target, 48),
                    i32::from(cover[3]).clamp(target, 48),
                ]
            } else {
                [target, target]
            }
        }
        ReflowShow::Mount => match n.role {
            NodeRole::NameField => [88, target],
            NodeRole::StatusText => [text_width("Connecting…", LABEL_PAD), target],
            NodeRole::ChatTitle => [80, target],
            NodeRole::Slot(SlotKey::InfoviewButton) => [text_width("Info view", label_pad), target],
            NodeRole::Slot(SlotKey::ChatSend) => r.art.as_ref().map_or(
                [
                    text_width("Send", LABEL_PAD) + 2 * BORDER,
                    target + 2 * BORDER,
                ],
                |art| {
                    let edit = if tight { TIGHT_EDIT } else { EDIT.1 };
                    [
                        i32::from(art.normal.width).max(target),
                        i32::from(art.normal.height).clamp(target, edit),
                    ]
                },
            ),
            _ => return None,
        },
        _ => return None,
    };
    Some(extent.map(|v| u16::try_from(v).unwrap_or(u16::MAX)))
}

/// Whether a Text node draws a box (`[role=button|menuitem|tab]`).
fn bordered(n: &ShellNode) -> bool {
    matches!(
        kind(n).as_str(),
        "button" | "tab" | "menuTitle" | "knob" | "windowButton"
    ) || presses(n)
}
