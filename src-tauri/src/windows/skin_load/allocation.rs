use super::super::skin_reveal::Show;

pub(super) trait AllocationWidget {
    fn set_sensitive(&self, sensitive: bool);
    fn set_accept_focus(&self, accept_focus: bool);
    fn set_focus_on_map(&self, focus_on_map: bool);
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

    fn set_focus_on_map(&self, focus_on_map: bool) {
        gtk::prelude::GtkWindowExt::set_focus_on_map(self, focus_on_map);
    }

    fn set_opacity(&self, opacity: f64) {
        gtk::prelude::WidgetExt::set_opacity(self, opacity);
    }
}

pub(super) fn set_allocation_staged(widget: &impl AllocationWidget, staged: bool, show: Show) {
    let accepts_input = !staged || show == Show::First;
    widget.set_sensitive(accepts_input);
    widget.set_accept_focus(accepts_input);
    widget.set_focus_on_map(!staged || show != Show::Background);
    widget.set_opacity(if staged { 0.0 } else { 1.0 });
}
