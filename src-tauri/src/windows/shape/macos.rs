//! macOS shaper: a cursor tracker that toggles click-through as the cursor
//! crosses the silhouette's edge.
//!
//! AppKit has no input-region API: `NSWindow.ignoresMouseEvents` is all or
//! nothing, and a WKWebView window, drawn through a layer tree, is a hit
//! over its whole rectangle whatever its alpha (research §4). The visible
//! shape already comes from alpha (tao 0.37.1 `macos/window.rs:542-557`
//! `setOpaque(false)` + wry's transparent WKWebView). Input follows the
//! silhouette by sampling Tauri's cursor position and applying input on
//! the AppKit thread. The tracker ends when the window is destroyed and
//! checks visibility again on the same turn as sampling the pointer.
//!
//! **Edge-tick limitation (recorded in plan SK0):** the state changes at
//! most once per [`CURSOR_TICK`], so a click within one tick of crossing the
//! silhouette's edge can land on the wrong side, on the edge pixels only.
//! Xfire's own 1-bit regions had hard edges too.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use objc2::{msg_send, runtime::AnyObject};
use parking_lot::Mutex;
use tauri::WebviewWindow;
use tokio::sync::{oneshot, Notify};
use tokio_util::sync::CancellationToken;

use super::geometry::{local_point, Silhouette};

/// About one display frame.
const CURSOR_TICK: Duration = Duration::from_millis(16);
/// The poll interval while the window is hidden.
const CURSOR_IDLE_TICK: Duration = Duration::from_millis(250);

/// What one tick decides: whether the window should ignore the mouse.
///
/// The window ignores the mouse only while the cursor is inside its
/// rectangle and outside the silhouette; outside the rectangle it takes no
/// events anyway, so input stays on and is ready the moment the cursor
/// comes back over art.
pub(super) fn should_ignore(silhouette: &Silhouette, local: (f64, f64), size: (u32, u32)) -> bool {
    let inside_window = local.0 >= 0.0
        && local.1 >= 0.0
        && local.0 < f64::from(size.0)
        && local.1 < f64::from(size.1);
    inside_window && !silhouette.contains(local.0, local.1)
}

/// The cursor relative to `window` in its device pixels, with its size.
fn sample(window: &WebviewWindow) -> Result<((f64, f64), (u32, u32)), String> {
    let cursor = window.cursor_position().map_err(|e| e.to_string())?;
    let primary = window
        .primary_monitor()
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "no primary monitor".to_owned())?;
    let position = window.inner_position().map_err(|e| e.to_string())?;
    let scale = window.scale_factor().map_err(|e| e.to_string())?;
    let size = window.inner_size().map_err(|e| e.to_string())?;
    let local = local_point(
        (cursor.x, cursor.y),
        primary.scale_factor(),
        (position.x, position.y),
        scale,
    );
    Ok((local, (size.width, size.height)))
}

/// Set click-through to `want`, recording it in `ignoring` (shared by the
/// tracker and the shaper, so neither acts on a stale state).
pub(super) fn set(window: &WebviewWindow, ignoring: &AtomicBool, want: bool) -> Result<(), String> {
    let native = window
        .ns_window()
        .map_err(|error| error.to_string())?
        .cast::<AnyObject>();
    // SAFETY: callers are on the main thread and own the live window.
    unsafe {
        let _: () = msg_send![native, setIgnoresMouseEvents: want];
    }
    ignoring.store(want, Ordering::Relaxed);
    Ok(())
}

/// Apply `silhouette` under the cursor now, before the tracker's next tick.
pub(super) fn apply_now(
    window: &WebviewWindow,
    silhouette: &Silhouette,
    ignoring: &AtomicBool,
) -> Result<(), String> {
    let (local, size) = sample(window)?;
    set(window, ignoring, should_ignore(silhouette, local, size))
}

/// Run the tracker for `window` until `stop` is cancelled. `current` is
/// the silhouette the shaper last applied; `ignoring` the click-through
/// state last set.
pub(super) fn start(
    window: WebviewWindow,
    current: Arc<Mutex<Option<Silhouette>>>,
    ignoring: Arc<AtomicBool>,
    wake: Arc<Notify>,
    stop: CancellationToken,
) {
    tauri::async_runtime::spawn(async move {
        loop {
            let (done, turn) = oneshot::channel();
            let target = window.clone();
            let current = Arc::clone(&current);
            let ignoring = Arc::clone(&ignoring);
            if let Err(error) = window.run_on_main_thread(move || {
                if super::super::skin_load::is_staged(&target) {
                    let _ = done.send(false);
                    return;
                }
                let visible = target.is_visible().unwrap_or(false);
                let shape = current.lock();
                let want = visible
                    && shape.as_ref().is_some_and(|silhouette| {
                        sample(&target)
                            .is_ok_and(|(local, size)| should_ignore(silhouette, local, size))
                    });
                if want != ignoring.load(Ordering::Relaxed) {
                    if let Err(error) = set(&target, &ignoring, want) {
                        tracing::debug!(%error, label = target.label(), "cursor toggle failed");
                    }
                }
                let _ = done.send(visible);
            }) {
                tracing::debug!(%error, label = window.label(), "cursor turn failed");
                break;
            }
            let visible = tokio::select! {
                () = stop.cancelled() => break,
                result = turn => match result {
                    Ok(visible) => visible,
                    Err(_) => break,
                },
            };
            let tick = if visible {
                CURSOR_TICK
            } else {
                CURSOR_IDLE_TICK
            };
            tokio::select! {
                () = stop.cancelled() => break,
                () = tokio::time::sleep(tick) => {}
                () = wake.notified() => {}
            }
        }
    });
}

#[cfg(test)]
#[path = "macos_tests.rs"]
mod tests;
