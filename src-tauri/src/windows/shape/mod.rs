//! Content delivery and allocation reconciliation for framed windows.

#[cfg(test)]
mod allocation_goldens;
mod geometry;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(any(target_os = "linux", test))]
mod logical;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(target_os = "linux"))]
mod native;
mod presentation;
mod sizing;
mod skin;
#[cfg(windows)]
mod win32_region;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use parking_lot::Mutex;
use rekindle_types::dto::skin::SkinWindow;
use rekindle_types::dto::skin_library::{SkinApplied, SkinApplyFailure};
use rekindle_types::dto::CommandError;
use tauri::{AppHandle, Manager, WebviewWindow, WindowEvent};
use tokio::sync::{oneshot, watch};

pub(crate) use presentation::{LayoutRequest, LayoutSnapshot};
use presentation::{Presentation, WebviewAllocation};

use crate::event_dispatch::WebviewEvent;
use crate::state::SharedState;
use rekindle_types::subscription_events::{SubscriptionEvent, SystemEvent};

pub use geometry::{ShapeRect, Silhouette};
pub(super) use skin::prepare;
#[cfg(test)]
pub(super) use skin::{decode, SkinFrameMap};
pub use skin::{frame_of_label, refresh};

/// The frames and the stylesheet obtained from the same Host content key.
struct Generation {
    serial: u64,
    frames: skin::SkinFrameMap,
    skin: Option<Arc<SkinApplied>>,
}

struct Shaped {
    frame: SkinWindow,
    validated: watch::Sender<Arc<Generation>>,
    presentation: Mutex<Presentation>,
    #[cfg(not(target_os = "linux"))]
    queued: AtomicBool,
    #[cfg(not(target_os = "linux"))]
    tasks: Arc<rekindle_lifecycle::SessionScope>,
    #[cfg(target_os = "macos")]
    current: Arc<Mutex<Option<Silhouette>>>,
    #[cfg(target_os = "macos")]
    ignoring: Arc<AtomicBool>,
    #[cfg(target_os = "macos")]
    cursor_wake: Arc<tokio::sync::Notify>,
}

enum Delivery {
    Pending,
    Ready(Arc<SkinApplied>),
    Failed(CommandError),
}

struct ShapeRegistry {
    windows: Mutex<HashMap<String, Arc<Shaped>>>,
    generation: Mutex<Arc<Generation>>,
    delivery: watch::Sender<Delivery>,
    requested: AtomicBool,
    fetch: AtomicU64,
}

impl Default for ShapeRegistry {
    fn default() -> Self {
        Self {
            windows: Mutex::default(),
            generation: Mutex::new(Arc::new(Generation {
                serial: 0,
                frames: skin::SkinFrameMap::new(),
                skin: None,
            })),
            delivery: watch::channel(Delivery::Pending).0,
            requested: AtomicBool::new(false),
            fetch: AtomicU64::new(0),
        }
    }
}

fn registry(app: &AppHandle) -> tauri::State<'_, ShapeRegistry> {
    if app.try_state::<ShapeRegistry>().is_none() {
        app.manage(ShapeRegistry::default());
    }
    app.state::<ShapeRegistry>()
}

fn desired(app: &AppHandle) -> Arc<Generation> {
    Arc::clone(&registry(app).generation.lock())
}

fn is_latest(app: &AppHandle, generation: &Generation) -> bool {
    registry(app).fetch.load(Ordering::SeqCst) == generation.serial
}

fn is_current(window: &WebviewWindow, shaped: &Arc<Shaped>) -> bool {
    registry(window.app_handle())
        .windows
        .lock()
        .get(window.label())
        .is_some_and(|live| Arc::ptr_eq(live, shaped))
}

pub(super) fn initial_size(app: &AppHandle, label: &str) -> Option<(f64, f64)> {
    let frame = frame_of_label(label)?;
    let generation = desired(app);
    let layout = is_latest(app, &generation)
        .then(|| generation.frames.get(&frame))
        .flatten()
        .map(|(layout, _, _)| layout);
    sizing::preferred(frame, layout)
}

/// The floor a window labelled `label` takes when it is built: its frame's
/// floor in the latest presentation (`SkinWindowFrame::floor_width`),
/// `None` before a skin is staged or for a window that wears no frame.
pub(super) fn initial_floor(app: &AppHandle, label: &str) -> Option<(u16, u16)> {
    let frame = frame_of_label(label)?;
    let generation = desired(app);
    is_latest(app, &generation)
        .then(|| generation.frames.get(&frame))
        .flatten()
        .map(|&(_, _, floor)| floor)
}

