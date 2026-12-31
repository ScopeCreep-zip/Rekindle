//! What the pointer does: press, let go, turn the wheel. Each lands on what
//! the last frame drew there, and does what a key would do to it.

use rekindle_client::attach;
use rekindle_workspace::arrangement::LayoutOp;
use rekindle_workspace::layout::Cell;

use super::App;
use crate::input::action::Action;
use crate::shell::stage::to_area;
use crate::shell::strip::Strip;
use crate::shell::Hit;
use crate::view::Reveal;

impl App {
    pub(super) fn click(&mut self, cell: Cell) {
        self.dragging = None;
        if self.sheet_shown() {
            if let Some(target) = self.sheet.hit(cell) {
                self.sheet_activate(target);
            } else if self.screen.hit(cell) != Some(&Hit::Menu) {
                // A press beside the sheet puts it away and does no more.
                self.focus.go_back(&self.snapshot());
            }
            return;
        }
        if self.sheet_open() {
            // Not on screen yet: the press is for what is.
            self.focus.go_back(&self.snapshot());
        }
        if self.click_offer(cell) {
            return;
        }
        let Some(hit) = self.screen.hit(cell).cloned() else {
            return;
        };
        let (_, y) = cell;
        match &hit {
            Hit::Tab(tab) => {
                self.go_to_tab(tab.clone());
                return;
            }
            Hit::Destination(page) => {
                self.activate_destination(page);
                return;
            }
            _ => {}
        }
        match hit {
            Hit::Overlay => return self.click_overlay(cell),
            Hit::Menu => return,
            Hit::Session(_)
            | Hit::Tab(_)
            | Hit::Destination(_)
            | Hit::DestinationContent
            | Hit::OpenTab
            | Hit::Sidebar
            | Hit::Pane(_)
            | Hit::Dock(_) => {}
        }
        // What an overlay covers in part cannot be reached beside it.
        if self.focus.overlays().next().is_some() || self.focus.chord().is_some() {
            return;
        }
        match hit {
            Hit::Session(session) => {
                self.leave();
                self.switch_destination(None);
                self.attached.step(attach::Event::Show(session));
            }
            Hit::Tab(tab) => self.go_to_tab(tab),
            Hit::Destination(page) => self.activate_destination(&page),
            Hit::DestinationContent => {
                let item = self
                    .destination_mut()
                    .and_then(|held| held.view.click(cell));
                if let Some(item) = item {
                    self.choose_in_destination(item);
                }
            }
            Hit::OpenTab => self.act(Action::OpenTab),
            Hit::Sidebar => {
                let chosen = self.here().and_then(|(_, view)| {
                    view.in_sidebar = true;
                    view.sidebar().click(y)
                });
                if let Some(item) = chosen {
                    self.choose(item, false);
                }
            }
            Hit::Dock(pane) => self.go_to_pane(pane),
            Hit::Pane(pane) => {
                self.dragging = self
                    .scene()
                    .and_then(|(view, scene)| self.screen.border(cell, view, scene));
                if self.dragging.is_some() {
                    return;
                }
                if self.focused().map(|held| held.id) != Some(pane) || self.at_sidebar() {
                    self.go_to_pane(pane);
                    if let Some((_, view)) = self.here() {
                        view.reveal = Reveal::OnRelease;
                    }
                }
                self.on_timeline(|timeline, _| {
                    timeline.click(y);
                });
                let chosen = self
                    .here()
                    .and_then(|(_, view)| view.pane(pane).list.click(y));
                if let Some(item) = chosen {
                    self.choose(item, false);
                }
            }
            Hit::Overlay | Hit::Menu => {}
        }
    }

    /// The button was let go. A border it held is put there: one change, and
    /// one step to undo.
    pub(super) fn release(&mut self, cell: Cell) {
        if let Some((_, view)) = self.here() {
            if view.reveal == Reveal::OnRelease {
                view.reveal = Reveal::Now;
            }
        }
        let (Some(border), Some((view, scene))) = (self.dragging, self.scene()) else {
            return;
        };
        let strip = Strip::of(view, scene.workspace, self.screen.stage);
        let share =
            view.layout(scene.workspace)
                .share_at(border, to_area(strip.area), strip.cell(cell));
        self.dragging = None;
        if let Some(share) = share {
            self.arrange(LayoutOp::Drag { border, share });
        }
    }

    /// Slide the strip of panes sideways, for this terminal only.
    pub(super) fn slide(&mut self, step: i16) {
        // Panes out of sight, behind a page or a dialog, stay where they are.
        if self.tabs.active.is_some()
            || self.focus.chord().is_some()
            || self.focus.overlays().next().is_some()
        {
            return;
        }
        let stage = self.screen.stage;
        if let Some((workspace, view)) = self.here() {
            let offset = Strip::of(view, workspace, stage).moved(step);
            view.scroll_to(offset);
        }
    }

    /// The wheel moves in what is under the pointer.
    pub(super) fn scroll(&mut self, cell: Cell, action: Action) {
        if self.sheet_action(action) {
            return;
        }
        if self.focus.chord().is_some() {
            return;
        }
        if self.scroll_offer(cell, action) {
            return;
        }
        if let Some(Hit::Pane(pane)) = self.screen.hit(cell).cloned() {
            if self.focused().map(|held| held.id) != Some(pane) {
                return;
            }
        }
        self.act(action);
    }
}
