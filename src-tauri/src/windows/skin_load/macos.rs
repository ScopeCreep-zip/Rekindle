//! AppKit must order the window in before WebKit can reliably finish its
//! first document. Keep it transparent and click-through until skin commit.

use objc2::{msg_send, runtime::AnyObject};
use tauri::WebviewWindow;

pub(super) fn stage(window: &WebviewWindow) -> tauri::Result<()> {
    let native = window.ns_window()?.cast::<AnyObject>();
    // SAFETY: Tauri provides the live NSWindow. The reveal controller calls
    // this on the AppKit main thread while it owns the window handle.
    unsafe {
        let _: () = msg_send![native, setAlphaValue: 0.0_f64];
        let _: () = msg_send![native, setIgnoresMouseEvents: true];
        let _: () = msg_send![native, orderFrontRegardless];
    }
    Ok(())
}

pub(super) fn expose(window: &WebviewWindow) -> Result<(), String> {
    let native = window
        .ns_window()
        .map_err(|error| error.to_string())?
        .cast::<AnyObject>();
    expose_after_input(
        || super::super::shape::prepare_cursor_for_reveal(window),
        || {
            // SAFETY: the reveal controller owns this live NSWindow on the main thread.
            unsafe {
                let _: () = msg_send![native, setAlphaValue: 1.0_f64];
            }
        },
    )
}

fn expose_after_input(
    prepare: impl FnOnce() -> Result<(), String>,
    expose: impl FnOnce(),
) -> Result<(), String> {
    prepare()?;
    expose();
    Ok(())
}

#[cfg(test)]
#[path = "macos_tests.rs"]
mod tests;