/// The floor of the framed window labelled `label` in the presentation it
/// wears: its skin's served floor for its frame, `None` for a window that
/// wears no frame or whose skin lays none for it.
pub(super) fn floor(app: &AppHandle, label: &str) -> Option<(u16, u16)> {
    let shaped = registry(app).windows.lock().get(label).cloned()?;
    let generation = shaped.validated.borrow();
    generation
        .frames
        .get(&shaped.frame)
        .map(|&(_, _, floor)| floor)
}

/// The window's inner size in logical px, `None` when it cannot be read.
pub(super) fn logical_size(window: &WebviewWindow) -> Option<(f64, f64)> {
    sizing::logical(window)
}

pub async fn validated_skin(window: &WebviewWindow) -> Result<SkinApplied, CommandError> {
    let delivery = registry(window.app_handle()).delivery.subscribe();
    wait_validated(delivery, super::skin_load::wait_open(window)).await
}

async fn wait_validated(
    mut delivery: watch::Receiver<Delivery>,
    opening: impl std::future::Future<Output = Result<Option<&'static str>, &'static str>>,
) -> Result<SkinApplied, CommandError> {
    let content = async {
        let delivery = delivery
            .wait_for(|delivery| !matches!(delivery, Delivery::Pending))
            .await
            .map_err(|_| CommandError::internal("The skin delivery was replaced"))?;
        match &*delivery {
            Delivery::Ready(skin) => Ok(skin.as_ref().clone()),
            Delivery::Failed(error) => Err(error.clone()),
            Delivery::Pending => unreachable!("wait_for returned a pending skin delivery"),
        }
    };
    // An already published skin or Host error is authoritative even if
    // the older document's reveal watchdog has also reported failure.
    tokio::select! {
        biased;
        result = tokio::time::timeout(super::skin_reveal::LOAD_LIMIT, content) => {
            result.map_err(|_| skin_load_timeout())?
        }
        result = opening => {
            match result {
                Err(message) => Err(CommandError::internal(message)),
                Ok(_) => Err(skin_load_timeout()),
            }
        }
    }
}

fn skin_load_timeout() -> CommandError {
    CommandError::Failed {
        code: 503,
        message: SkinApplyFailure::LOAD_TIMEOUT_MESSAGE.to_owned(),
        remediation: None,
    }
}

fn scoped(window: &WebviewWindow) -> Option<Arc<Shaped>> {
    registry(window.app_handle())
        .windows
        .lock()
        .get(window.label())
        .cloned()
}

/// Install input for the committed silhouette before AppKit makes it visible.
#[cfg(target_os = "macos")]
pub(super) fn prepare_cursor_for_reveal(window: &WebviewWindow) -> Result<(), String> {
    let shaped = scoped(window).ok_or_else(|| "missing window shape state".to_owned())?;
    let current = shaped.current.lock();
    match current.as_ref() {
        Some(shape) => macos::apply_now(window, shape, &shaped.ignoring),
        None => macos::set(window, &shaped.ignoring, false),
    }?;
    shaped.cursor_wake.notify_one();
    Ok(())
}

fn send(window: &WebviewWindow, event: &WebviewEvent) {
    if let (Some(state), Some(envelope)) = (
        window.app_handle().try_state::<SharedState>(),
        event.envelope(None),
    ) {
        state.event_router.deliver_to(envelope, window.label());
    }
}

fn region(
    window: &WebviewWindow,
    shaped: &Shaped,
    input: Option<(&Silhouette, WebviewAllocation)>,
) {
    #[cfg(target_os = "linux")]
    let result = linux::apply(window.label(), shaped, input);
    #[cfg(not(target_os = "linux"))]
    let result = native::apply(window, shaped, input.map(|(shape, _)| shape));
    if let Err(error) = result {
        tracing::warn!(%error, label = window.label(), "skin input region failed");
    }
}

