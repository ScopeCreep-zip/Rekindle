//! Give the selected window keyboard focus before a trusted key reaches it.
//!
//! WebDriver's Switch To Window makes a window the current top-level browsing
//! context, but it moves no native focus: with several toplevels open, GTK
//! keeps focus on whichever the window manager last activated, and a trusted
//! key (linux_keys.rs) goes only to the focused widget. A user's click both
//! raises the window and focuses the page, so this does the same: present the
//! toplevel natively, focus its webview, and wait until GTK reports keyboard
//! focus (`gtk_widget_has_focus` is true only while the widget is its
//! toplevel's focus widget and that toplevel holds the keyboard). If it never
//! does, the key is refused with a named error: there is no synthetic-key
//! fallback.

use std::time::Duration;

use gdkx11::{functions::x11_get_server_time, X11Window};
use gtk::prelude::{Cast, GtkWindowExt, WidgetExt};
use tauri::{Runtime, WebviewWindow};
use tokio::sync::oneshot;

use crate::server::response::WebDriverErrorResponse;

/// How long the window manager has to hand the presented window focus.
const FOCUS_WAIT: Duration = Duration::from_secs(2);

/// How often focus is read again while waiting.
const FOCUS_POLL: Duration = Duration::from_millis(25);

/// Present `window` and focus its webview until GTK says it holds keyboard
/// focus, or refuse once `FOCUS_WAIT` has passed.
pub(super) async fn hold_keyboard_focus<R: Runtime>(
    window: &WebviewWindow<R>,
) -> Result<(), WebDriverErrorResponse> {
    let deadline = tokio::time::Instant::now() + FOCUS_WAIT;
    loop {
        if focus_once(window).await? {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(WebDriverErrorResponse::element_not_interactable(
                "The selected GTK window did not take keyboard focus when presented",
            ));
        }
        tokio::time::sleep(FOCUS_POLL).await;
    }
}

/// Raise and activate `toplevel` as a user's click does. On X11 (XWayland
/// included) GTK 3's `present()` activates with time 0 (`GDK_CURRENT_TIME`,
/// gtk_window_present), an activation with no user time that a window
/// manager's focus-stealing prevention may refuse (EWMH `_NET_ACTIVE_WINDOW`:
/// the timestamp is the activating user action's); the X server's current
/// time stands for it (`gdk_x11_get_server_time`). A native Wayland window
/// keeps `present()`.
fn present(toplevel: &gtk::Window) {
    match toplevel
        .window()
        .and_then(|w| w.downcast::<X11Window>().ok())
    {
        Some(x11) => toplevel.present_with_time(x11_get_server_time(&x11)),
        None => toplevel.present(),
    }
}

/// Whether the webview holds keyboard focus now; if not, present its toplevel
/// and focus it, so a later read can find it focused. Runs on GTK's thread.
async fn focus_once<R: Runtime>(window: &WebviewWindow<R>) -> Result<bool, WebDriverErrorResponse> {
    let (tx, rx) = oneshot::channel();
    window
        .with_webview(move |webview| {
            let view = webview.inner();
            let focused = view.has_focus();
            if !focused {
                if let Some(toplevel) = view
                    .toplevel()
                    .and_then(|w| w.downcast::<gtk::Window>().ok())
                {
                    present(&toplevel);
                }
                view.grab_focus();
            }
            let _ = tx.send(focused);
        })
        .map_err(|error| WebDriverErrorResponse::unknown_error(&error.to_string()))?;
    rx.await
        .map_err(|_| WebDriverErrorResponse::unknown_error("Native focus channel closed"))
}
