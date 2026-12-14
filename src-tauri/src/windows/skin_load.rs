//! Native ownership of the skin-load deadline and the window it reveals.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;
use std::time::Instant;

use parking_lot::Mutex;
use rekindle_ipc::protocol::IpcRequest;
use rekindle_lifecycle::SessionScope;
use rekindle_types::dto::skin_library::{SkinApplied, SkinApplyFailure};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, WebviewWindow, WindowEvent};
#[cfg(not(target_os = "linux"))]
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
use tokio_util::sync::CancellationToken;

use super::skin_reveal::{Show, SkinRevealEffect};
use crate::state::SharedState;

#[cfg(target_os = "linux")]
use self::allocation::set_allocation_staged;

#[cfg(any(target_os = "linux", test))]
mod allocation;
mod state;

use self::state::{Apply, Opening, State};

struct Load {
    state: Mutex<State>,
    tasks: Arc<SessionScope>,
}

impl Load {
    fn new() -> Self {
        Self {
            state: Mutex::default(),
            tasks: SessionScope::new(
                "skin window load",
                Arc::new(|task| tracing::error!(task, "skin window task panicked")),
            ),
        }
    }

    fn spawn(&self, name: &'static str, task: impl Future<Output = ()> + Send + 'static) {
        super::spawn_window_task(&self.tasks, name, task);
    }
}

#[derive(Default)]
struct Loads(Mutex<HashMap<String, Arc<Load>>>);

fn registry(app: &AppHandle) -> tauri::State<'_, Loads> {
    if app.try_state::<Loads>().is_none() {
        app.manage(Loads::default());
    }
    app.state::<Loads>()
}

fn load(window: &WebviewWindow) -> Arc<Load> {
    Arc::clone(
        registry(window.app_handle())
            .0
            .lock()
            .entry(window.label().to_owned())
            .or_insert_with(|| Arc::new(Load::new())),
    )
}

fn forget(window: &WebviewWindow, load: &Arc<Load>) {
    let registry = registry(window.app_handle());
    let mut windows = registry.0.lock();
    if windows
        .get(window.label())
        .is_some_and(|live| Arc::ptr_eq(live, load))
    {
        windows.remove(window.label());
    }
    load.state.lock().apply = None;
    load.tasks.token().cancel();
}

fn current(window: &WebviewWindow, load: &Arc<Load>) -> bool {
    registry(window.app_handle())
        .0
        .lock()
        .get(window.label())
        .is_some_and(|live| Arc::ptr_eq(live, load))
}

pub(super) fn prepare(window: &WebviewWindow) {
    let load = load(window);
    let target = window.clone();
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::Destroyed) {
            forget(&target, &load);
        }
    });
}

pub(super) fn framed(window: &WebviewWindow) -> bool {
    super::frame_of_label(window.label()).is_some()
}

/// The previous document's commit and applies cannot survive a reload.
pub(super) fn page_started(window: &WebviewWindow) {
    let load = load(window);
    let mut state = load.state.lock();
    if state.gate.failed() {
        // The error window stays in its terminal state until the user closes it.
        return;
    }
    state.new_document();
    drop(state);
    if framed(window) {
        let visible = window.is_visible().unwrap_or(false);
        let minimized = window.is_minimized().unwrap_or(false);
        if let Some(show) = Show::for_document(visible, minimized) {
            request(window, show);
        }
    }
}

pub(super) fn request(window: &WebviewWindow, show: Show) {
    let load = load(window);
    if let Some(end) = load.state.lock().gate.request(Instant::now(), show) {
        let target = window.clone();
        let pending = Arc::downgrade(&load);
        let stop = load.tasks.token();
        load.spawn("wait for skin window deadline", async move {
            tokio::select! {
                () = stop.cancelled() => {}
                () = tokio::time::sleep_until(end.into()) => {
                    if let Some(load) = pending.upgrade() {
                        enqueue(&target, &load);
                    }
                }
            }
        });
    }
    enqueue(window, &load);
}

fn enqueue(window: &WebviewWindow, load: &Arc<Load>) {
    let window = window.clone();
    let live = Arc::clone(load);
    // Tauri executes run_on_main_thread inline on the UI thread. Post a
    // fresh turn so GTK can finish its allocation callback before showing.
    load.spawn("queue skin reveal", async move {
        let target = window.clone();
        log_window(
            window.run_on_main_thread(move || {
                if current(&target, &live) {
                    update(&target, &live);
                }
            }),
            &window,
            "queue skin reveal",
        );
    });
}

