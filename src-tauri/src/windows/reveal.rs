//! Bring an existing window back: shown, restored and focused, on every
//! desktop the app runs on.
//!
//! A window hidden to the tray (`hide()`, the buddy list's close) is an
//! unmapped toplevel; on Wayland it must be mapped again with `show()`
//! (GTK `show_all`, tao-0.37.1 `platform_impl/linux/event_loop.rs:306-311`),
//! and Wayland reports no minimized state back to the client, so the
//! restore cannot be decided from `is_minimized`: `unminimize()` is always
//! sent (`deiconify`, a no-op on a window that is not iconified). tao queues
//! `show()` to the GTK main loop and drops a focus request while GTK still
//! reports the window hidden (`platform_impl/linux/window.rs:582-583`); the
//! show itself maps the window, which is what makes it visible again.

use super::skin_reveal::Show;
pub(super) use diagnostic_label as label;

/// Categorical label for window diagnostics.
pub(crate) fn diagnostic_label(label: &str) -> &'static str {
    crate::window_labels::WindowKind::of_label(label)
        .map_or("unknown", crate::window_labels::WindowKind::pattern)
}

/// The native operations a reveal takes (a seam for the tests).
pub(super) trait Revealable {
    fn label(&self) -> &str;
    fn show(&self) -> tauri::Result<()>;
    fn show_in_background(&self) -> tauri::Result<()>;
    fn unminimize(&self) -> tauri::Result<()>;
    fn set_focus(&self) -> tauri::Result<()>;
}

impl<R: tauri::Runtime> Revealable for tauri::WebviewWindow<R> {
    fn label(&self) -> &str {
        tauri::WebviewWindow::<R>::label(self)
    }

    fn show(&self) -> tauri::Result<()> {
        tauri::WebviewWindow::<R>::show(self)
    }
    fn show_in_background(&self) -> tauri::Result<()> {
        let window = self.clone();
        self.run_on_main_thread(move || {
            if show_in_background(&window).is_err() {
                tracing::warn!(label = label(window.label()), "background show failed");
            }
        })
    }

    fn unminimize(&self) -> tauri::Result<()> {
        tauri::WebviewWindow::<R>::unminimize(self)
    }
    fn set_focus(&self) -> tauri::Result<()> {
        tauri::WebviewWindow::<R>::set_focus(self)
    }
}

/// Show, restore and focus `window` (see the module docs). Failures are
/// logged and never abort the caller.
pub(super) fn reveal(window: &impl Revealable) {
    let label = label(window.label());
    tracing::debug!(label, "reveal window");
    if window.show().is_err() {
        tracing::warn!(label, "reveal: show failed");
    }
    if window.unminimize().is_err() {
        tracing::trace!(label, "reveal: unminimize failed");
    }
    if window.set_focus().is_err() {
        tracing::warn!(label, "reveal: set_focus failed");
    }
}

#[cfg(target_os = "linux")]
fn show_in_background<R: tauri::Runtime>(window: &tauri::WebviewWindow<R>) -> tauri::Result<()> {
    use gtk::prelude::{GtkWindowExt, WidgetExt};

    let widget = window.gtk_window()?;
    widget.set_accept_focus(false);
    widget.set_focus_on_map(false);
    widget.show_all();
    widget.set_accept_focus(true);
    widget.set_focus_on_map(true);
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn show_in_background<R: tauri::Runtime>(window: &tauri::WebviewWindow<R>) -> tauri::Result<()> {
    window.set_focusable(false)?;
    let shown = window.show();
    let restored = window.set_focusable(true);
    shown.and(restored)
}

pub(super) fn show_skinned(window: &impl Revealable, show: Show, staged: bool) {
    match show {
        Show::InPlace => {
            tracing::debug!(label = label(window.label()), "keep skin window in place");
        }
        Show::First | Show::Background => {
            let label = label(window.label());
            tracing::debug!(
                label,
                ?show,
                staged,
                activation = "none",
                "reveal first window"
            );
            // GTK's staged first show already mapped with the intended focus
            // policy. Expose only removes the allocation stage.
            if staged {
                return;
            }
            let result = if show == Show::Background {
                window.show_in_background()
            } else {
                window.show()
            };
            if result.is_err() {
                tracing::warn!(label, "first show failed");
            }
        }
        Show::Raise => reveal(window),
    }
}

/// Show an ordinary window immediately. A skin window uses the same
/// native and document handshake as its first show.
pub fn reveal_window(window: &tauri::WebviewWindow) {
    if super::skin_load::framed(window) {
        super::skin_load::request(window, Show::Raise);
    } else {
        reveal(window);
    }
}

#[cfg(test)]
#[path = "reveal_tests.rs"]
mod tests;
