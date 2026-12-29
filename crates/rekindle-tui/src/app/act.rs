//! What each action does. Keys, the mouse, the palette and the menus all end
//! here, so an action does one thing however it was asked for.

use rekindle_ipc::protocol::{IpcRequest, WorkspaceRequest};
use rekindle_types::subscription_events::{ConversationRef, VoiceScope};
use rekindle_workspace::arrangement::LayoutOp;
use rekindle_workspace::layout::Side;
use rekindle_workspace::session::Op;
use rekindle_workspace::target::{TabKey, Target};
use rekindle_workspace::workspace::Change;

use super::App;
use crate::input::action::{Action, Place as At};
use crate::input::mode::Mode;
use crate::jobs::After;
use crate::overlay::labels::Labels;
use crate::overlay::page::Page;
use crate::overlay::places;
use crate::overlay::prompt::{Asking, Prompt};
use crate::overlay::toast::Level;
use crate::overlay::Over;
use crate::pane::list::Move;
use crate::pane::requests::requests;
use crate::pane::timeline::Timeline;
use crate::store::conversation::Conversation;
use crate::store::InVoice;

/// How far a key moves a border, in thousandths of the stage.
const BORDER: u16 = 30;

impl App {
    pub(super) fn act(&mut self, action: Action) {
        if self.focus.overlays().next().is_some() && self.act_in_overlay(action) {
            return;
        }
        let state = self.snapshot();
        if let Some(why) = action.refusal(&state) {
            self.say(Level::Info, why);
            return;
        }
        if let Some(to) = Move::of(action) {
            self.step(to);
            return;
        }
        if self.focus.mode() == Mode::Insert && self.edit(action) {
            return;
        }
        let side = action.side().unwrap_or(Side::Right);
        match action {
            Action::FocusLeft | Action::FocusDown | Action::FocusUp | Action::FocusRight => {
                self.focus_side(side);
            }
            Action::FocusNext => self.focus_next(),
            Action::FocusLast => {
                let last = self
                    .workspace()
                    .zip(self.view())
                    .and_then(|(workspace, view)| view.last_used(workspace));
                match last {
                    Some(pane) => self.go_to_pane(pane),
                    None => self.say(Level::Info, "No other pane was used"),
                }
            }
            Action::SplitRight | Action::SplitDown => {
                let side = if action == Action::SplitDown {
                    Side::Down
                } else {
                    Side::Right
                };
                if let Some(pane) = self.focused() {
                    let change = Change::OpenBeside {
                        target: pane.target.clone(),
                        kept: true,
                        beside: pane.id,
                        side,
                    };
                    self.leave();
                    self.change(change);
                }
            }
            Action::Zoom => {
                if let Some((_, view)) = self.here() {
                    view.zoomed = !view.zoomed;
                }
            }
            Action::Minimise => self.on_pane(LayoutOp::Minimise),
            Action::Restore => {
                if let Some(pane) = self.layout().minimised().last() {
                    self.go_to_pane(*pane);
                }
            }
            Action::RestoreAll => {
                for pane in self.layout().minimised().to_vec() {
                    self.arrange(LayoutOp::Restore(pane));
                }
            }
            Action::KeepPane => self.keep_focused(),
            Action::ClosePane => {
                if let Some(pane) = self.focused().map(|pane| pane.id) {
                    self.change(Change::Session(Op::ClosePane(pane)));
                }
            }
            Action::PaneLabels => {
                let revision = self
                    .workspace()
                    .map(|workspace| workspace.session().revision())
                    .unwrap_or_default();
                let labels = Labels::new(revision, self.screen.stage, &self.tiled());
                self.focus.open(Over::Labels(labels));
            }

            Action::SwapLeft | Action::SwapDown | Action::SwapUp | Action::SwapRight => {
                match self.focused().map(|pane| pane.id).zip(self.beside(side)) {
                    Some((pane, with)) => self.arrange(LayoutOp::Swap { pane, with }),
                    None => self.no_pane(side),
                }
            }
            Action::ResizeLeft | Action::ResizeDown | Action::ResizeUp | Action::ResizeRight => {
                self.on_pane(|pane| LayoutOp::Resize {
                    pane,
                    side,
                    step: BORDER,
                });
            }
            Action::EdgeLeft | Action::EdgeDown | Action::EdgeUp | Action::EdgeRight => {
                self.on_pane(|pane| LayoutOp::ToEdge { pane, side });
            }
            Action::Equalise => self.arrange(LayoutOp::Equalise),
            Action::MainAndStack => self.on_pane(LayoutOp::MainAndStack),
            Action::Columns => self.arrange(LayoutOp::Columns),
            Action::UndoLayout => {
                if let Some(tab) = self.view().map(|view| view.tab.clone()) {
                    self.change(Change::UndoLayout(tab));
                }
            }

            Action::NextTab => self.next_tab(1),
            Action::PreviousTab => self.next_tab(-1),
            Action::Tab1
            | Action::Tab2
            | Action::Tab3
            | Action::Tab4
            | Action::Tab5
            | Action::Tab6
            | Action::Tab7
            | Action::Tab8
            | Action::Tab9 => {
                let tab = action
                    .tab()
                    .and_then(|nth| self.workspace()?.session().tabs().nth(nth));
                match tab {
                    Some(tab) => self.go_to_tab(tab),
                    None => self.say(Level::Info, "There is no such tab"),
                }
            }
            Action::OpenTab => {
                let open: Vec<TabKey> = self
                    .workspace()
                    .map(|workspace| workspace.session().tabs().collect())
                    .unwrap_or_default();
                let rows = places::communities(&self.store, &open);
                self.pick("Open a community", rows);
            }
            Action::CloseTab => {
                if let Some(TabKey::Community(key)) = self.view().map(|view| view.tab.clone()) {
                    self.change(Change::Session(Op::CloseTab(key)));
                }
            }
            Action::MoveTabLeft => self.move_tab(-1),
            Action::MoveTabRight => self.move_tab(1),
            Action::Reopen => {
                self.leave();
                self.change(Change::Session(Op::Reopen));
            }

            Action::PickSession => {
                let rows = places::sessions(&self.store, None);
                self.pick("Go to a session", rows);
            }
            Action::NextSession => self.next_session(1),
            Action::PreviousSession => self.next_session(-1),
            Action::NewSession => self.prompt(Asking::NewSession, ""),
            Action::RenameSession => {
                let name = self
                    .workspace()
                    .map(|workspace| workspace.session().name().as_str().to_owned())
                    .unwrap_or_default();
                self.prompt(Asking::RenameSession, &name);
            }
            Action::DeleteSession => {
                let id = self.workspace().map(|held| held.session().id().clone());
                if let Some(session) = id {
                    let request = WorkspaceRequest::WorkspaceDelete { session };
                    self.ask(IpcRequest::Workspace(request), After::Nothing);
                }
            }
            Action::ReopenSession => {
                let deleted = self.store.sessions.iter().rev();
                let last = deleted.clone().find(|session| session.deleted);
                match last.map(|session| session.id.clone()) {
                    Some(session) => {
                        let request = WorkspaceRequest::WorkspaceReopen { session };
                        self.ask(IpcRequest::Workspace(request), After::Session);
                    }
                    None => self.say(Level::Info, "No session was deleted"),
                }
            }
            Action::Detach => self.quit = true,

            Action::GoTo => self.pick_place(),
            Action::LastPicker => match self.last_picker.take() {
                Some(picker) => self.focus.open(picker),
                None => self.pick_place(),
            },
            Action::Palette | Action::Help => {
                let title = if action == Action::Help {
                    "All keys"
                } else {
                    "Commands"
                };
                let rows = places::actions(self.table(), &self.keymap, &state);
                self.pick(title, rows);
            }
            Action::Back => self.jump(false),
            Action::Forward => self.jump(true),
            Action::NextAttention => self.next_attention(),
            Action::Threads => self.open(Target::Threads, false),
            Action::Activity => self.open(Target::Activity, false),
            Action::Members => {
                if let Some(TabKey::Community(community)) = self.view().map(|view| view.tab.clone())
                {
                    self.open(Target::Members { community }, false);
                }
            }
            Action::Friends => self.show(Page::Friends),
            Action::Servers => self.show(Page::Servers),
            Action::Profile => self.profile(),
            Action::Settings => {
                let community = self.view().map(|view| view.tab.clone());
                match community.filter(|_| state.place == At::Sidebar) {
                    Some(TabKey::Community(key)) => self.show(Page::Community(key.into())),
                    _ => self.show(Page::Settings),
                }
            }
            Action::Doctor => self.show(Page::Doctor),
            Action::ToggleSidebar => {
                self.show_sidebar = !self.show_sidebar;
                if let Some((_, view)) = self.here() {
                    view.in_sidebar = false;
                }
            }

            Action::Open | Action::Accept => self.open_chosen(false),
            Action::OpenAnother | Action::AcceptBeside => self.open_chosen(true),
            Action::Out => self.out(),
            Action::Search => self.prompt(Asking::Search, ""),
            Action::NextMatch | Action::PreviousMatch => {
                let forward = action == Action::NextMatch;
                let mut found = true;
                self.on_timeline(|timeline, held| found = timeline.next_match(forward, held));
                if !found {
                    self.say(Level::Info, "Nothing here matches");
                }
            }
            Action::Reply => {
                // A thread's replies are to the thread.
                let id = self
                    .selection()
                    .pop()
                    .filter(|_| !state.in_thread)
                    .and_then(|row| row.id);
                if let Some(of) = self.conversation() {
                    let wanted = self.composers.reply(&of, id);
                    self.want(wanted);
                    self.focus.enter(Mode::Insert);
                }
            }
            Action::React => {
                if let (Some(of), Some(row)) = (self.conversation(), self.selection().pop()) {
                    self.prompt(Asking::React(of, row.place), "");
                }
            }
            Action::Edit => {
                if let Some(row) = self.selection().pop() {
                    self.edit_message(&row);
                }
            }
            Action::EditLast => {
                let last = self.conversation().and_then(|of| {
                    let held = self.store.conversation(&of)?;
                    let mut rows = held.rows().rev();
                    rows.find(|row| row.own && row.text().is_some()).cloned()
                });
                match last {
                    Some(row) => self.edit_message(&row),
                    None => self.say(Level::Info, "You wrote nothing here yet"),
                }
            }
            Action::Copy => self.copy_selection(),
            Action::Reveal => self.on_timeline(|timeline, held| timeline.reveal(held)),
            Action::Download => {
                if let (Some(of), Some(row)) = (self.conversation(), self.selection().pop()) {
                    let name = row.file.as_ref().map(|file| file.filename.clone());
                    // Only a name: what an uploader sent is never a path.
                    let name = name.unwrap_or_default().replace(['/', '\\'], "_");
                    self.prompt(Asking::SaveFile(of, row.place), &name);
                }
            }
            Action::Delete
            | Action::PinMessage
            | Action::Retry
            | Action::Discard
            | Action::MarkRead
            | Action::MarkUnread
            | Action::FollowThread => self.on_messages(action),
            Action::ItemMenu => self.item_menu(),

            Action::Insert => match self.focused().and_then(|pane| pane.target.conversation()) {
                Some(of) if state.place == At::List => self.prompt(Asking::Post(of), ""),
                _ => self.focus.enter(Mode::Insert),
            },
            Action::Send => {
                if let Some(of) = self.conversation() {
                    let wanted = self.composers.send(&of);
                    self.want(wanted);
                    self.tell_typing();
                }
            }
            Action::AlsoToChannel => {
                if let Some(of) = self.conversation() {
                    self.composers.toggle_channel(&of);
                }
            }
            Action::Attach => match self.conversation() {
                Some(of @ ConversationRef::Channel { .. }) => self.prompt(Asking::Attach(of), ""),
                _ => self.say(Level::Info, "Files can only be sent in a channel"),
            },

            Action::JoinVoice => {
                if let Some(Target::Voice { community, channel }) =
                    self.focused().map(|pane| pane.target.clone())
                {
                    let scope = VoiceScope::Community {
                        community: community.into(),
                        channel: channel.into(),
                    };
                    self.join(InVoice {
                        scope,
                        muted: false,
                        deafened: false,
                    });
                }
            }
            Action::LeaveVoice => self.ask(IpcRequest::VoiceLeave, After::Voice(None)),
            Action::Mute | Action::Deafen => {
                if let Some(mut voice) = self.store.in_voice.clone() {
                    if action == Action::Mute {
                        voice.muted = !voice.muted;
                    } else {
                        voice.deafened = !voice.deafened;
                    }
                    self.join(voice);
                }
            }

            Action::WindowMode => self.focus.enter(Mode::Window),
            Action::SelectMode => {
                self.select(true);
                self.focus.enter(Mode::Select);
            }
            Action::Redraw => self.redraw = true,
            Action::Reconnect => self.attached.step(rekindle_client::attach::Event::Retry),
            Action::Lock => self.ask(IpcRequest::from(rekindle_ipc::protocol::identity::Lock), After::Nothing),
            Action::ChangeKey => self.say(Level::Info, "Choose an action in the commands first"),

            // The input machine does these itself.
            Action::Menu | Action::Window | Action::Escape
            // Done above, as a movement or as an edit.
            | Action::Next
            | Action::Previous
            | Action::HalfPageDown
            | Action::HalfPageUp
            | Action::PageDown
            | Action::PageUp
            | Action::First
            | Action::Last
            | Action::FirstUnread
            | Action::Newline
            | Action::CharacterLeft
            | Action::CharacterRight
            | Action::WordLeft
            | Action::WordRight
            | Action::LineUp
            | Action::LineDown
            | Action::LineStart
            | Action::LineEnd
            | Action::DeleteCharacterBack
            | Action::DeleteCharacter
            | Action::DeleteWordBack
            | Action::DeleteWord
            | Action::DeleteToLineStart
            | Action::DeleteToLineEnd
            | Action::PasteCut
            | Action::UndoText
            | Action::RedoText => {}
        }
    }

