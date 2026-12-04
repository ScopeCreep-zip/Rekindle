//! Every window kind's minimum, held natively against any resize.
//!
//! The builder sets each kind's minimum as the window's min-size hint, which
//! GTK applies to a programmatic resize as well as a user's. AppKit's
//! `contentMinSize` stops only a user's drag (`setContentSize:` and
//! `setFrame:` go below it), and on X11 the Linux skc48t run laid a buddy
//! list 233 x 320 under WebDriver's Set Window Rect (T38). So a window that
//! reports a size below its kind's minimum is sized back up to it here,
//! whoever asked for the smaller size.

use tauri::{LogicalSize, Manager, Runtime, Window, WindowEvent};

use crate::window_labels::WindowKind;

/// The size a window of minimum `floor` must take when it reports
/// `reported` (logical px): `None` when it already holds at least `floor`
/// on both axes, else `reported` raised to `floor` on each short axis.
/// A zero extent is a minimized window (Windows reports 0 x 0), never a
/// size to correct.
#[must_use]
pub(crate) fn clamped(floor: (u16, u16), reported: (f64, f64)) -> Option<(f64, f64)> {
    if reported.0 <= 0.0 || reported.1 <= 0.0 {
        return None;
    }
    // A fractional scale rounds a logical extent to within half a pixel.
    let short = |got: f64, min: u16| got + 0.5 < f64::from(min);
    let (w, h) = (short(reported.0, floor.0), short(reported.1, floor.1));
    (w || h).then(|| {
        (
            if w { f64::from(floor.0) } else { reported.0 },
            if h { f64::from(floor.1) } else { reported.1 },
        )
    })
}

/// The minimum of the window labelled `label`, by its kind.
fn floor_of(label: &str) -> Option<(u16, u16)> {
    WindowKind::of_label(label).map(|kind| super::size(kind).min)
}

/// The Tauri window event hook: a window resized below its kind's minimum
/// is sized back up to it.
pub fn on_window_event<R: Runtime>(window: &Window<R>, event: &WindowEvent) {
    let WindowEvent::Resized(physical) = event else {
        return;
    };
    let Some(floor) = floor_of(window.label()) else {
        return;
    };
    if matches!(window.is_minimized(), Ok(true)) {
        return;
    }
    let Ok(scale) = window.scale_factor() else {
        return;
    };
    let reported = physical.to_logical::<f64>(scale);
    let Some((width, height)) = clamped(floor, (reported.width, reported.height)) else {
        return;
    };
    tracing::info!(
        window = window.label(),
        reported = ?(reported.width, reported.height),
        width,
        height,
        "window resized below its minimum; sized back up to it"
    );
    if let Some(webview) = window.app_handle().get_webview_window(window.label()) {
        if let Err(error) = webview.set_size(LogicalSize::new(width, height)) {
            tracing::warn!(window = window.label(), %error, "window not sized up to its minimum");
        }
    }
}

#[cfg(test)]
#[path = "floor_tests.rs"]
mod tests;
