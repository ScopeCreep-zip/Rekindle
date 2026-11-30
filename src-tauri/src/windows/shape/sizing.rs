//! Pack dimensions inform construction of a framed window.

use rekindle_types::dto::skin::{SkinWindow, WindowLayout};

use super::skin;

fn wanted(initial: f64, minimum: u16, default: Option<u16>, maximum: Option<u16>) -> f64 {
    let preferred = default.map_or(initial, f64::from).max(f64::from(minimum));
    maximum.map_or(preferred, |max| preferred.min(f64::from(max)))
}

pub(super) fn preferred(frame: SkinWindow, layout: Option<&WindowLayout>) -> Option<(f64, f64)> {
    let base = super::super::size(skin::kind_of(frame));
    let Some(layout) = layout else {
        return Some(base.inner);
    };
    let minimum = rekindle_skin::shape::authored_minimum(frame, layout)?;
    let hints = layout.size_hints;
    let (max_w, max_h) = rekindle_skin::shape::max_size(frame, minimum, &hints);
    Some((
        wanted(base.inner.0, minimum.0, hints.default_width, max_w),
        wanted(base.inner.1, minimum.1, hints.default_height, max_h),
    ))
}