    /// Run `action` as an edit of what is written. Returns whether it is one.
    fn edit(&mut self, action: Action) -> bool {
        let Some(of) = self.conversation() else {
            return false;
        };
        let cells = self.composer_cells();
        let Some(wanted) = self.composers.edit(&of, action, cells) else {
            return false;
        };
        self.want(wanted);
        self.tell_typing();
        true
    }

    /// Move in the focused list or conversation.
    fn step(&mut self, to: Move) {
        if self.at_sidebar() {
            let rows = self.sidebar_rows();
            if let Some((_, view)) = self.here() {
                view.sidebar().go(to, &rows);
            }
            return;
        }
        let Some(pane) = self.focused().cloned() else {
            return;
        };
        let Some(of) = crate::pane::conversation(&pane.target, &self.store) else {
            let rows = crate::pane::rows(&pane.target, &self.store);
            if let Some((_, view)) = self.here() {
                view.pane(pane.id).list.go(to, &rows);
            }
            self.more_rows(&pane.target, to);
            return;
        };
        let mut at_oldest = false;
        self.on_timeline(|timeline, held| at_oldest = timeline.go(to, held));
        if at_oldest {
            let need = self.store.older(&of);
            self.need(need.into_iter().collect());
        }
    }

    /// The end of a list that has more before it asks for that.
    fn more_rows(&mut self, target: &Target, to: Move) {
        if to != Move::Last && to != Move::PageDown(1) {
            return;
        }
        let need = match target {
            Target::Threads => self
                .store
                .followed_cursor
                .take()
                .map(|cursor| crate::store::fetch::Need::Followed(Some(cursor))),
            Target::Activity => self
                .store
                .activity
                .last()
                .map(|entry| crate::store::fetch::Need::Activity(Some(entry.id))),
            _ => None,
        };
        self.need(need.into_iter().collect());
    }

