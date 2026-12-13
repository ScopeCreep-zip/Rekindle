//! The content floor of a skinned InfoView popup.

use rekindle_types::dto::{
    skin::{PopupLayout, SkinWindow},
    skin_tree::NodeRole,
};

/// Minimum scrollport for a friend header and its profile action, allowing
/// for a nickname and a wrapped status in a narrow pane.
const CHAT_CONTENT_HEIGHT: i32 = 96;
/// The community header and the standard Events, Pinned, and Game Servers
/// sections, including each section's empty-state row and the gaps.
const COMMUNITY_CONTENT_HEIGHT: i32 = 176;
/// The two 6 px edges of the InfoView content box in skin-tree.css.
const PADDING: i32 = 12;

/// Preserve the authored placement and grow a popup's native height floor
/// when a stretching InfoView needs room for the standard content.
pub(crate) fn min_height(popup: &PopupLayout, window: SkinWindow) -> u16 {
    let content_height = match window {
        SkinWindow::Main | SkinWindow::Chat => CHAT_CONTENT_HEIGHT,
        SkinWindow::Community => COMMUNITY_CONTENT_HEIGHT,
    };
    let width = i32::from(popup.width.max(popup.min_width));
    let fits = |height: u16| {
        let height = i32::from(height);
        popup
            .tree
            .boxes(width, height)
            .into_iter()
            .filter(|(node, _)| node.role == NodeRole::InfoView)
            .all(|(node, [_, top, _, tall])| {
                let visible = (top + tall).min(height) - top.max(0);
                let inset = i32::from(node.inset.map_or(0, |inset| inset.top));
                visible >= content_height + PADDING + inset
            })
    };
    let mut low = popup.min_height;
    let mut high = u16::try_from(crate::shape::MAX_WINDOW_HEIGHT).expect("height is in u16");
    // A fixed slot may not gain space as the window grows. Keep the
    // pack's minimum when changing the native size cannot fit its slot.
    if low >= high || fits(low) || !fits(high) {
        return low;
    }
    while low < high {
        let mid = low + (high - low) / 2;
        if fits(mid) {
            high = mid;
        } else {
            low = mid + 1;
        }
    }
    low
}
