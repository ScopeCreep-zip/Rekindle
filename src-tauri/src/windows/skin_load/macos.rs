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

pub(super) fn expose(window: &WebviewWindow) -> tauri::Result<()> {
    let native = window.ns_window()?.cast::<AnyObject>();
    // SAFETY: same NSWindow lifetime and main-thread guarantee as stage.
    unsafe {
        let _: () = msg_send![native, setAlphaValue: 1.0_f64];
        let _: () = msg_send![native, setIgnoresMouseEvents: false];
    }
    super::super::shape::reset_cursor_tracking(window);
    Ok(())
}
