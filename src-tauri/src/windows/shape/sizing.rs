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

/// What a window's state says about who chooses its size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct WindowSizeState {
    /// The state was read (on Linux: a live controller and GDK window).
    pub known: bool,
    pub maximized: bool,
    pub fullscreen: bool,
    /// What it was read from, for the log.
    pub detail: String,
}

/// Whether the window manager imposes the size: maximized, fullscreen, or
/// a state that could not be read. Edge tiling is not: in xdg-shell the
/// `tiled_*` states say which edges touch something, not who chooses the
/// size (COSMIC sets all four on toplevels that float at their own size),
/// so an edge-tiled window is asked and its allocation read back.
pub(super) fn imposed(observed: &WindowSizeState) -> bool {
    !observed.known || observed.maximized || observed.fullscreen
}

/// What a skin switch's request did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Switched {
    /// The window manager imposes the size: no request was made, and the
    /// skin lays as that size asks.
    Imposed,
    /// The window was asked for the new pack's default size; its
    /// allocation is read back ([`settled`]).
    Requested,
    /// The request failed: the window keeps the size it held, and the skin
    /// lays as that size asks (reflowed below the pack's minimum).
    Kept,
}

/// Ask window `label` for `size` through `set` unless its size is
/// imposed; a failure is warned with the window and the size.
pub(super) fn request<E: std::fmt::Display>(
    label: &str,
    imposed: bool,
    size: (f64, f64),
    set: impl FnOnce() -> Result<(), E>,
) -> Switched {
    if imposed {
        return Switched::Imposed;
    }
    match set() {
        Ok(()) => Switched::Requested,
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

/// What the allocation read back after a request says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Readback {
    /// The window took a new size (or already had the size asked for).
    Sized,
    /// The window kept the size it had, though another was asked for.
    Kept,
}

/// The read-back outcome: `before` and `after` the request, logical px,
/// against the size `asked`, each within a pixel (fractional scales round).
pub(super) fn settled(before: (f64, f64), after: (f64, f64), asked: (f64, f64)) -> Readback {
    let near = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).abs() <= 1.0 && (a.1 - b.1).abs() <= 1.0;
    if near(after, before) && !near(before, asked) {
        Readback::Kept
    } else {
        Readback::Sized
    }
}

fn logical(window: &tauri::WebviewWindow) -> Option<(f64, f64)> {
    let size = window.inner_size().ok()?;
    let scale = window.scale_factor().ok()?;
    let size = size.to_logical::<f64>(scale);
    Some((size.width, size.height))
}

/// Request the new pack’s preferred size unless the window manager imposes
/// the window's size (ADR 0024: the actual allocation decides the layout).
/// The decision is logged with what it was made from; a request's
/// allocation is read back once it holds still, and a window that kept its
/// size is warned with the window and the size.
pub(super) fn apply_switch(window: &tauri::WebviewWindow, shaped: &Shaped, size: (f64, f64)) {
    #[cfg(target_os = "linux")]
    let observed = super::linux::observed(window.label(), shaped);
    #[cfg(not(target_os = "linux"))]
    let observed = {
        let _ = shaped;
        let maximized = window.is_maximized();
        let fullscreen = window.is_fullscreen();
        WindowSizeState {
            known: maximized.is_ok() && fullscreen.is_ok(),
            maximized: matches!(maximized, Ok(true)),
            fullscreen: matches!(fullscreen, Ok(true)),
            detail: format!("maximized {maximized:?}, fullscreen {fullscreen:?}"),
        }
    };
    let before = logical(window);
    let outcome = request(window.label(), imposed(&observed), size, || {
        window.set_size(tauri::LogicalSize::new(size.0, size.1))
    });
    tracing::info!(
        window = window.label(),
        imposed = imposed(&observed),
        state = %observed.detail,
        before = ?before,
        width = size.0,
        height = size.1,
        outcome = ?outcome,
        "skin switch: window size request"
    );
    if let (Switched::Requested, Some(before)) = (outcome, before) {
        let window = window.clone();
        tauri::async_runtime::spawn(read_back(window, before, size));
    }
}

/// Reads the window's size every 100 ms until it holds still for 300 ms
/// (and has changed, or a second has passed), at most 3 s, then logs what
/// the request did.
async fn read_back(window: tauri::WebviewWindow, before: (f64, f64), asked: (f64, f64)) {
    use std::time::Duration;
    let mut last = before;
    let mut still = 0;
    for tick in 1..=30 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let Some(now) = logical(&window) else { return };
        still = if now == last { still + 1 } else { 0 };
        last = now;
        if still >= 3 && (now != before || tick >= 10) {
            break;
        }
    }
    match settled(before, last, asked) {
        Readback::Sized => tracing::info!(
            window = window.label(),
            after = ?last,
            width = asked.0,
            height = asked.1,
            "skin switch: the window took its new size"
        ),
        Readback::Kept => tracing::warn!(
            window = window.label(),
            size = ?last,
            width = asked.0,
            height = asked.1,
            "skin switch: the window kept its size; the skin lays as that size asks"
        ),
    }
}

#[cfg(test)]
#[path = "sizing_tests.rs"]
mod tests;
