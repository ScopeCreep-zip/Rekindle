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

/// What a skin switch did to a window's size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Switched {
    /// The window manager imposes the size (maximized, fullscreen, tiled):
    /// no request was made, and the skin lays as that size asks.
    Imposed,
    /// The window was asked for the new pack's default size.
    Sized,
    /// The request failed: the window keeps the size it held, and the skin
    /// lays as that size asks (reflowed below the pack's minimum).
    Kept,
}

/// Ask a floating window `label` for `size` through `set`; a failure is
/// warned with the window and the size, and the window keeps its size.
pub(super) fn request<E: std::fmt::Display>(
    label: &str,
    floating: bool,
    size: (f64, f64),
    set: impl FnOnce() -> Result<(), E>,
) -> Switched {
    if !floating {
        return Switched::Imposed;
    }
    match set() {
        Ok(()) => Switched::Sized,
        Err(error) => {
            tracing::warn!(
                window = label,
                width = size.0,
                height = size.1,
                %error,
                "could not size the window to its new skin's default; it keeps its size and lays the skin as that size asks"
            );
            Switched::Kept
        }
    }
}

/// Request the new pack’s preferred size for a floating window. Its actual
/// allocation still drives the presentation mode. The decision is logged
/// with what it was made from: the window state, its size before and the
/// size asked for.
pub(super) fn apply_switch(window: &tauri::WebviewWindow, shaped: &Shaped, size: (f64, f64)) {
    #[cfg(target_os = "linux")]
    let (floating, state) = super::linux::floating(window.label(), shaped);
    #[cfg(not(target_os = "linux"))]
    let (floating, state) = {
        let _ = shaped;
        let maximized = window.is_maximized();
        let fullscreen = window.is_fullscreen();
        (
            matches!(maximized, Ok(false)) && matches!(fullscreen, Ok(false)),
            format!("maximized {maximized:?}, fullscreen {fullscreen:?}"),
        )
    };
    let before = window
        .inner_size()
        .ok()
        .zip(window.scale_factor().ok())
        .map(|(size, scale)| size.to_logical::<f64>(scale));
    let outcome = request(window.label(), floating, size, || {
        window.set_size(tauri::LogicalSize::new(size.0, size.1))
    });
    tracing::info!(
        window = window.label(),
        floating,
        state = %state,
        before = ?before.map(|s| (s.width, s.height)),
        width = size.0,
        height = size.1,
        outcome = ?outcome,
        "skin switch: window size request"
    );
}

#[cfg(test)]
#[path = "sizing_tests.rs"]
mod tests;
