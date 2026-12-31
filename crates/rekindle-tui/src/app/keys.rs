//! What comes in from the terminal and from readers of the tree: keys,
//! pastes, the pointer, and requests for a node.

use crossterm::event::{Event as Input, MouseButton, MouseEvent, MouseEventKind};
use terminput::{KeyEvent, KeyEventKind};
use tokio::time::Instant;

use super::App;
use crate::a11y::door::{Admitted, DoorAnswer, Refusal, Request};
use crate::a11y::Asked;
use crate::input::action::Action;
use crate::input::key::{from_terminal, pressed, Key};
use crate::input::mode::{Back, Mode, Pressed};
use crate::input::paste::Input as Typed;
use crate::jobs::After;
use crate::overlay::toast::Level;
use crate::overlay::Over;
use crate::view::Reveal;

/// How far a turn of the wheel sideways slides the panes, in cells.
const SLIDE: i16 = 6;

/// The most times a count runs one action. A slip of the hand on the digits
/// costs a moment, not a minute.
const MOST_TIMES: u32 = 1_000;

impl App {
    pub(super) fn input(&mut self, event: Input) {
        self.frames.soon();
        match event {
            Input::Key(key) => match from_terminal(key) {
                Some(key) if key.kind == KeyEventKind::Release => {}
                Some(key) if self.marks_pastes => self.key(key),
                Some(key) => {
                    for typed in self.burst.press(key, Instant::now()) {
                        self.typed(typed);
                    }
                }
                None => {}
            },
            Input::Paste(text) => self.paste(&text),
            Input::Mouse(mouse) => self.mouse(mouse),
            Input::FocusGained => (self.watched, self.window) = (true, Some(true)),
            Input::FocusLost => (self.watched, self.window) = (false, Some(false)),
            Input::Resize(..) => {}
        }
    }

    /// Resolve semantic ownership before selecting or activating a target.
    pub(super) fn asked(&mut self, asked: Asked) {
        self.frames.soon();
        if let Asked::Activate(node) | Asked::Focus(node) = &asked {
            if self.sheet_open() {
                let target = self
                    .published
                    .key(*node)
                    .and_then(crate::overlay::sheet::Sheet::named);
                if let Some(target) = target {
                    if matches!(asked, Asked::Activate(_)) {
                        self.sheet_activate(target);
                    } else {
                        self.sheet.focus(target, &self.snapshot());
                    }
                }
                return;
            }
            if let Some(found) = self.focus_overlay_node(*node) {
                if !found {
                    self.say(Level::Info, crate::words::asking::NOT_ON_SCREEN);
                } else if matches!(asked, Asked::Activate(_))
                    && self.published.role(*node) != Some(crate::a11y::Role::Composer)
                {
                    self.act(Action::Accept);
                }
                return;
            }
        }
        match asked {
            Asked::Activate(node) | Asked::Focus(node) => {
                let activate = matches!(asked, Asked::Activate(_));
                if !self.focus_surface_node(node) {
                    self.say(Level::Info, crate::words::asking::NOT_ON_SCREEN);
                } else if activate {
                    self.activate_surface_node(node);
                }
            }
            Asked::Request(request, answer) => {
                let made_at = self.published.revision();
                match self.admit(&request) {
                    Ok(()) => self.answering.push((answer, made_at)),
                    // Whoever asked may be gone: then nobody is refused.
                    Err(refusal) => drop(answer.send(DoorAnswer::Refused(refusal))),
                }
            }
        }
    }

    fn surface_owner(&self, node: crate::a11y::NodeId) -> Option<crate::shell::Hit> {
        self.published
            .ancestry(node)
            .find_map(|owner| self.screen.named(self.published.key(owner)?).cloned())
    }

