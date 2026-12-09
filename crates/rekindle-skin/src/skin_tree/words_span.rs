//! Where a worded Communities clone's words go (BL22): the clone copies its
//! source tab's art, and where that art draws an icon at its start
//! (StealthX's rail tabs: a bullet in the 27 px the text tile indents,
//! `popups.xml` `IndentLeft="27"` over its button's `OutdentLeft="27"`),
//! the words are laid beside it, never over it. The icon and the words are
//! adjacent roles: the icon keeps its place in the art, the words take the
//! rest of the box from the icon's end, after a gap as wide as the icon's
//! own margin from the art's start (StealthX's bullet at x 8-17 starts
//! the words at x 26).
//!
//! The icon is [`super::cover::icon_box`]'s (what stands off its row's
//! ground and does not reach the art's edge), read in the Normal art; it
//! is at the start when it ends before the box's middle.

use rekindle_types::dto::skin::{RegionState, SkinError, WindowLayout};
use rekindle_types::dto::skin_tree::{NodeRole, NodeSpan, SkinNode, ViewKey};

use super::cover::icon_box;
use super::glyph_face::{each_root_cached, FrameCache};
use crate::package::Package;

/// The words' run across `n` (a fixed width) clear of an icon at its art's
/// start; `None` when the art draws none there.
fn beside(n: &SkinNode, frames: &mut FrameCache<'_, '_>) -> Result<Option<[u16; 2]>, SkinError> {
    let NodeSpan::Fixed { size: w, .. } = &n.x else {
        return Ok(None);
    };
    let Some((frame, dx, _)) = frames.placed(n, RegionState::Normal)? else {
        return Ok(None);
    };
    let Some([left, _, across, _]) = icon_box(&frame) else {
        return Ok(None);
    };
    let end = i32::from(left) + i32::from(across) + dx;
    let start = end + i32::from(left);
    if 2 * end > i32::from(*w) || start <= 0 {
        return Ok(None);
    }
    let Ok(start) = u16::try_from(start) else {
        return Ok(None);
    };
    Ok(Some([start, w.saturating_sub(start)]))
}

fn walk(nodes: &mut [SkinNode], frames: &mut FrameCache<'_, '_>) -> Result<(), SkinError> {
    for n in nodes {
        let plain = n.role == NodeRole::Tab(ViewKey::Communities)
            && n.label
                .as_ref()
                .is_some_and(|l| l.cover.is_none() && l.glyph.is_none());
        if plain {
            let at = beside(n, frames)?;
            if let Some(l) = n.label.as_mut() {
                l.words_span = at;
                if let (Some(style), Some([start, width])) = (&mut l.style, at) {
                    let [x, y, across, height] = style.text_box;
                    let left = x.max(start);
                    let end = x.saturating_add(across).min(start.saturating_add(width));
                    style.text_box = [left, y, end.saturating_sub(left), height];
                }
            }
        }
        walk(&mut n.children, frames)?;
    }
    Ok(())
}

/// Serves the words' run on each worded Communities clone with no cover
/// in `layout`'s tree and popups.
///
/// # Errors
/// A clone's picture missing from the package or not decoding.
pub fn serve(layout: &mut WindowLayout, package: &Package<'_>) -> Result<(), SkinError> {
    each_root_cached(layout, package, walk)
}

#[cfg(test)]
#[path = "words_span_tests.rs"]
mod tests;
