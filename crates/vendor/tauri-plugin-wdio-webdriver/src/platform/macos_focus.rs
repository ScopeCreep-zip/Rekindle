//! Give the selected window keyboard focus before a trusted key reaches it,
//! as `linux_focus.rs` does on Linux.
//!
//! WebDriver's Switch To Window moves no native focus: with several windows
//! open, AppKit keeps the key window where the user (or the app) last put it,
//! and a trusted key (`macos_keys.rs`) goes to the key window's first
//! responder. Making the selected window key is synchronous in AppKit, but
//! WebKit tells the page so asynchronously: a key dispatched in the same
//! main-thread turn reaches a page whose `document.hasFocus()` is still false
//! (the 2026-12-12 Mac run lost every first Tab after a window switch). So
//! this makes the window key and its webview the first responder, then reads
//! focus back from the page itself and sends the key only once the page
//! holds it. If it never does, the key is refused with a named error: there
//! is no synthetic-key fallback.

use std::time::Duration;

use objc2_app_kit::NSView;
use objc2_web_kit::WKWebView;
use tauri::{Runtime, WebviewWindow};
use tokio::sync::oneshot;

use crate::platform::PlatformExecutor;
use crate::server::response::WebDriverErrorResponse;

/// How long the page has to report focus once its window is key.
const FOCUS_WAIT: Duration = Duration::from_secs(2);

/// How often the page's focus is read again while waiting.
const FOCUS_POLL: Duration = Duration::from_millis(25);

/// Where native focus stands for the selected webview.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Native {
    key: bool,
    responder: bool,
}

/// Make the selected window key and its webview the first responder, then
/// wait until the page reports `document.hasFocus()`.
pub(super) async fn hold_keyboard_focus<R: Runtime, E: PlatformExecutor<R> + ?Sized>(
    executor: &E,
    window: &WebviewWindow<R>,
) -> Result<(), WebDriverErrorResponse> {
    let mut native = take_focus(window).await?;
    let deadline = tokio::time::Instant::now() + FOCUS_WAIT;
    loop {
        if native.key && native.responder && page_has_focus(executor).await? {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(WebDriverErrorResponse::element_not_interactable(&format!(
                "The selected WKWebView did not take keyboard focus when its window was made key \
                 (window key: {}, webview first responder: {})",
                native.key, native.responder
            )));
        }
        tokio::time::sleep(FOCUS_POLL).await;
        native = take_focus(window).await?;
    }
}

/// On AppKit's thread: make the window key and the webview its first
/// responder when they are not, and read both back.
async fn take_focus<R: Runtime>(
    window: &WebviewWindow<R>,
) -> Result<Native, WebDriverErrorResponse> {
    let (tx, rx) = oneshot::channel();
    window
        .with_webview(move |webview| {
            if tx.is_closed() {
                return;
            }
            // SAFETY: this callback runs on AppKit's thread with the live WKWebView.
            let webview = unsafe { &*webview.inner().cast::<WKWebView>() };
            let _ = tx.send(focus(webview));
        })
        .map_err(|error| WebDriverErrorResponse::unknown_error(&error.to_string()))?;
    match tokio::time::timeout(FOCUS_WAIT, rx).await {
        Ok(Ok(native)) => Ok(native),
        Ok(Err(_)) => Err(WebDriverErrorResponse::unknown_error(
            "Native focus channel closed",
        )),
        Err(_) => Err(WebDriverErrorResponse::script_timeout()),
    }
}

fn focus(webview: &WKWebView) -> Native {
    let Some(window) = webview.window() else {
        return Native {
            key: false,
            responder: false,
        };
    };
    if !window.isKeyWindow() {
        window.makeKeyAndOrderFront(None);
    }
    let owns = |window: &objc2_app_kit::NSWindow| {
        window.firstResponder().is_some_and(|responder| {
            responder
                .downcast_ref::<NSView>()
                .is_some_and(|view| view.isDescendantOf(webview))
        })
    };
    if !owns(&window) {
        window.makeFirstResponder(Some(webview));
    }
    Native {
        key: window.isKeyWindow(),
        responder: owns(&window),
    }
}

/// The page's own answer: true once WebKit has told it its window is key.
async fn page_has_focus<R: Runtime, E: PlatformExecutor<R> + ?Sized>(
    executor: &E,
) -> Result<bool, WebDriverErrorResponse> {
    // `evaluate_js` answers `{"success": true, "value": <result>}`.
    let answer = executor.evaluate_js("document.hasFocus()").await?;
    match answer.get("value") {
        Some(serde_json::Value::Bool(focused)) => Ok(*focused),
        _ => Err(WebDriverErrorResponse::unknown_error(&format!(
            "document.hasFocus() answered {answer}"
        ))),
    }
}