    fn focus_surface_node(&mut self, node: crate::a11y::NodeId) -> bool {
        use crate::a11y::Role;
        use crate::shell::Hit;

        if matches!(
            self.surface_owner(node),
            Some(Hit::Tab(_) | Hit::Destination(_))
        ) {
            return true;
        }
        if self.is_offer(node) {
            return self.focus_offer(node);
        }
        if self.focus.chord().is_some()
            || self.focus.overlays().next().is_some()
            || self.published.place(node).is_none()
        {
            return false;
        }
        let Some(role) = self.published.role(node) else {
            return false;
        };
        let Some(key) = self.published.key(node).map(str::to_owned) else {
            return false;
        };
        match self.surface_owner(node) {
            Some(Hit::DestinationContent) => {
                let Some(destination) = self.destination_mut() else {
                    return false;
                };
                // A panel is gone to by its name, as a row is.
                if matches!(role, Role::Item | Role::List) && !destination.view.focus_named(&key) {
                    return false;
                }
                if role == Role::Composer {
                    destination.view.search();
                }
                self.own_keys();
            }
            Some(Hit::Sidebar) => {
                let rows = self.sidebar_rows();
                let Some((_, view)) = self.here() else {
                    return false;
                };
                if role == Role::Item && !view.sidebar().focus_named(&key, &rows) {
                    return false;
                }
                view.in_sidebar = true;
            }
            Some(Hit::Pane(id)) => {
                self.go_to_pane(id);
                match role {
                    Role::Message => {
                        let Some((_, view)) = self.here() else {
                            return false;
                        };
                        if !view.pane(id).timeline.focus_named(&key) {
                            return false;
                        }
                        self.focus.enter(Mode::Normal);
                    }
                    Role::Composer => self.focus.enter(Mode::Insert),
                    Role::Item => {
                        let Some(pane) = self.focused() else {
                            return false;
                        };
                        let rows = crate::pane::rows(&pane.target, &self.store);
                        let Some((_, view)) = self.here() else {
                            return false;
                        };
                        if !view.pane(id).list.focus_named(&key, &rows) {
                            return false;
                        }
                    }
                    Role::Pane => {}
                    _ => return false,
                }
            }
            Some(Hit::Session(_) | Hit::Tab(_) | Hit::Dock(_) | Hit::OpenTab) => {}
            _ => return false,
        }
        true
    }

    fn activate_surface_node(&mut self, node: crate::a11y::NodeId) {
        use crate::shell::Hit;
        let role = self.published.role(node);
        if self.is_offer(node) {
            if role == Some(crate::a11y::Role::Item) {
                self.complete(Action::Complete);
            }
            return;
        }
        match self.surface_owner(node) {
            Some(Hit::Session(session)) => {
                self.leave();
                self.switch_destination(None);
                self.attached
                    .step(rekindle_client::attach::Event::Show(session));
            }
            Some(Hit::Tab(tab)) => self.go_to_tab(tab),
            Some(Hit::Destination(page)) => self.activate_destination(&page),
            // A panel does nothing itself: activating it gives it the keys.
            Some(Hit::DestinationContent) if role != Some(crate::a11y::Role::List) => {
                self.act(Action::Accept);
            }
            Some(Hit::Dock(pane)) => self.go_to_pane(pane),
            Some(Hit::OpenTab) => self.act(Action::OpenTab),
            Some(Hit::Sidebar | Hit::Pane(_)) if role == Some(crate::a11y::Role::Item) => {
                self.act(Action::Open);
            }
            _ => {}
        }
    }

    /// Dialog controls are selected by identity without executing them.
    fn focus_overlay_node(&mut self, node: crate::a11y::NodeId) -> Option<bool> {
        if matches!(
            self.surface_owner(node),
            Some(crate::shell::Hit::Tab(_) | crate::shell::Hit::Destination(_))
        ) {
            return None;
        }
        if self.focus.chord().is_some() {
            return None;
        }
        let owner = self
            .published
            .ancestry(node)
            .find(|ancestor| self.published.role(*ancestor) == Some(crate::a11y::Role::Dialog));
        if self.focus.overlays().next().is_some()
            && !owner.is_some_and(|owner| self.published.owns_focus(owner))
        {
            return Some(false);
        }
        let over = self.focus.top()?;
        let found = match self.published.role(node) {
            Some(crate::a11y::Role::Dialog) => true,
            Some(crate::a11y::Role::Composer) => match over {
                Over::Review(review) => self
                    .published
                    .key(node)
                    .is_some_and(|key| review.focus_named(key)),
                _ => true,
            },
            Some(crate::a11y::Role::Item) => {
                self.published.key(node).is_some_and(|key| match over {
                    Over::Picker(picker) => picker.listing.focus_named(key),
                    Over::Review(review) => review.focus_named(key),
                    Over::Prompt(_) | Over::Labels(_) => false,
                })
            }
            _ => false,
        };
        Some(found)
    }

