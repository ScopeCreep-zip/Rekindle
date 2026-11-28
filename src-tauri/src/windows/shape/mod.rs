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
use rekindle_types::dto::skin_library::SkinApplied;
use tauri::{AppHandle, Manager, WebviewWindow, WindowEvent};
use tokio::sync::{oneshot, watch};

use presentation::{Allocation, Presentation};
pub(crate) use presentation::{LayoutRequest, LayoutSnapshot};

use crate::event_dispatch::WebviewEvent;
use crate::state::SharedState;
use rekindle_types::subscription_events::{SubscriptionEvent, SystemEvent};

pub use geometry::{ShapeRect, Silhouette};
pub(super) use skin::prepare;
pub use skin::{frame_of, frame_of_label, refresh};

/// The frames and the stylesheet obtained from the same Host content key.
struct Generation {
    serial: u64,
    frames: skin::SkinFrameMap,
    skin: Option<SkinApplied>,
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
}

struct ShapeRegistry {
    windows: Mutex<HashMap<String, Arc<Shaped>>>,
    generation: Mutex<Arc<Generation>>,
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
        .map(|(layout, _)| layout);
    Some(sizing::preferred(frame, layout))
}

pub async fn validated_skin(window: &WebviewWindow) -> Option<SkinApplied> {
    let scoped = scoped(window)?;
    let mut generation = scoped.validated.subscribe();
    let wait = tokio::time::timeout(
        super::skin_reveal::LOAD_LIMIT,
        generation.wait_for(|generation| generation.skin.is_some()),
    );
    let generation = tokio::select! {
        result = wait => result.ok()?.ok()?,
        _ = super::skin_load::wait_open(window) => return None,
    };
    generation.skin.clone()
}

fn scoped(window: &WebviewWindow) -> Option<Arc<Shaped>> {
    registry(window.app_handle())
        .windows
        .lock()
        .get(window.label())
        .cloned()
}

fn send(window: &WebviewWindow, event: &WebviewEvent) {
    if let (Some(state), Some(envelope)) = (
        window.app_handle().try_state::<SharedState>(),
        event.envelope(None),
    ) {
        state.event_router.deliver_to(envelope, window.label());
    }
}

fn region(window: &WebviewWindow, shaped: &Shaped, input: Option<(&Silhouette, Allocation)>) {
    #[cfg(target_os = "linux")]
    let result = linux::apply(window, input);
    #[cfg(not(target_os = "linux"))]
    let result = native::apply(window, shaped, input.map(|(shape, _)| shape));
    #[cfg(target_os = "linux")]
    let _ = shaped;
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

fn sample(window: &WebviewWindow) -> Option<Allocation> {
    #[cfg(target_os = "linux")]
    {
        linux::sample(window)
    }
    #[cfg(not(target_os = "linux"))]
    native::sample(window)
}

fn update(
    window: &WebviewWindow,
    shaped: &Shaped,
    state: &mut Presentation,
    allocation: Option<Allocation>,
) {
    if state.allocation(allocation) {
        region(window, shaped, None);
    }
    reconcile(window, shaped, state, &shaped.validated.borrow());
}

fn sample_now(window: &WebviewWindow, shaped: &Arc<Shaped>) {
    if is_current(window, shaped) {
        update(
            window,
            shaped,
            &mut shaped.presentation.lock(),
            sample(window),
        );
    }
}

pub(super) fn page_started(window: &WebviewWindow) {
    let Some(shaped) = scoped(window) else { return };
    on_main(window, &shaped, |window, shaped| {
        let mut state = shaped.presentation.lock();
        state.new_document();
        region(window, shaped, None);
        update(window, shaped, &mut state, sample(window));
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
        update(window, shaped, &mut state, sample(window));
        let acknowledge = matches!(request, LayoutRequest::Acknowledge { .. });
        match request {
            LayoutRequest::Observe { key, viewport }
            | LayoutRequest::Acknowledge { key, viewport } => {
                if state.observe(&key, viewport) {
                    reconcile(window, shaped, &mut state, &shaped.validated.borrow());
                } else if acknowledge {
                    if let Some(input) = state.acknowledged(&key, viewport) {
                        region(window, shaped, Some(input));
                    }
                }
            }
            LayoutRequest::Query => {}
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
    state.fetch.fetch_add(1, Ordering::SeqCst) + 1
}

async fn set_frames(
    app: &AppHandle,
    serial: u64,
    frames: skin::SkinFrameMap,
    skin: SkinApplied,
) -> Result<(), String> {
    let handle = app.clone();
    let (reply, result) = oneshot::channel();
    app.run_on_main_thread(move || {
        let state = registry(&handle);
        let generation = Arc::new(Generation {
            serial,
            frames,
            skin: Some(skin.clone()),
        });
        {
            let mut selected = state.generation.lock();
            if !is_latest(&handle, &generation) {
                let _ = reply.send(Err(
                    "Host skin presentation was superseded during fetch".to_owned()
                ));
                return;
            }
            *selected = Arc::clone(&generation);
        }
        let windows = state.windows.lock().clone();
        for (label, shaped) in &windows {
            let Some(window) = handle.get_webview_window(label) else {
                continue;
            };
            if !is_current(&window, shaped) || !shaped.presentation.lock().select(serial) {
                continue;
            }
            region(&window, shaped, None);
            super::skin_load::delivered(&window, &skin);
            shaped.validated.send_replace(Arc::clone(&generation));
            send(
                &window,
                &WebviewEvent::Subscription(SubscriptionEvent::System(SystemEvent::SkinChanged {
                    skin: skin.clone(),
                })),
            );
        }
        for (label, shaped) in windows {
            if let Some(window) = handle.get_webview_window(&label) {
                sample_now(&window, &shaped);
            }
        }
        let _ = reply.send(Ok(()));
    })
    .map_err(|error| error.to_string())?;
    result.await.map_err(|error| error.to_string())?
}
