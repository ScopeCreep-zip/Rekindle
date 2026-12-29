//! Going to things: panes, tabs, sessions, and whatever a target names.

use rekindle_client::attach;
use rekindle_types::subscription_events::ConversationRef;
use rekindle_workspace::arrangement::LayoutOp;
use rekindle_workspace::layout::{Cell, PaneId, Side};
use rekindle_workspace::session::Op;
use rekindle_workspace::target::{TabKey, Target};
use rekindle_workspace::workspace::Change;

use super::App;
use crate::input::action::Action;
use crate::jobs::After;
use crate::overlay::toast::Level;
use crate::pane::list::Row;
use crate::pane::requests;
use crate::shell::sidebar;
use crate::shell::stage::{to_area, Scene};
use crate::shell::strip::Strip;
use crate::shell::Hit;
use crate::view::{Place, Reveal};

impl App {
    /// Where this terminal is now.
    fn place(&self) -> Option<Place> {
        let workspace = self.workspace()?;
        let view = self.view()?;
        let pane = view.focused(workspace);
        let message = pane.and_then(|pane| {
            let of = crate::pane::conversation(&pane.target, &self.store)?;
            let held = self.store.conversation(&of)?;
            let row = view.peek(pane.id)?.timeline.selected(held)?;
            Some(row.place.clone())
        });
        Some(Place {
            session: workspace.session().id().clone(),
            tab: view.tab.clone(),
            pane: pane.map(|pane| pane.id),
            message,
        })
    }

    pub(super) fn is_there(&self, place: &Place) -> bool {
        let Some(session) = self
            .workspace()
            .map(rekindle_workspace::workspace::Workspace::session)
        else {
            return false;
        };
        if *session.id() != place.session {
            return self.live_sessions().any(|held| held.id == place.session);
        }
        match place.pane {
            Some(pane) => session.pane(pane).is_some(),
            None => session.panes(&place.tab).is_some(),
        }
    }

    /// A jump begins here; it is remembered once it has arrived.
    pub(super) fn leave(&mut self) {
        self.leaving = self.place();
    }

    /// A jump arrived.
    fn arrive(&mut self) {
        let state = self.snapshot();
        self.focus.moved(&state);
        self.left_unread = None;
        self.tell_typing();
        if let (Some(from), Some(to)) = (self.leaving.take(), self.place()) {
            self.jumps.record(from, to);
        }
    }

    /// The Host opened these panes for us: go to the first.
    pub(super) fn opened(&mut self, panes: &[PaneId]) {
        if let Some((workspace, view)) = self.here() {
            view.settle(workspace);
            let first = panes
                .first()
                .and_then(|pane| workspace.session().pane(*pane));
            if let Some(pane) = first {
                view.focus(pane);
            }
        }
        self.arrive();
    }

    /// Go to an open pane, bringing it back when it is minimised.
    pub(super) fn go_to_pane(&mut self, pane: PaneId) {
        self.leave();
        let minimised = self.layout().is_minimised(pane);
        if let Some((workspace, view)) = self.here() {
            if let Some(pane) = workspace.session().pane(pane) {
                view.focus(pane);
            }
        }
        if minimised || self.layout().is_minimised(pane) {
            self.arrange(LayoutOp::Restore(pane));
        }
        self.arrive();
    }

    pub(super) fn go_to_tab(&mut self, tab: TabKey) {
        self.leave();
        if let Some((_, view)) = self.here() {
            view.tab = tab;
            view.in_sidebar = false;
        }
        self.arrive();
    }

    pub(super) fn next_tab(&mut self, step: isize) {
        let Some((workspace, view)) = self.workspace().zip(self.view()) else {
            return;
        };
        let tabs: Vec<TabKey> = workspace.session().tabs().collect();
        let at = tabs.iter().position(|tab| *tab == view.tab).unwrap_or(0);
        if let Some(tab) = around(&tabs, at, step) {
            self.go_to_tab(tab.clone());
        }
    }

    pub(super) fn move_tab(&mut self, step: isize) {
        let Some((workspace, view)) = self.workspace().zip(self.view()) else {
            return;
        };
        let TabKey::Community(community) = view.tab.clone() else {
            return;
        };
        // Counted among community tabs: the DMs tab does not move.
        let at = workspace
            .session()
            .tabs()
            .skip(1)
            .position(|tab| tab == view.tab);
        if let Some(to) = at.and_then(|at| at.checked_add_signed(step)) {
            self.change(Change::Session(Op::MoveTab { community, to }));
        }
    }