    /// Check `request` against the tree last shown, and do it. An action
    /// goes through the gate a key goes through, and is refused in the
    /// same words. Text goes where a paste goes: none of it runs as keys.
    fn admit(&mut self, request: &Request) -> Result<(), Refusal> {
        match self.published.check(request)? {
            Admitted::Text(text) => self.paste(&text),
            Admitted::Act { node, action } => {
                let action = Action::from_name(action).ok_or_else(|| Refusal::NotOffered {
                    offered: Vec::new(),
                })?;
                if self.sheet_open() {
                    let target = self
                        .published
                        .key(node)
                        .and_then(crate::overlay::sheet::Sheet::named);
                    if let Some(target) = target {
                        if let crate::overlay::sheet::Target::Run(run) = target {
                            if let Some(why) = run.refusal(&self.snapshot()) {
                                return Err(Refusal::Action(why.to_owned()));
                            }
                        }
                        self.sheet_activate(target);
                        return Ok(());
                    }
                    if self.sheet_action(action) {
                        return Ok(());
                    }
                    self.focus.go_back(&self.snapshot());
                } else if self.focus.chord().is_some() {
                    if action == Action::Escape {
                        self.act(action);
                        return Ok(());
                    }
                    self.focus.go_back(&self.snapshot());
                } else {
                    match self.focus_overlay_node(node) {
                        Some(false) => return Err(Refusal::NoSuchNode),
                        Some(true) => {
                            self.act(if action == Action::Open {
                                Action::Accept
                            } else {
                                action
                            });
                            return Ok(());
                        }
                        None => {
                            if !self.focus_surface_node(node) {
                                return Err(Refusal::NoSuchNode);
                            }
                            if action == Action::Open
                                && (self.published.role(node) == Some(crate::a11y::Role::Tab)
                                    || self.is_offer(node))
                            {
                                self.activate_surface_node(node);
                                return Ok(());
                            }
                            if action == Action::CloseTab {
                                if let Some(crate::shell::Hit::Destination(page)) =
                                    self.surface_owner(node)
                                {
                                    self.close_tab_of(&page);
                                    return Ok(());
                                }
                            }
                        }
                    }
                }
                if let Some(why) = action.refusal(&self.snapshot()) {
                    return Err(Refusal::Action(why.to_owned()));
                }
                self.act(action);
            }
        }
        Ok(())
    }

    /// Answer every request that was acted on, now that the frame after it
    /// is drawn: done at the revision that shows it, or unchanged.
    pub(super) fn answer_requests(&mut self) {
        let now = self.published.revision();
        for (answer, made_at) in self.answering.drain(..) {
            let said = if now == made_at {
                DoorAnswer::Unchanged
            } else {
                DoorAnswer::Done { revision: now }
            };
            // Whoever asked may be gone.
            drop(answer.send(said));
        }
    }

    pub(super) fn typed(&mut self, typed: Typed) {
        self.frames.soon();
        match typed {
            Typed::Key(key) => self.key(key),
            Typed::Paste(text) => self.paste(&text),
        }
    }

    /// A paste is text, whatever the mode: none of it runs as keys.
    fn paste(&mut self, text: &str) {
        if self.focus.chord().is_some() {
            return;
        }
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        if self.is_locked() {
            self.login.insert(&text);
        } else if let Some(over) = self.focus.top() {
            over.insert(&text);
        } else if let Some(destination) = self.destination_mut() {
            destination.view.insert(&text);
            self.own_keys();
        } else if self.snapshot().writable {
            self.focus.enter(Mode::Insert);
            self.write(&text);
        }
    }