fn reconcile(
    window: &WebviewWindow,
    shaped: &Shaped,
    state: &mut Presentation,
    generation: &Generation,
) {
    let Some(skin) = &generation.skin else { return };
    if state.reconcile(generation.serial, &skin.tokens_href, |allocation| {
        skin::authored_region(&generation.frames, shaped.frame, allocation)
    }) {
        region(window, shaped, None);
        if let Some(layout) = state.snapshot() {
            send(
                window,
                &WebviewEvent::SkinLayoutChanged {
                    window: window.label().to_owned(),
                    layout: layout.clone(),
                },
            );
        }
    }
}

fn update(window: &WebviewWindow, shaped: &Shaped, state: &mut Presentation) {
    #[cfg(target_os = "linux")]
    let allocation = linux::sample(window.label(), shaped, state);
    #[cfg(not(target_os = "linux"))]
    let allocation = native::sample(window);
    if state.allocation(allocation) {
        region(window, shaped, None);
    }
    reconcile(window, shaped, state, &shaped.validated.borrow());
}

fn sample_now(window: &WebviewWindow, shaped: &Arc<Shaped>) {
    if is_current(window, shaped) {
        update(window, shaped, &mut shaped.presentation.lock());
    }
}

pub(super) fn page_started(window: &WebviewWindow) {
    let Some(shaped) = scoped(window) else { return };
    on_main(window, &shaped, |window, shaped| {
        let mut state = shaped.presentation.lock();
        state.new_document();
        region(window, shaped, None);
        update(window, shaped, &mut state);
    });
}

pub(crate) async fn layout(
    window: &WebviewWindow,
    request: LayoutRequest,
) -> Option<LayoutSnapshot> {
    let shaped = scoped(window)?;
    let (reply, result) = oneshot::channel();
    on_main(window, &shaped, move |window, shaped| {
        let mut state = shaped.presentation.lock();
        update(window, shaped, &mut state);
        let changed = match &request {
            LayoutRequest::Observe { key, viewport }
            | LayoutRequest::Acknowledge { key, viewport } => state.observe(key, *viewport),
            LayoutRequest::Query => false,
        };
        if changed {
            reconcile(window, shaped, &mut state, &shaped.validated.borrow());
        } else if let Some(input) = state.acknowledged(&request) {
            region(window, shaped, Some(input));
        }
        let _ = reply.send(state.snapshot().cloned());
    });
    result.await.ok().flatten()
}

fn on_main(
    window: &WebviewWindow,
    shaped: &Arc<Shaped>,
    run: impl FnOnce(&WebviewWindow, &Arc<Shaped>) + Send + 'static,
) {
    let target = window.clone();
    let scoped = Arc::clone(shaped);
    if let Err(error) = window.run_on_main_thread(move || {
        if is_current(&target, &scoped) {
            run(&target, &scoped);
        }
    }) {
        tracing::warn!(%error, label = window.label(), "skin presentation turn failed");
    }
}

/// Attach before the first show. GTK owns the realized root and calls its
/// allocation handler. Other desktops schedule one native UI turn per burst.
pub fn attach(window: &WebviewWindow, frame: Option<SkinWindow>) {
    let Some(frame) = frame else { return };
    let generation = desired(window.app_handle());
    let mut presentation = Presentation::default();
    presentation.select(generation.serial);
    let scoped = Arc::new(Shaped {
        frame,
        validated: watch::channel(generation).0,
        presentation: Mutex::new(presentation),
        #[cfg(not(target_os = "linux"))]
        queued: AtomicBool::new(false),
        #[cfg(not(target_os = "linux"))]
        tasks: rekindle_lifecycle::SessionScope::new(
            "window shape",
            Arc::new(|task| tracing::error!(task, "window shape task panicked")),
        ),
        #[cfg(target_os = "macos")]
        current: Arc::new(Mutex::new(None)),
        #[cfg(target_os = "macos")]
        ignoring: Arc::new(AtomicBool::new(false)),
        #[cfg(target_os = "macos")]
        cursor_wake: Arc::new(tokio::sync::Notify::new()),
    });
    let app = window.app_handle();
    registry(app)
        .windows
        .lock()
        .insert(window.label().to_owned(), Arc::clone(&scoped));
    #[cfg(target_os = "macos")]
    macos::start(
        window.clone(),
        Arc::clone(&scoped.current),
        Arc::clone(&scoped.ignoring),
        Arc::clone(&scoped.cursor_wake),
        scoped.tasks.token(),
    );

    let target = window.clone();
    let watched = Arc::clone(&scoped);
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::Destroyed) {
            forget(&target, &watched);
        }
        #[cfg(not(target_os = "linux"))]
        if matches!(
            event,
            WindowEvent::Resized(_)
                | WindowEvent::ScaleFactorChanged { .. }
                | WindowEvent::Focused(_)
        ) {
            native::queue(&target, &watched);
        }
    });
    #[cfg(target_os = "linux")]
    linux::attach(window, &scoped);
    #[cfg(not(target_os = "linux"))]
    on_main(window, &scoped, sample_now);
    if !registry(app).requested.swap(true, Ordering::AcqRel) {
        refresh(app, None);
    }
}