fn update(window: &WebviewWindow, load: &Arc<Load>) {
    let mut state = load.state.lock();
    #[cfg(target_os = "linux")]
    let stage = state
        .gate
        .pending_show()
        .filter(|_| !state.staged && hidden(window));
    let effect = state.gate.poll(Instant::now());
    if effect == SkinRevealEffect::Wait {
        #[cfg(target_os = "linux")]
        if let Some(show) = stage {
            state.staged = true;
            drop(state);
            if !prepare_allocation(window, show) {
                load.state.lock().staged = false;
            }
        }
        return;
    }

    let staged = std::mem::take(&mut state.staged);
    let report = match effect {
        SkinRevealEffect::Skinned(_) => {
            state.opening.send_replace(Opening::Skinned);
            None
        }
        SkinRevealEffect::RevealAndReportTimeout(_) => {
            state.opening.send_replace(Opening::Failed);
            let skin = state.apply.take().map(|apply| apply.skin.clone());
            // The live apply may already have reported the same timeout.
            state.timed_out.is_none().then_some(skin)
        }
        SkinRevealEffect::Wait | SkinRevealEffect::Failed(_) => None,
    };
    drop(state);
    match effect {
        SkinRevealEffect::Wait => unreachable!(),
        SkinRevealEffect::Skinned(show) | SkinRevealEffect::Failed(show) => {
            expose(window, show, staged);
        }
        SkinRevealEffect::RevealAndReportTimeout(show) => {
            expose(window, show, staged);
            if let Some(skin) = report {
                report_timeout(window, load, skin);
            }
            // The in-place error goes to the document. Opening a native
            // modal for a background reload can steal focus even without a reveal.
            if matches!(show, Show::First | Show::Raise) {
                show_timeout_dialog(window, load);
            }
        }
    }
}

// rfd's GTK message dialog does not use its raw parent handle. Use the
// already mapped GTK toplevel so Wayland can place the dialog over it.
#[cfg(target_os = "linux")]
fn show_timeout_dialog(window: &WebviewWindow, load: &Arc<Load>) {
    use std::cell::Cell;
    use std::rc::Rc;

    use gtk::glib;
    use gtk::prelude::{DialogExt, WidgetExt};

    let parent = match window.gtk_window() {
        Ok(parent) => parent,
        Err(error) => {
            tracing::warn!(%error, label = crate::windows::diagnostic_label(window.label()), "skin error dialog parent unavailable");
            return;
        }
    };
    let dialog = gtk::MessageDialog::builder()
        .transient_for(&parent)
        .destroy_with_parent(true)
        .modal(true)
        .title("Skin load failed")
        .message_type(gtk::MessageType::Error)
        .text(SkinApplyFailure::LOAD_TIMEOUT_MESSAGE)
        .build();
    dialog.add_button("Close window", gtk::ResponseType::Close);
    dialog.set_default_response(gtk::ResponseType::Close);
    let destroyed = Rc::new(Cell::new(false));
    let closed = Rc::clone(&destroyed);
    dialog.connect_destroy(move |_| closed.set(true));
    let target = Rc::new(window.clone());
    let pending = Arc::downgrade(load);
    dialog.connect_response(move |dialog, _| {
        WidgetExt::hide(dialog);
        let target = Rc::clone(&target);
        let pending = pending.clone();
        let destroyed = Rc::clone(&destroyed);
        glib::idle_add_local_once(move || {
            if !destroyed.get()
                && pending
                    .upgrade()
                    .is_some_and(|load| current(&target, &load))
            {
                log_window(target.destroy(), &target, "close failed skin window");
            }
        });
    });
    dialog.show_all();
}

#[cfg(not(target_os = "linux"))]
fn show_timeout_dialog(window: &WebviewWindow, _: &Load) {
    let target = window.clone();
    window
        .dialog()
        .message(SkinApplyFailure::LOAD_TIMEOUT_MESSAGE)
        .title("Skin load failed")
        .kind(MessageDialogKind::Error)
        .parent(window)
        .buttons(MessageDialogButtons::OkCustom("Close window".to_owned()))
        .show(move |_| log_window(target.destroy(), &target, "close failed skin window"));
}

pub(crate) fn is_revealed(window: &WebviewWindow) -> bool {
    let staged = registry(window.app_handle())
        .0
        .lock()
        .get(window.label())
        .is_some_and(|load| load.state.lock().staged);
    !staged && window.is_visible().unwrap_or(false)
}

#[cfg(target_os = "linux")]
fn hidden(window: &WebviewWindow) -> bool {
    !window.is_visible().unwrap_or(false) || window.is_minimized().unwrap_or(false)
}

/// GTK needs a mapped toplevel for allocation. A first show uses the normal
/// map-time focus policy while opacity is zero. GTK must be able to select
/// the webview at map time, which requires a sensitive widget.
///
/// Keep the taskbar hint at its default throughout staging. GTK puts the X11
/// hint in the initial window state, but changing it once mapped requires an
/// EWMH client message that Smithay's XWM can ignore. Native GTK Wayland has
/// no taskbar hint. A taskbar may list the window during allocation.
#[cfg(target_os = "linux")]
fn prepare_allocation(window: &WebviewWindow, show: Show) -> bool {
    use gtk::prelude::WidgetExt;

    match window.gtk_window() {
        Ok(widget) => {
            set_allocation_staged(&widget, true, show);
            tracing::debug!(
                label = super::reveal::label(window.label()),
                ?show,
                activation = "none",
                "map transparent GTK window for allocation"
            );
            widget.show_all();
            if show == Show::Raise {
                log_window(
                    window.unminimize(),
                    window,
                    "restore GTK window for allocation",
                );
            }
            true
        }
        Err(error) => {
            tracing::warn!(%error, label = super::reveal::label(window.label()), "GTK window unavailable");
            false
        }
    }
}