    fn key(&mut self, event: KeyEvent) {
        let Some(key) = pressed(event) else {
            return;
        };
        if self.is_locked() {
            if Key::parse("ctrl-c") == Some(key) {
                self.quit = true;
            } else if let (Some(unlock), Some(client)) =
                (self.login.key(event), self.attached.link())
            {
                self.jobs.ask(client, unlock, After::Unlock);
            }
            return;
        }
        if self.sheet_key(key) {
            return;
        }
        self.own_keys();
        if key == Key::ESC && self.escape_above() {
            return;
        }
        if self.focus.chord().is_some() && Key::parse("pagedown") == Some(key) {
            self.menu_page = self.menu_page.saturating_add(1);
            return;
        }
        if self.focus.chord().is_some() && Key::parse("pageup") == Some(key) {
            self.menu_page = self.menu_page.saturating_sub(1);
            return;
        }
        self.menu_page = 0;
        if let Some((_, view)) = self.here() {
            // A pane just gone to is still to be shown whole.
            if view.reveal == Reveal::No {
                view.reveal = Reveal::IfHidden;
            }
        }
        let state = self.snapshot();
        let nothing_open = self.focus.back(&state).is_none();
        match self.focus.press(key, &self.keymap, &state, Instant::now()) {
            Pressed::Run(action) => {
                // A count runs a movement that many times; anything else
                // runs once, whatever was typed before it.
                let count = self.focus.take_count();
                let times = match count {
                    Some(count) if Self::counted(action) => count.min(MOST_TIMES),
                    Some(_) | None => 1,
                };
                // An action that is not repeated may read a number: the
                // count typed before it, else the digit on its own key.
                self.number = count
                    .or_else(|| key.numeral())
                    .filter(|_| !Self::counted(action));
                for _ in 0..times {
                    self.act(action);
                }
                self.number = None;
            }
            Pressed::Went(back) => self.went(back),
            Pressed::Pending => {
                if self.sheet_open() {
                    self.sheet = crate::overlay::sheet::Sheet::new(!self.config.animations);
                }
                if key == Key::ESC && nothing_open {
                    self.toasts.dismiss();
                }
                if let Some(chord) = self.focus.chord() {
                    self.frames.at(chord.shown_from());
                }
            }
            Pressed::Unbound(key) => self.text(key),
        }
    }

    /// Whether a count typed before `action` runs it that many times.
    const fn counted(action: Action) -> bool {
        matches!(
            action,
            Action::Next
                | Action::Previous
                | Action::HalfPageDown
                | Action::HalfPageUp
                | Action::PageDown
                | Action::PageUp
                | Action::NextMatch
                | Action::PreviousMatch
                | Action::NextTab
                | Action::PreviousTab
                | Action::ResizeLeft
                | Action::ResizeDown
                | Action::ResizeUp
                | Action::ResizeRight
                | Action::CharacterLeft
                | Action::CharacterRight
                | Action::WordLeft
                | Action::WordRight
                | Action::RecallOlder
                | Action::RecallNewer
        )
    }

    /// A key that runs nothing is text where text is taken.
    fn text(&mut self, key: Key) {
        let Some(typed) = key.text() else {
            return;
        };
        let label = match self.focus.top() {
            Some(Over::Labels(labels)) => labels.pane(typed),
            Some(over) => {
                over.insert(typed.encode_utf8(&mut [0; 4]));
                return;
            }
            None => {
                if let Some(destination) = self.destination_mut() {
                    if destination.view.searching() {
                        destination.view.insert(typed.encode_utf8(&mut [0; 4]));
                    }
                    return;
                }
                if self.focus.mode() == Mode::Insert {
                    self.write(typed.encode_utf8(&mut [0; 4]));
                }
                return;
            }
        };
        if let Some(pane) = label {
            self.focus.close();
            self.go_to_pane(pane);
        }
    }

    /// Escape went back one level; the pane does its part of it.
    pub(super) fn went(&mut self, back: Back) {
        match back {
            Back::CloseLayer => match self.focus.take_left() {
                Some(Over::Review(review)) => self.cancel_review(*review),
                Some(picker @ Over::Picker(_)) => self.last_picker = Some(picker),
                Some(Over::Prompt(mut prompt)) => {
                    if let Some(picker) = prompt.return_picker.take() {
                        self.restore_shortcuts(picker);
                    }
                }
                Some(Over::Labels(_)) | None => {}
            },
            Back::EndSelection => self.select(false),
            Back::CancelReply => {
                if let Some(of) = self.conversation() {
                    let wanted = self.composers.cancel(&of);
                    self.want(wanted);
                }
            }
            Back::EndSearch => self.on_timeline(|timeline, _| timeline.search(None)),
            Back::LeaveInsert | Back::LeaveWindow => {}
        }
    }

    fn mouse(&mut self, mouse: MouseEvent) {
        let cell = (mouse.column, mouse.row);
        match mouse.kind {
            MouseEventKind::ScrollDown => self.scroll(cell, Action::Next),
            MouseEventKind::ScrollUp => self.scroll(cell, Action::Previous),
            MouseEventKind::Down(MouseButton::Left) => self.click(cell),
            MouseEventKind::ScrollLeft => self.slide(-SLIDE),
            MouseEventKind::ScrollRight => self.slide(SLIDE),
            MouseEventKind::Up(MouseButton::Left) => self.release(cell),
            _ => {}
        }
    }
}
