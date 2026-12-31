//! What each action does. Keys, the mouse, the palette and the menus all end
//! here, so an action does one thing however it was asked for.

use rekindle_ipc::protocol::{IpcRequest, WorkspaceRequest};
use rekindle_types::subscription_events::ConversationRef;
use rekindle_workspace::arrangement::LayoutOp;
use rekindle_workspace::layout::Side;
use rekindle_workspace::session::Op;
use rekindle_workspace::target::{Community, TabKey, Target};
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
use crate::pane::timeline::{Step, Timeline};
use crate::words::{asking, composer, refusal};

/// How far a key moves a border, in thousandths of the stage.
const RESIZE_STEP: u16 = 30;

/// What the longer arms of [`App::act`] do, each on its own.
impl App {
    /// The community whose tab is shown.
    fn community_here(&self) -> Option<Community> {
        match &self.view()?.tab {
            TabKey::Community(community) => Some(community.clone()),
            TabKey::Home => None,
        }
    }

    fn focus_last(&mut self) {
        let last = self
            .workspace()
            .zip(self.view())
            .and_then(|(workspace, view)| view.last_used(workspace));
        match last {
            Some(pane) => self.go_to_pane(pane),
            None => self.say(Level::Info, refusal::NO_OTHER_PANE),
        }
    }

    /// Open the focused pane's target again beside it, on `side`.
    fn split(&mut self, side: Side) {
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

    /// Go to the tab of the number the key carried or that was typed
    /// before it, the DMs tab being the first.
    fn go_to_numbered_tab(&mut self) {
        let Some(number) = self.number else {
            self.say(Level::Info, refusal::NO_TAB_NUMBER);
            return;
        };
        let nth = usize::try_from(number).ok().and_then(|n| n.checked_sub(1));
        let tabs: Vec<_> = self.workspace().map_or_default(|workspace| {
            workspace
                .session()
                .tabs()
                .map(crate::shell::Hit::Tab)
                .collect()
        });
        let tab = nth.and_then(|nth| {
            tabs.into_iter()
                .chain(
                    self.tabs
                        .pages
                        .iter()
                        .map(|held| crate::shell::Hit::Destination(held.page.clone())),
                )
                .nth(nth)
        });
        match tab {
            Some(crate::shell::Hit::Tab(tab)) => self.go_to_tab(tab),
            Some(crate::shell::Hit::Destination(page)) => self.activate_destination(&page),
            _ => self.say(Level::Info, refusal::NO_SUCH_TAB),
        }
    }

    fn reopen_session(&mut self) {
        let deleted = self.store.sessions.iter().rev();
        let last = deleted.clone().find(|session| session.deleted);
        match last.map(|session| session.id.clone()) {
            Some(session) => {
                let request = WorkspaceRequest::Reopen { session };
                self.ask(IpcRequest::Workspace(request), After::Session);
            }
            None => self.say(Level::Info, refusal::NO_SESSION_DELETED),
        }
    }

    fn next_match(&mut self, forward: bool) {
        let mut found = true;
        self.on_timeline(|timeline, held| found = timeline.next_match(forward, held));
        if !found {
            self.say(Level::Info, refusal::NO_MATCH);
        }
    }

    /// Begin a reply to the selected message; in a thread, to the thread.
    fn reply(&mut self, in_thread: bool) {
        let id = self
            .selection()
            .pop()
            .filter(|_| !in_thread)
            .and_then(|row| row.id);
        if let Some(of) = self.conversation() {
            let wanted = self.composers.reply(&of, id);
            self.want(wanted);
            self.focus.enter(Mode::Insert);
        }
    }

    fn edit_last(&mut self) {
        let last = self.conversation().and_then(|of| {
            let held = self.store.conversation(&of)?;
            let mut rows = held.rows().rev();
            rows.find(|row| row.own && row.text().is_some()).cloned()
        });
        match last {
            Some(row) => self.edit_message(&row),
            None => self.say(Level::Info, refusal::WROTE_NOTHING),
        }
    }

    fn download(&mut self) {
        if let (Some(of), Some(row)) = (self.conversation(), self.selection().pop()) {
            let name = row.file.as_ref().map(|file| file.filename.clone());
            // Only a name: what an uploader sent is never a path.
            let name = name.unwrap_or_default().replace(['/', '\\'], "_");
            self.prompt(Asking::SaveFile(of, row.place), &name);
        }
    }
}

impl App {
    /// Go back one level of what the mode knows nothing of: what is offered
    /// for a word, then the page shown. Returns whether there was either; if
    /// not, the level is the input machine's.
    pub(super) fn escape_above(&mut self) -> bool {
        self.leave_word()
            || self.focus.overlays().next().is_none()
                && self.focus.chord().is_none()
                && self.back_destination()
    }

