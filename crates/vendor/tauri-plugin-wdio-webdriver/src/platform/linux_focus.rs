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
//! fallback. The refusal names where focus stopped, read from GTK: whether
//! the toplevel is the window manager's active window (`is_active`, set from
//! `_NET_WM_STATE_FOCUSED` / FocusIn), whether it holds the keyboard
//! (`has_toplevel_focus`), and whether the webview is its focus widget
//! (`is_focus`). Under cosmic-comp's XWayland (Smithay's XWM) a client's
//! `_NET_ACTIVE_WINDOW` request is honoured with no timestamp check
//! (cosmic-comp `xwayland.rs` `active_window_request` → `activate_surface`),
//! and X input focus moves only when the compositor's keyboard focus target
//! changes (Smithay `X11Surface::enter`: `SetInputFocus` + `WM_TAKE_FOCUS`).
//!
//! A window the app has not revealed yet is not presented: until its first
//! skin is shown the desktop holds a new window mapped for its allocation,
//! transparent, insensitive and refusing focus (`skin_load.rs`
//! `prepare_allocation`: `WM_HINTS input = False` on X11), so a user cannot
//! type into it, and its page can be ready before then. The key waits for
//! the reveal (`expose`), which the app makes within its skin load limit.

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

/// How long the app may hold a new window unrevealed: longer than the
/// desktop's skin load limit (`LOAD_LIMIT`, 10 s, src-tauri
/// `windows/skin_reveal.rs`), past which it reveals every window.
const REVEAL_WAIT: Duration = Duration::from_secs(12);

/// Wait until the app reveals `window` (refused after `REVEAL_WAIT`), then
/// present it and focus its webview until GTK says it holds keyboard focus,
/// or refuse once `FOCUS_WAIT` has passed, naming GTK's focus state.
pub(super) async fn hold_keyboard_focus<R: Runtime>(
    window: &WebviewWindow<R>,
) -> Result<(), WebDriverErrorResponse> {
    let reveal = tokio::time::Instant::now() + REVEAL_WAIT;
    while !read_focus(window, false).await?.revealed {
        if tokio::time::Instant::now() >= reveal {
            return Err(WebDriverErrorResponse::element_not_interactable(
                "The selected GTK window was never revealed: the app still holds it mapped \
                 for its allocation, transparent and refusing focus",
            ));
        }
        tokio::time::sleep(FOCUS_POLL).await;
    }
    let deadline = tokio::time::Instant::now() + FOCUS_WAIT;
    loop {
        let seen = read_focus(window, true).await?;
        if seen.focused {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(WebDriverErrorResponse::element_not_interactable(&format!(
                "The selected GTK window did not take keyboard focus when presented \
                 (toplevel active: {}, toplevel holds the keyboard: {}, webview is its focus widget: {})",
                seen.active, seen.toplevel_focus, seen.focus_widget
            )));
        }
        tokio::time::sleep(FOCUS_POLL).await;
    }
}

/// GTK's focus state for the selected window, read on GTK's thread.
struct Seen {
    /// The app has revealed the toplevel: it accepts focus and input
    /// (`gtk_window_get_accept_focus`, `gtk_widget_is_sensitive`).
    revealed: bool,
    /// The webview holds keyboard focus (`gtk_widget_has_focus`).
    focused: bool,
    /// The toplevel is the window manager's active window (`gtk_window_is_active`).
    active: bool,
    /// The toplevel holds the keyboard (`gtk_window_has_toplevel_focus`).
    toplevel_focus: bool,
    /// The webview is its toplevel's focus widget (`gtk_widget_is_focus`).
    focus_widget: bool,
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

/// GTK's focus state now; with `act`, a revealed toplevel whose webview
/// lacks keyboard focus is presented and the webview focused, so a later
/// read can find it focused. Runs on GTK's thread.
async fn read_focus<R: Runtime>(
    window: &WebviewWindow<R>,
    act: bool,
) -> Result<Seen, WebDriverErrorResponse> {
    let (tx, rx) = oneshot::channel();
    window
        .with_webview(move |webview| {
            let view = webview.inner();
            let toplevel = view
                .toplevel()
                .and_then(|w| w.downcast::<gtk::Window>().ok());
            let seen = Seen {
                revealed: toplevel
                    .as_ref()
                    .is_some_and(|t| t.accepts_focus() && t.is_sensitive()),
                focused: view.has_focus(),
                active: toplevel.as_ref().is_some_and(gtk::Window::is_active),
                toplevel_focus: toplevel
                    .as_ref()
                    .is_some_and(gtk::Window::has_toplevel_focus),
                focus_widget: view.is_focus(),
            };
            if act && seen.revealed && !seen.focused {
                if let Some(toplevel) = &toplevel {
                    present(toplevel);
                }
                view.grab_focus();
            }
            let _ = tx.send(seen);
        })
        .map_err(|error| WebDriverErrorResponse::unknown_error(&error.to_string()))?;
    rx.await
        .map_err(|_| WebDriverErrorResponse::unknown_error("Native focus channel closed"))
}