    /// Run `change` on the focused conversation's timeline.
    pub(super) fn on_timeline(&mut self, change: impl FnOnce(&mut Timeline, &Conversation)) {
        let Some(of) = self.conversation() else {
            return;
        };
        let Some(id) = self.focused().map(|pane| pane.id) else {
            return;
        };
        let Some(session) = self.workspace().map(|held| held.session().id().clone()) else {
            return;
        };
        if let (Some(view), Some(held)) =
            (self.views.get_mut(&session), self.store.conversation(&of))
        {
            change(&mut view.pane(id).timeline, held);
        }
    }

    pub(super) fn select(&mut self, on: bool) {
        self.on_timeline(|timeline, held| timeline.select(on, held));
    }

    /// The messages selected, the oldest first.
    pub(super) fn selection(&mut self) -> Vec<crate::store::message::Message> {
        let mut selected = Vec::new();
        self.on_timeline(|timeline, held| {
            selected = timeline.selection(held).into_iter().cloned().collect();
        });
        selected
    }

    fn copy_selection(&mut self) {
        let mut said = Vec::new();
        self.on_timeline(|timeline, held| {
            said = timeline
                .selection(held)
                .into_iter()
                .filter_map(|row| timeline.text(row).map(str::to_owned))
                .collect();
        });
        self.copy(&said.join("\n"));
        self.end_selection();
    }