    /// Run `action` when it is for what stands over the panes: a dialog, or
    /// the page shown. Returns whether it was.
    fn act_above(&mut self, action: Action) -> bool {
        if self.focus.overlays().next().is_some() {
            return self.act_in_overlay(action);
        }
        match action {
            Action::CloseTab => self.close_destination(),
            Action::Search => {
                let Some(destination) = self.destination_mut() else {
                    return false;
                };
                destination.view.search();
                self.own_keys();
                true
            }
            action => self.act_in_destination(action),
        }
    }

    pub(super) fn act(&mut self, action: Action) {
        if action == Action::Escape {
            if !self.escape_above() {
                if let Some(back) = self.focus.go_back(&self.snapshot()) {
                    self.went(back);
                }
            }
            return;
        }
        if self.act_above(action) {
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
        if self.complete(action) {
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
            Action::FocusLast => self.focus_last(),
            Action::SplitRight => self.split(Side::Right),
            Action::SplitDown => self.split(Side::Down),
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
                    .map_or_default(|workspace| workspace.session().revision());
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
                    step: RESIZE_STEP,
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

            Action::GoToTab => self.go_to_numbered_tab(),
            Action::NextTab => self.next_tab(1),
            Action::PreviousTab => self.next_tab(-1),
            Action::HomeTab => self.go_to_tab(TabKey::Home),
            Action::OpenTab => {
                let open: Vec<TabKey> = self
                    .workspace()
                    .map_or_default(|workspace| workspace.session().tabs().collect());
                let rows = places::communities(&self.store, &open);
                self.pick(asking::OPEN_COMMUNITY, rows);
            }
            Action::CloseTab => {
                if let Some(community) = self.community_here() {
                    self.change(Change::Session(Op::CloseTab(community)));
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
                self.pick(asking::GO_TO_SESSION, rows);
            }
            Action::NextSession => self.next_session(1),
            Action::PreviousSession => self.next_session(-1),
            Action::NewSession => self.prompt(Asking::NewSession, ""),
            Action::RenameSession => {
                let name = self
                    .workspace()
                    .map_or_default(|workspace| workspace.session().name().as_str().to_owned());
                self.prompt(Asking::RenameSession, &name);
            }
            Action::DeleteSession => {
                let id = self.workspace().map(|held| held.session().id().clone());
                if let Some(session) = id {
                    let request = WorkspaceRequest::Delete { session };
                    self.ask(IpcRequest::Workspace(request), After::Nothing);
                }
            }
            Action::ReopenSession => self.reopen_session(),
            Action::Detach => self.quit = true,

            Action::GoTo => self.pick_place(),
            Action::FindMessage => self.prompt(Asking::Everywhere, ""),
            Action::LastPicker => match self.last_picker.take() {
                Some(picker) => self.focus.open(picker),
                None => self.pick_place(),
            },
            Action::Palette | Action::Help => {
                let title = if action == Action::Help {
                    asking::ALL_KEYS
                } else {
                    asking::COMMAND_LIST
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
                if let Some(community) = self.community_here() {
                    self.open(Target::Members { community }, false);
                }
            }
            Action::People => self.show(Page::People),
            Action::UseLink => self.prompt(Asking::Link, ""),
            Action::NewGroup => self.gather(),
            Action::NewCommunity => self.prompt(Asking::Community, ""),
            Action::InviteSomeone => {
                if let Some(community) = self.community_here() {
                    self.invite(community.into());
                }
            }
            Action::Servers => self.show(Page::Servers),
            Action::Profile => self.profile(),
            Action::ActiveProfile => self.show(Page::Profile),
            Action::Settings => self.show(Page::Settings),
            Action::Shortcuts => self.pick_shortcuts(),
            Action::PanelStyle | Action::Motion => self.pick_preference(action),
            Action::Connection => self.show(Page::Connection),
            Action::AboutCommunity => {
                if let Some(community) = self.community_here() {
                    self.show(Page::Community(community.into()));
                }
            }
            Action::AboutConversation => self.about_conversation(),
            Action::Themes => self.pick_theme(),
            Action::SwitchChrome => self.switch_chrome(),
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
            Action::NextMatch => self.next_match(true),
            Action::PreviousMatch => self.next_match(false),
            Action::Reply => self.reply(state.in_thread),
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
            Action::EditLast => self.edit_last(),
            Action::Copy => self.copy_selection(),
            Action::PlainView => self.plain_view(),
            Action::OpenLink => self.open_link(),
            Action::SelectLeft => self.select_inside(Step::Left),
            Action::SelectRight => self.select_inside(Step::Right),
            Action::SelectWordLeft => self.select_inside(Step::WordLeft),
            Action::SelectWordRight => self.select_inside(Step::WordRight),
            Action::SelectOtherEnd => self.select_inside(Step::OtherEnd),
            Action::ClearDraft => {
                if let Some(of) = self.conversation() {
                    self.prompt(Asking::ClearDraft(of), "");
                }
            }
            Action::RecallOlder | Action::RecallNewer => {
                if let Some(of) = self.conversation() {
                    let wanted = self.composers.recall(&of, action == Action::RecallOlder);
                    self.want(wanted);
                    self.tell_typing();
                }
            }
            Action::Reveal => self.on_timeline(Timeline::reveal),
            Action::Download => self.download(),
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
            // Done above, where there is something to complete.
            Action::Complete => self.say(Level::Info, composer::NOTHING_TO_COMPLETE),
            Action::AlsoToChannel => {
                if let Some(of) = self.conversation() {
                    self.composers.toggle_channel(&of);
                }
            }
            Action::Attach => match self.conversation() {
                Some(of @ ConversationRef::Channel { .. }) => self.prompt(Asking::Attach(of), ""),
                _ => self.say(Level::Info, asking::FILES_IN_CHANNELS),
            },

            Action::JoinVoice => self.join_voice(),
            Action::LeaveVoice => self.ask(IpcRequest::VoiceLeave, After::Voice(None)),
            Action::Mute | Action::Deafen => self.toggle_voice(action),

            Action::WindowMode => self.focus.enter(Mode::Window),
            Action::SelectMode => {
                self.select(true);
                self.focus.enter(Mode::Select);
            }
            Action::Redraw => self.redraw = true,
            Action::Reconnect => self.attached.step(rekindle_client::attach::Event::Retry),
            Action::Lock => self.ask(IpcRequest::from(rekindle_ipc::protocol::identity::Lock), After::Nothing),
            Action::ChangeKey => self.say(Level::Info, asking::CHOOSE_ACTION_FIRST),
            Action::NextSection | Action::PreviousSection => {
                self.say(Level::Info, refusal::NO_OTHER_SECTION);
            }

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
        self.focus
            .open(Over::Prompt(Box::new(Prompt::new(asking, text))));
    }
}