fn forget(window: &WebviewWindow, shaped: &Arc<Shaped>) {
    let state = registry(window.app_handle());
    let mut windows = state.windows.lock();
    if windows
        .get(window.label())
        .is_some_and(|live| Arc::ptr_eq(live, shaped))
    {
        windows.remove(window.label());
    }
    #[cfg(not(target_os = "linux"))]
    shaped.tasks.token().cancel();
}

fn begin_fetch(app: &AppHandle) -> u64 {
    let state = registry(app);
    let _presentation = state.generation.lock();
    state.requested.store(true, Ordering::Release);
    let serial = state.fetch.fetch_add(1, Ordering::SeqCst) + 1;
    state.delivery.send_if_modified(|delivery| {
        let failed = matches!(delivery, Delivery::Failed(_));
        if failed {
            *delivery = Delivery::Pending;
        }
        failed
    });
    serial
}

fn publish_failure(app: &AppHandle, serial: u64, error: CommandError) {
    let state = registry(app);
    let _presentation = state.generation.lock();
    if state.fetch.load(Ordering::SeqCst) == serial {
        state.delivery.send_replace(Delivery::Failed(error));
    }
}

async fn set_frames(
    app: &AppHandle,
    serial: u64,
    frames: skin::SkinFrameMap,
    skin: SkinApplied,
) -> Result<(), CommandError> {
    let handle = app.clone();
    let (reply, result) = oneshot::channel();
    app.run_on_main_thread(move || {
        let state = registry(&handle);
        let skin = Arc::new(skin);
        let generation = Arc::new(Generation {
            serial,
            frames,
            skin: Some(Arc::clone(&skin)),
        });
        let switched = {
            let mut selected = state.generation.lock();
            if !is_latest(&handle, &generation) {
                let _ = reply.send(Err(CommandError::internal(
                    "Host skin presentation was superseded during fetch",
                )));
                return;
            }
            let switched = selected
                .skin
                .as_ref()
                .is_some_and(|previous| previous.tokens_href != skin.tokens_href);
            *selected = Arc::clone(&generation);
            switched
        };
        let windows = state.windows.lock().clone();
        for (label, shaped) in &windows {
            let Some(window) = handle.get_webview_window(label) else {
                continue;
            };
            if !is_current(&window, shaped) || !shaped.presentation.lock().select(serial) {
                continue;
            }
            region(&window, shaped, None);
            if let Some((layout, _, floor)) = generation.frames.get(&shaped.frame) {
                // The skin's floor first, so a switch's size request is
                // never held to the previous skin's.
                super::floor::hold(&window, *floor);
                if switched {
                    if let Some(size) = sizing::preferred(shaped.frame, Some(layout)) {
                        sizing::apply_switch(&window, shaped, size);
                    }
                }
            }
            super::skin_load::delivered(&window, &skin);
            shaped.validated.send_replace(Arc::clone(&generation));
            send(
                &window,
                &WebviewEvent::Subscription(SubscriptionEvent::System(SystemEvent::SkinChanged {
                    skin: skin.as_ref().clone(),
                })),
            );
        }
        {
            let _presentation = state.generation.lock();
            if is_latest(&handle, &generation) {
                state.delivery.send_replace(Delivery::Ready(skin));
            }
        }
        for (label, shaped) in windows {
            if let Some(window) = handle.get_webview_window(&label) {
                sample_now(&window, &shaped);
            }
        }
        let _ = reply.send(Ok(()));
    })
    .map_err(|error| CommandError::internal(error.to_string()))?;
    result
        .await
        .map_err(|error| CommandError::internal(error.to_string()))?
}

#[cfg(test)]
#[path = "delivery_tests.rs"]
mod delivery_tests;