    fn end_selection(&mut self) {
        if self.focus.mode() == Mode::Select {
            self.select(false);
            self.focus.enter(Mode::Normal);
        }
    }

    fn on_messages(&mut self, action: Action) {
        let Some(of) = self.conversation() else {
            return;
        };
        let rows = self.selection();
        let rows: Vec<_> = rows.iter().collect();
        for request in requests(action, &of, &rows, &self.store) {
            self.ask(request, After::Nothing);
        }
        if action == Action::MarkUnread {
            self.read.remove(&of);
            self.left_unread = Some(of);
        }
        self.end_selection();
    }

    fn edit_message(&mut self, row: &crate::store::message::Message) {
        if let (Some(of), Some(id), Some(text)) = (self.conversation(), &row.id, row.text()) {
            self.composers.change(&of, id.clone(), text.as_str());
            self.focus.enter(Mode::Insert);
        }
    }

    /// Be in a voice room, or in the same one another way.
    fn join(&mut self, voice: InVoice) {
        let VoiceScope::Community { community, channel } = voice.scope.clone() else {
            self.say(Level::Info, "A call is changed where it was answered");
            return;
        };
        let request = IpcRequest::VoiceJoin {
            community,
            channel,
            muted: voice.muted,
            deafened: voice.deafened,
        };
        self.ask(request, After::Voice(Some(voice)));
    }

    pub(super) fn arrange(&mut self, op: LayoutOp) {
        if let Some(tab) = self.view().map(|view| view.tab.clone()) {
            self.change(Change::Layout { tab, op });
        }
    }

    fn on_pane(&mut self, op: impl FnOnce(rekindle_workspace::layout::PaneId) -> LayoutOp) {
        if let Some(pane) = self.focused().map(|pane| pane.id) {
            self.arrange(op(pane));
        }
    }

    pub(super) fn prompt(&mut self, asking: Asking, text: &str) {
        self.focus.open(Over::Prompt(Prompt::new(asking, text)));
    }
}
