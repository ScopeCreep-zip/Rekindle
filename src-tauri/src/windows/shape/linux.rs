//! GTK supplies the WebView allocation. GDK owns the surface and its input
//! commit on Wayland and X11.
//!
//! GTK signal handlers and their helpers must use only native objects and
//! local state. The Tauri runtime may hold its windows map during emission.
//! Post Tauri or Host work to GLib idle and recheck the controller there.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use gtk::cairo::{RectangleInt, Region};
use gtk::glib::{self, Propagation, WeakRef};
use gtk::prelude::{Cast, GtkWindowExt, ObjectExt, WidgetExt};
use tauri::{PhysicalSize, WebviewWindow};

use super::{
    is_current, logical::LogicalShape, sample_now, Presentation, Shaped, Silhouette,
    WebviewAllocation,
};

struct Controller {
    target: WebviewWindow,
    shaped: Arc<Shaped>,
    widget: WeakRef<gtk::ApplicationWindow>,
    webview: WeakRef<gtk::Widget>,
    queued: Cell<bool>,
    suspended: Cell<bool>,
}

thread_local! {
    static CONTROLLERS: RefCell<HashMap<String, Rc<Controller>>> = RefCell::default();
}

impl Controller {
    fn connect(self: &Rc<Self>, widget: &gtk::ApplicationWindow, webview: &gtk::Widget) {
        let wayland = widget.display().is::<gdkwayland::WaylandDisplay>();
        if wayland && !widget.is_realized() {
            // Tao installs a placeholder titlebar. Set the policy once, before realization.
            widget.set_titlebar(None::<&gtk::Widget>);
            widget.connect_realize(|widget| {
                if let Some(root) = WidgetExt::window(widget)
                    .and_then(|w| w.downcast::<gdkwayland::WaylandWindow>().ok())
                {
                    root.announce_csd();
                }
            });
        }
        let state = Rc::downgrade(self);
        let pending = state.clone();
        webview.connect_size_allocate(move |_, _| queue(&pending));
        let pending = state.clone();
        webview.connect_scale_factor_notify(move |_| queue(&pending));
        let pending = state.clone();
        widget.connect_configure_event(move |_, _| {
            queue(&pending);
            false
        });
        let pending = state.clone();
        widget.connect_window_state_event(move |_, _| {
            queue(&pending);
            Propagation::Proceed
        });
        let pending = state.clone();
        widget.connect_map(move |_| queue(&pending));
        let pending = state.clone();
        widget.connect_unmap(move |_| suspend(&pending));
        widget.connect_unrealize(move |_| suspend(&state));
        let label = self.target.label().to_owned();
        let state = Rc::downgrade(self);
        widget.connect_destroy(move |_| detach(&label, &state));
    }
}

fn queue(pending: &Weak<Controller>) {
    let Some(state) = pending.upgrade() else {
        return;
    };
    if state.queued.replace(true) {
        return;
    }
    let pending = pending.clone();
    glib::idle_add_local_once(move || {
        if let Some(state) = pending.upgrade() {
            state.queued.set(false);
            if controller(state.target.label(), &state.shaped).is_some() {
                sample_now(&state.target, &state.shaped);
            }
        }
    });
}

fn suspend(pending: &Weak<Controller>) {
    if let Some(state) = pending.upgrade() {
        state.suspended.set(true);
    }
}

fn detach(label: &str, pending: &Weak<Controller>) {
    CONTROLLERS.with(|controllers| {
        let mut controllers = controllers.borrow_mut();
        if controllers
            .get(label)
            .is_some_and(|live| std::ptr::eq(Weak::as_ptr(pending), Rc::as_ptr(live)))
        {
            controllers.remove(label);
        }
    });
}

pub(super) fn attach(window: &WebviewWindow, shaped: &Arc<Shaped>) {
    let target = window.clone();
    let shaped = Arc::clone(shaped);
    if let Err(error) = window.with_webview(move |platform| {
        if !is_current(&target, &shaped) {
            return;
        }
        let Ok(widget) = target.gtk_window() else {
            return;
        };
        let webview = platform.inner().upcast::<gtk::Widget>();
        let state = Rc::new(Controller {
            target,
            shaped,
            widget: widget.downgrade(),
            webview: webview.downgrade(),
            queued: Cell::default(),
            suspended: Cell::default(),
        });
        CONTROLLERS.with(|controllers| {
            controllers
                .borrow_mut()
                .insert(state.target.label().to_owned(), Rc::clone(&state));
        });
        state.connect(&widget, &webview);
        sample_now(&state.target, &state.shaped);
    }) {
        tracing::warn!(%error, label = crate::windows::diagnostic_label(window.label()), "GTK WebView unavailable");
    }
}