    pub(super) fn open_community(&mut self, id: &str) {
        let Ok(community) = id.to_owned().try_into() else {
            return;
        };
        let tab = TabKey::Community(community);
        let open = self
            .workspace()
            .is_some_and(|workspace| workspace.session().panes(&tab).is_some());
        if !open {
            let TabKey::Community(community) = tab.clone() else {
                return;
            };
            self.change(Change::Session(Op::OpenTab(community)));
        }
        self.go_to_tab(tab);
    }

    pub(super) fn next_session(&mut self, step: isize) {
        let shown = self.workspace().map(|held| held.session().id().clone());
        let sessions: Vec<_> = self.live_sessions().map(|held| held.id.clone()).collect();
        let at = sessions
            .iter()
            .position(|held| Some(held) == shown.as_ref());
        if let Some(next) = around(&sessions, at.unwrap_or(0), step) {
            self.attached.step(attach::Event::Show(next.clone()));
        }
    }

    pub(super) fn jump(&mut self, forward: bool) {
        let Some(at) = self.jumps.find(forward, |place| self.is_there(place)) else {
            return;
        };
        let Some(place) = self.jumps.go(at) else {
            return;
        };
        let shown = self.workspace().map(|held| held.session().id().clone());
        if shown.as_ref() != Some(&place.session) {
            let view = self.views.entry(place.session.clone()).or_default();
            view.tab = place.tab.clone();
            self.attached.step(attach::Event::Show(place.session));
            return;
        }
        if let Some((workspace, view)) = self.here() {
            view.tab = place.tab;
            let pane = place.pane.and_then(|pane| workspace.session().pane(pane));
            if let Some(pane) = pane {
                view.focus(pane);
                if let Some(message) = &place.message {
                    view.pane(pane.id).timeline.go_to(message);
                }
            }
        }
        self.leaving = None;
        self.arrive();
    }

    // ── Panes ────────────────────────────────────────────────────────

    /// The pane beside the focused one, as the layout has them, also while
    /// only one is shown.
    pub(super) fn beside(&self, side: Side) -> Option<PaneId> {
        let (workspace, view) = self.workspace().zip(self.view())?;
        let from = view.focused(workspace)?.id;
        let strip = Strip::of(view, workspace, self.screen.stage);
        let stage = to_area(strip.area);
        let layout = view.layout(workspace);
        let written = self.screen.cursor.map(|at| strip.cell((at.x, at.y)));
        let cursor = written.or_else(|| {
            let placed = layout.place(stage);
            let (_, area) = placed.into_iter().find(|(pane, _)| *pane == from)?;
            Some((area.x, self.cursor_row()?))
        });
        layout.neighbour(from, side, stage, view.used(), cursor)
    }

    /// The screen row of the message or line chosen in the focused pane.
    fn cursor_row(&self) -> Option<u16> {
        let held = self.view()?.peek(self.focused()?.id)?;
        match self.conversation() {
            Some(of) => held.timeline.cursor_row(self.store.conversation(&of)?),
            None => held.list.cursor_row(),
        }
    }

    pub(super) fn focus_side(&mut self, side: Side) {
        if self.at_sidebar() {
            if side == Side::Right {
                if let Some((_, view)) = self.here() {
                    view.in_sidebar = false;
                }
                self.arrive();
            } else {
                self.past_the_edge(side);
            }
            return;
        }
        if let Some(pane) = self.beside(side) {
            self.go_to_pane(pane);
        } else if side == Side::Left && self.show_sidebar {
            if let Some((_, view)) = self.here() {
                view.in_sidebar = true;
            }
            self.arrive();
        } else {
            self.past_the_edge(side);
        }
    }

    /// There is no pane that way here: the outer program may have one, unless
    /// ours has the whole stage because the user asked for that.
    fn past_the_edge(&mut self, side: Side) {
        let zoomed = self.view().is_some_and(|view| view.zoomed);
        match crate::terminal::tmux_pane().filter(|_| !zoomed) {
            Some(pane) => crate::terminal::hand_over(&pane, side),
            None => self.no_pane(side),
        }
    }

