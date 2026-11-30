//! Pack dimensions inform construction of a framed window.

use rekindle_types::dto::skin::{SkinWindow, WindowLayout};

use super::{skin, Shaped};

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

/// Request the new pack’s preferred size for a floating window. Its actual
/// allocation still drives the presentation mode.
pub(super) fn apply_switch(window: &tauri::WebviewWindow, shaped: &Shaped, size: (f64, f64)) {
    #[cfg(target_os = "linux")]
    let floating = super::linux::can_resize(window.label(), shaped);
    #[cfg(not(target_os = "linux"))]
    let floating = {
        let _ = shaped;
        matches!(window.is_maximized(), Ok(false)) && matches!(window.is_fullscreen(), Ok(false))
    };
    if floating {
        if let Err(error) = window.set_size(tauri::LogicalSize::new(size.0, size.1)) {
            tracing::debug!(%error, "could not resize the window for its new skin");
        }
    }
}
