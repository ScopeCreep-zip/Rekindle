pub(super) trait AllocationWidget {
    fn set_sensitive(&self, sensitive: bool);
    fn set_accept_focus(&self, accept_focus: bool);
    fn set_opacity(&self, opacity: f64);
}

#[cfg(target_os = "linux")]
impl AllocationWidget for gtk::ApplicationWindow {
    fn set_sensitive(&self, sensitive: bool) {
        gtk::prelude::WidgetExt::set_sensitive(self, sensitive);
    }

    fn set_accept_focus(&self, accept_focus: bool) {
        gtk::prelude::GtkWindowExt::set_accept_focus(self, accept_focus);
    }

    fn set_opacity(&self, opacity: f64) {
        gtk::prelude::WidgetExt::set_opacity(self, opacity);
    }
}

pub(super) fn set_allocation_staged(widget: &impl AllocationWidget, staged: bool) {
    widget.set_sensitive(!staged);
    widget.set_accept_focus(!staged);
    widget.set_opacity(if staged { 0.0 } else { 1.0 });
}
