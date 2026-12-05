//! Main-thread counters from the real WebView (WebDriver-test builds only):
//! once a second, how many ResizeObserver, MutationObserver and animation
//! frame callbacks ran, the busiest code locations that set them up, focus
//! and scroll events, and long tasks where WebKit reports them. Linux has
//! no native stacks for a spinning WebKitWebProcess (ptrace_scope=1), so
//! this line names the path instead. Polled from Rust, so a wedged webview
//! still yields a line ("still pending") without queuing more probes. The
//! sample holds counts and script locations only, never page content.

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::Duration;

use serde::Deserialize;
use tauri::{WebviewWindow, WindowEvent};

use crate::window_labels::WindowKind;

/// Installed before any page script, so every observer is counted.
pub(crate) const SCRIPT: &str = include_str!("observer_diagnostics.js");

/// One second of the page's counters (`__rekindleObserverSample`).
#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct Sample {
    resize: u32,
    mutation: u32,
    frames: u32,
    focus: u32,
    scroll: u32,
    /// `None` where the WebView has no `longtask` entries.
    long_tasks: Option<u32>,
    /// The busiest callback sites: "kind dir/file:line xN".
    sites: Vec<String>,
}

/// The page's answer, or `None` before the script ran (a page without it).
fn parse(reply: &str) -> Option<Sample> {
    serde_json::from_str::<Option<Sample>>(reply).ok().flatten()
}

/// Log `window`'s counters each second until it is destroyed. Owned by the
/// window, not a session (`check-bare-spawn`).
pub(crate) fn monitor(window: &WebviewWindow, kind: WindowKind) {
    let alive = Arc::new(AtomicBool::new(true));
    let on_event = Arc::clone(&alive);
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::Destroyed) {
            on_event.store(false, Ordering::Relaxed);
        }
    });
    let window = window.clone();
    tauri::async_runtime::spawn(async move {
        let pending = Arc::new(AtomicBool::new(false));
        let mut ticker = tokio::time::interval(Duration::from_secs(1));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        while alive.load(Ordering::Relaxed) {
            ticker.tick().await;
            if !alive.load(Ordering::Relaxed) {
                break;
            }
            if pending.swap(true, Ordering::Relaxed) {
                tracing::info!(?kind, "webdriver webview observer sample still pending");
                continue;
            }
            let completion = Arc::clone(&pending);
            let sent = window.eval_with_callback(
                "window.__rekindleObserverSample?.() ?? null",
                move |reply| {
                    if let Some(s) = parse(&reply) {
                        tracing::info!(
                            ?kind,
                            resize = s.resize,
                            mutation = s.mutation,
                            frames = s.frames,
                            focus = s.focus,
                            scroll = s.scroll,
                            long_tasks = ?s.long_tasks,
                            sites = ?s.sites,
                            "webdriver webview observer sample"
                        );
                    }
                    completion.store(false, Ordering::Relaxed);
                },
            );
            if sent.is_err() {
                pending.store(false, Ordering::Relaxed);
            }
        }
    });
}

#[cfg(test)]
#[path = "observer_diagnostics_tests.rs"]
mod tests;