    pub(super) fn no_pane(&mut self, side: Side) {
        let text = match side {
            Side::Left => "No pane to the left",
            Side::Right => "No pane to the right",
            Side::Up => "No pane above",
            Side::Down => "No pane below",
        };
        self.say(Level::Info, text);
    }

    pub(super) fn focus_next(&mut self) {
        let panes = self.tiled();
        let focused = self.focused().map(|pane| pane.id);
        let at = panes.iter().position(|pane| Some(*pane) == focused);
        if let Some(pane) = around(&panes, at.unwrap_or(0), 1) {
            self.go_to_pane(*pane);
        }
    }

    // ── Targets ──────────────────────────────────────────────────────

    /// Show `target`. A pane that shows it already is gone to; one that is
    /// only browsed in is reused; else it opens, a thread beside its channel.
    /// `another` always opens a pane.
    pub(super) fn open(&mut self, target: Target, another: bool) {
        let Some((workspace, view)) = self.workspace().zip(self.view()) else {
            return;
        };
        if !another {
            if let Some(pane) = view.showing(&target, workspace).map(|pane| pane.id) {
                self.go_to_pane(pane);
                return;
            }
        }
        let tab = target.tab();
        let is_thread = matches!(target, Target::Thread { .. });
        let panes = workspace.session().panes(&tab).unwrap_or_default();
        // The one browsed in last. A thread never takes a channel's pane.
        let nth = |id: PaneId| view.used().iter().position(|used| *used == id);
        let browsed = panes
            .iter()
            .filter(|pane| !pane.kept)
            .filter(|pane| matches!(pane.target, Target::Thread { .. }) == is_thread)
            .min_by_key(|pane| nth(pane.id).unwrap_or(usize::MAX))
            .map(|pane| pane.id)
            .filter(|_| !another);
        let beside = view
            .focused(workspace)
            .filter(|pane| pane.target.tab() == tab)
            .map(|pane| pane.id);
        self.leave();
        if let Some(pane) = browsed {
            self.change(Change::Session(Op::Show { pane, target }));
            let leaving = self.leaving.take();
            self.go_to_pane(pane);
            self.leaving = leaving;
            return;
        }
        self.change(match beside {
            Some(beside) if another || is_thread => Change::OpenBeside {
                target,
                kept: another,
                beside,
                side: Side::Right,
            },
            _ => Change::Session(Op::OpenPane {
                target,
                kept: another,
            }),
        });
    }

    /// Open what the cursor is on.
    pub(super) fn open_chosen(&mut self, another: bool) {
        if self.at_sidebar() {
            let rows = self.sidebar_rows();
            let chosen = self
                .here()
                .and_then(|(_, view)| view.sidebar().selected(&rows).cloned());
            if let Some(item) = chosen {
                self.choose(item, another);
            }
            return;
        }
        let Some(pane) = self.focused().cloned() else {
            return;
        };
        let Some(of) = crate::pane::conversation(&pane.target, &self.store) else {
            let rows = crate::pane::rows(&pane.target, &self.store);
            let chosen = self
                .here()
                .and_then(|(_, view)| view.pane(pane.id).list.selected(&rows).cloned());
            if let Some(item) = chosen {
                self.choose(item, another);
            }
            return;
        };
        let Some(row) = self.selection().pop() else {
            return;
        };
        let ConversationRef::Channel { community, .. } = &of else {
            self.say(Level::Info, "Threads begin on a channel's messages");
            return;
        };
        // A reply shown here leads to where it was written.
        let held = row.repeats.as_ref().map(|reply| reply.thread_id.clone());
        let about = self.store.community(community).and_then(|held| {
            let threads = held.threads.values();
            threads
                .filter(|thread| Some(&thread.starter) == row.reference().as_ref())
                .map(|thread| thread.id.clone())
                .next()
        });
        match held.or(about) {
            Some(thread) => {
                if let Ok(target) = Target::try_from(&ConversationRef::thread(community, &thread)) {
                    self.open(target, another);
                }
            }
            None => {
                if let Some(request) = requests::thread(&of, &row) {
                    self.ask(request, After::Thread(community.clone()));
                }
            }
        }
    }

