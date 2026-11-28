//! GTK supplies the WebView allocation. GDK owns the surface and its input
//! commit on Wayland and X11.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use gtk::cairo::{RectangleInt, Region};
use gtk::glib::{self, Propagation, WeakRef};
use gtk::prelude::{Cast, GtkWindowExt, ObjectExt, WidgetExt};
use tauri::{PhysicalSize, WebviewWindow};

use super::{
    is_current, logical::LogicalShape, sample_now, update, Shaped, Silhouette, WebviewAllocation,
};

struct Controller {
    target: WebviewWindow,
    shaped: Arc<Shaped>,
    webview: WeakRef<gtk::Widget>,
    queued: Cell<bool>,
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
                if let Some(root) = widget
                    .window()
                    .and_then(|w| w.downcast::<gdkwayland::WaylandWindow>().ok())
                {
                    root.announce_csd();
                }
            });
        }
        let state = Rc::clone(self);
        webview.connect_size_allocate(move |_, _| sample_now(&state.target, &state.shaped));
        let state = Rc::clone(self);
        webview.connect_scale_factor_notify(move |_| state.queue());
        let state = Rc::clone(self);
        widget.connect_configure_event(move |_, _| {
            state.queue();
            false
        });
        let state = Rc::clone(self);
        widget.connect_window_state_event(move |_, _| {
            state.queue();
            Propagation::Proceed
        });
        let state = Rc::clone(self);
        widget.connect_map(move |_| state.queue());
        let state = Rc::clone(self);
        widget.connect_unmap(move |_| state.suspend());
        let state = Rc::clone(self);
        widget.connect_unrealize(move |_| state.suspend());
        let state = Rc::clone(self);
        widget.connect_destroy(move |_| {
            CONTROLLERS.with(|controllers| {
                let mut controllers = controllers.borrow_mut();
                if controllers
                    .get(state.target.label())
                    .is_some_and(|live| Rc::ptr_eq(live, &state))
                {
                    controllers.remove(state.target.label());
                }
            });
        });
    }

    fn queue(self: &Rc<Self>) {
        if self.queued.replace(true) {
            return;
        }
        let state = Rc::clone(self);
        glib::idle_add_local_once(move || {
            state.queued.set(false);
            sample_now(&state.target, &state.shaped);
        });
    }

    fn suspend(&self) {
        if is_current(&self.target, &self.shaped) {
            update(
                &self.target,
                &self.shaped,
                &mut self.shaped.presentation.lock(),
                None,
            );
        }
    }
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
            webview: webview.downgrade(),
            queued: Cell::default(),
        });
        CONTROLLERS.with(|controllers| {
            controllers
                .borrow_mut()
                .insert(state.target.label().to_owned(), Rc::clone(&state));
        });
        state.connect(&widget, &webview);
        sample_now(&state.target, &state.shaped);
    }) {
        tracing::warn!(%error, label = window.label(), "GTK WebView unavailable");
    }
}

pub(super) fn sample(window: &WebviewWindow) -> Option<WebviewAllocation> {
    let widget = window.gtk_window().ok()?;
    let root = widget.window()?;
    let webview = CONTROLLERS
        .with(|controllers| controllers.borrow().get(window.label())?.webview.upgrade())?;
    if !widget.is_mapped() || !webview.is_mapped() {
        return None;
    }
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
    window: &WebviewWindow,
    input: Option<(&Silhouette, WebviewAllocation)>,
) -> Result<(), String> {
    let widget = window.gtk_window().map_err(|error| error.to_string())?;
    if !widget.is_realized() {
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