fn controller(label: &str, shaped: &Shaped) -> Option<Rc<Controller>> {
    CONTROLLERS.with(|controllers| {
        let controllers = controllers.borrow();
        let state = controllers.get(label)?;
        std::ptr::eq(state.shaped.as_ref(), shaped).then(|| Rc::clone(state))
    })
}

/// The window's state, as GDK reports it (`known` false with no live
/// controller or GDK window). The tiled bits are in the detail only: they
/// say which edges touch something, not who chooses the size.
pub(super) fn observed(label: &str, shaped: &Shaped) -> super::sizing::WindowSizeState {
    use gtk::gdk::WindowState as S;

    let unknown = |detail: &str| super::sizing::WindowSizeState {
        known: false,
        maximized: false,
        fullscreen: false,
        tiled_wayland: false,
        detail: detail.to_owned(),
    };
    let Some(state) = controller(label, shaped) else {
        return unknown("no GTK controller");
    };
    let Some(root) = state.widget.upgrade().and_then(|widget| widget.window()) else {
        return unknown("no GDK window");
    };
    let bits = root.state();
    let wayland = root.display().is::<gdkwayland::WaylandDisplay>();
    super::sizing::WindowSizeState {
        known: true,
        maximized: bits.contains(S::MAXIMIZED),
        fullscreen: bits.contains(S::FULLSCREEN),
        tiled_wayland: wayland && bits.contains(S::TILED),
        detail: format!("{bits:?} on {}", if wayland { "Wayland" } else { "X11" }),
    }
}

/// Reads `window`'s size on the GTK main loop every 100 ms until it holds
/// still for 300 ms (and has changed, or a second has passed), at most 3 s,
/// then reports what the skin switch's request did. It stops with the
/// window: a size that can no longer be read ends it unreported.
pub(super) fn read_back(
    window: &WebviewWindow,
    before: (f64, f64),
    asked: (f64, f64),
    tiled_wayland: bool,
) {
    let window = window.clone();
    let mut last = before;
    let mut still = 0;
    let mut tick = 0;
    glib::timeout_add_local(std::time::Duration::from_millis(100), move || {
        tick += 1;
        let Some(now) = super::sizing::logical(&window) else {
            return glib::ControlFlow::Break;
        };
        still = if now == last { still + 1 } else { 0 };
        last = now;
        if (still >= 3 && (now != before || tick >= 10)) || tick >= 30 {
            super::sizing::report(
                crate::windows::diagnostic_label(window.label()),
                before,
                now,
                asked,
                tiled_wayland,
            );
            return glib::ControlFlow::Break;
        }
        glib::ControlFlow::Continue
    });
}

pub(super) fn sample(
    label: &str,
    shaped: &Shaped,
    presentation: &mut Presentation,
) -> Option<WebviewAllocation> {
    let state = controller(label, shaped)?;
    let widget = state.widget.upgrade()?;
    let webview = state.webview.upgrade()?;
    if !widget.is_mapped() || !webview.is_mapped() {
        return None;
    }
    // A remap can arrive before the queued sample runs, with identical geometry.
    // Invalidate the previous surface and its acknowledgements before sampling.
    if state.suspended.replace(false) {
        presentation.allocation(None);
    }
    let root = widget.window()?;
    let origin = webview.translate_coordinates(&widget, 0, 0)?;
    let allocation = webview.allocation();
    let positive = |n| u32::try_from(n).ok().filter(|&n| n > 0);
    let css = (
        positive(allocation.width())?,
        positive(allocation.height())?,
    );
    let scale = positive(root.scale_factor())?;
    Some(WebviewAllocation {
        css,
        origin,
        root: (positive(root.width())?, positive(root.height())?),
        physical: PhysicalSize::new(css.0.checked_mul(scale)?, css.1.checked_mul(scale)?),
        scale: f64::from(scale),
        state: root.state().bits(),
    })
}

pub(super) fn apply(
    label: &str,
    shaped: &Shaped,
    input: Option<(&Silhouette, WebviewAllocation)>,
) -> Result<(), String> {
    let Some(state) = controller(label, shaped) else {
        return Ok(());
    };
    let Some(widget) = state.widget.upgrade() else {
        return Ok(());
    };
    if state.suspended.get() || !widget.is_mapped() {
        return Ok(());
    }
    let region = if let Some((shape, allocation)) = input {
        let shape = LogicalShape::project_allocation(shape, allocation)
            .ok_or_else(|| "The authored input no longer projects into the GTK root".to_owned())?;
        let rects: Vec<_> = shape
            .rects
            .iter()
            .map(|&(x, y, w, h)| RectangleInt::new(x, y, w, h))
            .collect();
        Some(Region::create_rectangles(&rects))
    } else {
        None
    };
    widget.input_shape_combine_region(region.as_ref());
    Ok(())
}