    /// From a thread to the message it is about, from anything else to the
    /// sidebar.
    pub(super) fn out(&mut self) {
        let thread = self.conversation().and_then(|of| match &of {
            ConversationRef::Thread { community, thread } => {
                let info = self.store.thread(community, thread)?;
                let channel = ConversationRef::channel(community, &info.channel_id);
                Some((channel, info.starter.message_id.clone()))
            }
            _ => None,
        });
        let Some((channel, starter)) = thread else {
            self.show_sidebar = true;
            if let Some((_, view)) = self.here() {
                view.in_sidebar = true;
            }
            self.arrive();
            return;
        };
        let place = self
            .store
            .conversation(&channel)
            .and_then(|held| held.find(&starter))
            .map(|row| row.place.clone());
        if let Ok(target) = Target::try_from(&channel) {
            self.open(target, false);
        }
        if let Some(place) = place {
            self.on_timeline(|timeline, _| timeline.go_to(&place));
        }
    }

    /// The next thing that waits for the user, the most pressing first.
    pub(super) fn next_attention(&mut self) {
        let here = self.conversation();
        let next = self
            .store
            .waiting()
            .filter(|(of, _)| Some(*of) != here.as_ref())
            .filter_map(|(of, unread)| Some((unread.badge()?.rank, of.clone())))
            // The conversation breaks a tie, so that asking twice moves on
            // the same way.
            .max_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)));
        if let Some(target) = next.and_then(|(_, of)| self.target_of(&of)) {
            self.open(target, false);
            self.on_timeline(|timeline, held| {
                timeline.go(crate::pane::list::Move::FirstUnread, held);
            });
        } else if self.store.requests.is_empty() {
            self.say(Level::Info, "Nothing waits for you");
        } else {
            self.show(crate::overlay::page::Page::Friends);
        }
    }

    /// What shows `of`: a voice room's text is shown in the room.
    fn target_of(&self, of: &ConversationRef) -> Option<Target> {
        let room = of
            .community()
            .filter(|_| matches!(of, ConversationRef::Channel { .. }))
            .and_then(|key| {
                let channel = self.store.community(key)?.channel_of(of)?;
                sidebar::channel_target(key, channel)
            });
        room.or_else(|| Target::try_from(of).ok())
    }

    pub(super) fn sidebar_rows(&self) -> Vec<Row> {
        self.view()
            .map_or_default(|view| sidebar::rows(&view.tab, &view.folded, &self.store))
    }

    // ── The mouse ────────────────────────────────────────────────────

    pub(super) fn click(&mut self, cell: Cell) {
        self.dragging = None;
        let Some(hit) = self.screen.hit(cell).cloned() else {
            return;
        };
        let (_, y) = cell;
        if let Hit::Overlay = hit {
            self.click_overlay(y);
            return;
        }
        // What an overlay covers in part cannot be reached beside it.
        if self.focus.overlays().next().is_some() {
            return;
        }
        match hit {
            Hit::Session(session) => self.attached.step(attach::Event::Show(session)),
            Hit::Tab(tab) => self.go_to_tab(tab),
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
            Hit::Overlay => {}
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
        let stage = self.screen.stage;
        if let Some((workspace, view)) = self.here() {
            let offset = Strip::of(view, workspace, stage).moved(step);
            view.scroll_to(offset);
        }
    }

    /// The wheel moves in what is under the pointer.
    pub(super) fn scroll(&mut self, cell: Cell, action: Action) {
        if let Some(Hit::Pane(pane)) = self.screen.hit(cell).cloned() {
            if self.focused().map(|held| held.id) != Some(pane) {
                return;
            }
        }
        self.act(action);
    }

    /// What the last frame was drawn from.
    pub(super) fn scene(&self) -> Option<(&crate::view::Viewpoint, Scene<'_>)> {
        let workspace = self.workspace()?;
        let scene = Scene {
            workspace,
            store: &self.store,
            composers: &self.composers,
            theme: &self.theme,
            writing: false,
        };
        Some((self.view()?, scene))
    }
}

/// The one `step` places on, going round at the ends.
fn around<T>(all: &[T], at: usize, step: isize) -> Option<&T> {
    let count = isize::try_from(all.len()).ok().filter(|count| *count > 0)?;
    let at = isize::try_from(at).ok()?;
    all.get(usize::try_from((at + step).rem_euclid(count)).ok()?)
}