fn expose(window: &WebviewWindow, show: Show, staged: bool) {
    #[cfg(target_os = "linux")]
    if staged {
        if let Ok(widget) = window.gtk_window() {
            set_allocation_staged(&widget, false, show);
        }
    }
    super::reveal::show_skinned(window, show, staged);
}

fn log_window(result: tauri::Result<()>, window: &WebviewWindow, action: &str) {
    if let Err(error) = result {
        tracing::warn!(%error, window = crate::windows::diagnostic_label(window.label()), action, "skin window operation failed");
    }
}

fn report_timeout(window: &WebviewWindow, load: &Load, skin: Option<String>) {
    let Some(state) = window
        .app_handle()
        .try_state::<SharedState>()
        .map(|s| Arc::clone(&s))
    else {
        return;
    };
    let window = window.label().to_owned();
    load.spawn("report skin load timeout", async move {
        let request = IpcRequest::SkinApplyFailed {
            window,
            skin,
            cause: SkinApplyFailure::load_timeout(),
        };
        // The native dialog shows the same words (`LOAD_TIMEOUT_MESSAGE`).
        if let Err(error) = crate::host_call::call::<String>(&state, request).await {
            tracing::warn!(?error, "skin load timeout could not be reported");
        }
    });
}

/// The document observes the same deadline which releases its native window:
/// this resolves when this document's reveal gate fails (its deadline expired),
/// with the failure's message, and never for a skinned reveal.
pub(crate) async fn wait_open(
    window: &WebviewWindow,
) -> Result<Option<&'static str>, &'static str> {
    if !framed(window) {
        return Ok(None);
    }
    let mut opening = load(window).state.lock().opening.subscribe();
    let status = opening
        .wait_for(|status| matches!(status, Opening::Failed))
        .await
        .map_err(|_| "The skin load document was replaced")?;
    Ok(matches!(*status, Opening::Failed).then_some(SkinApplyFailure::LOAD_TIMEOUT_MESSAGE))
}

/// Start the watchdog when validated content is delivered.
pub(crate) fn delivered(window: &WebviewWindow, skin: &SkinApplied) {
    let Some(load) = registry(window.app_handle())
        .0
        .lock()
        .get(window.label())
        .cloned()
    else {
        return;
    };
    let mut state = load.state.lock();
    // The snapshot or a replay can already have started or committed this
    // sheet. A duplicate live event may be dropped by the document's cursor.
    if state.expects_delivery(&skin.id, &skin.tokens_href) {
        let (end, stop) = state.deliver(skin.id.clone(), skin.tokens_href.clone(), Instant::now());
        watch_apply(window, &load, end, stop);
    }
}

/// Claim the delivered switch. A document's initial snapshot also needs a
/// deadline when there is no live delivery for it.
pub(crate) fn start_apply(
    window: &WebviewWindow,
    serial: u32,
    skin: &str,
    href: &str,
    expired: Channel<&'static str>,
) -> Option<String> {
    let load = load(window);
    let mut state = load.state.lock();
    let now = Instant::now();
    if let Some((end, stop)) = state.claim(serial, skin, href, framed(window), now) {
        watch_apply(window, &load, end, stop);
    }
    let attempt = state.begin_apply(serial, skin, href, expired, now);
    let label = crate::windows::diagnostic_label(window.label());
    tracing::debug!(label, serial, ?attempt, "start_skin_apply");
    attempt
}

fn watch_apply(window: &WebviewWindow, load: &Arc<Load>, end: Instant, stop: CancellationToken) {
    let target = window.clone();
    let active = Arc::clone(load);
    load.spawn("wait for skin apply deadline", async move {
        tokio::select! {
            () = stop.cancelled() => {}
            () = tokio::time::sleep_until(end.into()) => {
                let Some(apply) = expired_apply(&active, &stop) else { return };
                if let Some((_, expired)) = &apply.started {
                    let _ = expired.send(SkinApplyFailure::LOAD_TIMEOUT_MESSAGE);
                }
                report_timeout(&target, &active, Some(apply.skin.clone()));
            }
        }
    });
}

fn expired_apply(load: &Load, stop: &CancellationToken) -> Option<Apply> {
    let mut state = load.state.lock();
    if stop.is_cancelled() || state.gate.failed() {
        return None;
    }
    state.expire_apply(Instant::now())
}

pub(crate) fn finish_apply(window: &WebviewWindow, attempt_id: &str, href: Option<String>) {
    let load = load(window);
    let committed = load
        .state
        .lock()
        .finish_apply(attempt_id, href, Instant::now());
    let label = crate::windows::diagnostic_label(window.label());
    let attempt = attempt_id.parse::<u64>().ok();
    tracing::debug!(label, ?attempt, committed, "finish_skin_apply");
    if committed && framed(window) {
        enqueue(window, &load);
    }
}

#[cfg(test)]
#[path = "skin_load_tests.rs"]
mod tests;
