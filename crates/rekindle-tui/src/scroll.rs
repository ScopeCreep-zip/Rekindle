//! Where a view is in what it shows, as a mark on a track of cells.

use std::ops::Range;

/// How much there is, how much of it shows, and how far in the view begins.
/// The unit is whatever the caller counts in: rows, items, messages.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Extent {
    pub content: usize,
    pub viewport: usize,
    pub offset: usize,
}

/// The cells of a track `track` long that the mark covers. Empty when
/// everything shows: a mark says there is more, so it is not drawn when
/// there is not.
pub fn thumb(extent: Extent, track: u16) -> Range<u16> {
    let Extent {
        content,
        viewport,
        offset,
    } = extent;
    if track == 0 || content <= viewport || viewport == 0 {
        return 0..0;
    }
    let cells = usize::from(track);
    let length = (cells.saturating_mul(viewport) / content).clamp(1, cells);
    let furthest = content - viewport;
    let travel = cells - length;
    let offset = offset.min(furthest);
    let start = travel.saturating_mul(offset) / furthest;
    // Hold the first and the last cell for the two ends, where the track
    // has a cell between them to give.
    let between = 0 < offset && offset < furthest && travel >= 2;
    let start = if between {
        start.clamp(1, travel - 1)
    } else {
        start
    };
    let start = u16::try_from(start).unwrap_or(track);
    let length = u16::try_from(length).unwrap_or(track);
    start..start.saturating_add(length).min(track)
}

#[cfg(test)]
#[path = "scroll_tests.rs"]
mod tests;
