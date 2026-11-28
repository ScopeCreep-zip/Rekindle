//! Project device pixels into the GTK root's logical coordinates. The
//! input region and the visible rectangle are derived from the same union.

use std::collections::BTreeMap;

use super::geometry::{to_logical, LogicalRect, Silhouette, MAX_RECTS};
use super::presentation::WebviewAllocation;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) struct LogicalShape {
    pub rects: Vec<LogicalRect>,
    #[cfg(test)]
    pub bounds: LogicalRect,
}

/// Non-overlapping horizontal runs for the active vertical band.
fn runs(edges: &BTreeMap<i32, i32>) -> Vec<(i32, i32)> {
    let mut depth = 0;
    let mut start = 0;
    let mut runs = Vec::new();
    for (&x, &delta) in edges {
        if depth == 0 {
            start = x;
        }
        depth += delta;
        if depth == 0 {
            runs.push((start, x - start));
        }
    }
    runs
}

fn bands(events: BTreeMap<i32, Vec<(i32, i32)>>) -> Option<Vec<LogicalRect>> {
    let mut active = BTreeMap::new();
    let mut prior = Vec::new();
    let mut start = 0;
    let mut rects = Vec::new();
    for (y, changes) in events {
        for (x, change) in changes {
            let count = active.entry(x).or_insert(0);
            *count += change;
            if *count == 0 {
                active.remove(&x);
            }
        }
        let band = runs(&active);
        if band == prior {
            continue;
        }
        if rects.len() + prior.len() > MAX_RECTS {
            return None;
        }
        rects.extend(prior.into_iter().map(|(x, w)| (x, start, w, y - start)));
        prior = band;
        start = y;
    }
    Some(rects)
}

impl LogicalShape {
    #[cfg(test)]
    pub fn project(silhouette: &Silhouette, canvas: (i32, i32), scale: i32) -> Option<Self> {
        Self::project_at(silhouette, canvas, scale, (0, 0))
    }

    pub fn project_allocation(
        silhouette: &Silhouette,
        allocation: WebviewAllocation,
    ) -> Option<Self> {
        let root = (
            i32::try_from(allocation.root.0).ok()?,
            i32::try_from(allocation.root.1).ok()?,
        );
        let scale = i32::try_from(allocation.physical.width.checked_div(allocation.css.0)?).ok()?;
        Self::project_at(silhouette, root, scale, allocation.origin)
    }

    pub fn project_at(
        silhouette: &Silhouette,
        canvas: (i32, i32),
        scale: i32,
        origin: (i32, i32),
    ) -> Option<Self> {
        if canvas.0 <= 0 || canvas.1 <= 0 || scale <= 0 {
            return None;
        }
        let mut events = BTreeMap::<i32, Vec<(i32, i32)>>::new();
        #[cfg(test)]
        let (mut left, mut top, mut right, mut bottom) = (canvas.0, canvas.1, 0, 0);
        for (x, y, w, h) in to_logical(silhouette, scale) {
            let x = x.saturating_add(origin.0);
            let y = y.saturating_add(origin.1);
            let x1 = x.saturating_add(w).min(canvas.0);
            let y1 = y.saturating_add(h).min(canvas.1);
            let x0 = x.max(0);
            let y0 = y.max(0);
            if x0 >= x1 || y0 >= y1 {
                continue;
            }
            events.entry(y0).or_default().extend([(x0, 1), (x1, -1)]);
            events.entry(y1).or_default().extend([(x0, -1), (x1, 1)]);
            #[cfg(test)]
            {
                (left, top) = (left.min(x0), top.min(y0));
                (right, bottom) = (right.max(x1), bottom.max(y1));
            }
        }
        if events.is_empty() {
            return None;
        }
        Some(Self {
            rects: bands(events)?,
            #[cfg(test)]
            bounds: (left, top, right - left, bottom - top),
        })
    }
}

#[cfg(test)]
#[path = "logical_tests.rs"]
mod tests;
