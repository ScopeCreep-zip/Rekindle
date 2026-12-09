//! AppKit and Win32 sample the current client allocation.

use std::sync::atomic::Ordering;
use std::sync::Arc;

use tauri::WebviewWindow;

use super::{on_main, presentation::WebviewAllocation, sample_now, Shaped, Silhouette};

pub(super) fn queue(window: &WebviewWindow, shaped: &Arc<Shaped>) {
    if shaped.queued.swap(true, Ordering::AcqRel) {
        return;
    }
    let window = window.clone();
    let turn = Arc::clone(shaped);
    super::super::spawn_window_task(&shaped.tasks, "sample native skin allocation", async move {
        tokio::task::yield_now().await;
        on_main(&window, &turn, |window, shaped| {
            shaped.queued.store(false, Ordering::Release);
            sample_now(window, shaped);
        });
    });
}

pub(super) fn sample(window: &WebviewWindow) -> Option<WebviewAllocation> {
    if window.is_minimized().ok()? {
        return None;
    }
    let physical = window.inner_size().ok()?;
    let scale = window.scale_factor().ok()?;
    if physical.width == 0 || physical.height == 0 || !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let logical = physical.to_logical::<u32>(scale);
    Some(WebviewAllocation {
        css: (logical.width, logical.height),
        physical,
        origin: (0, 0),
        root: (physical.width, physical.height),
        scale,
        state: u32::from(window.is_maximized().ok()?)
            | (u32::from(window.is_fullscreen().ok()?) << 1),
    })
}

#[cfg(windows)]
pub(super) fn apply(
    window: &WebviewWindow,
    _: &Shaped,
    silhouette: Option<&Silhouette>,
) -> Result<(), String> {
    let hwnd = window.hwnd().map_err(|e| e.to_string())?;
    match silhouette {
        Some(shape) => super::win32_region::set(hwnd, shape),
        None => super::win32_region::clear(hwnd),
    }
}

#[cfg(target_os = "macos")]
pub(super) fn apply(
    window: &WebviewWindow,
    scoped: &Shaped,
    silhouette: Option<&Silhouette>,
) -> Result<(), String> {
    let mut current = scoped.current.lock();
    if super::super::skin_load::is_staged(window) {
        *current = silhouette.cloned();
        return Ok(());
    }
    if let Some(shape) = silhouette {
        super::macos::apply_now(window, shape, &scoped.ignoring)?;
    } else {
        *current = None;
        super::macos::set(window, &scoped.ignoring, false)?;
    }
    *current = silhouette.cloned();
    Ok(())
}
