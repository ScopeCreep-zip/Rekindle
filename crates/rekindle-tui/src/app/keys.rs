//! What comes in from the terminal and from readers of the tree: keys,
//! pastes, the pointer, and requests for a node.

use crossterm::event::{Event as Input, MouseButton, MouseEvent, MouseEventKind};
use terminput::{KeyEvent, KeyEventKind};
use tokio::time::Instant;

use super::App;
use crate::a11y::door::{Admitted, Answer, Refusal, Request};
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

    /// Take what a reader of the tree asked for. A node is pressed where
    /// it is drawn, so that asking does what a press there does.
    pub(super) fn asked(&mut self, asked: Asked) {
        self.frames.soon();
        match asked {
            Asked::Activate(node) | Asked::Focus(node) => match self.published.place(node) {
                Some(cell) => self.press(cell),
                None => self.say(Level::Info, crate::words::asking::NOT_ON_SCREEN),
            },
            Asked::Request(request, answer) => {
                let made_at = self.published.revision();
                match self.admit(&request) {
                    Ok(()) => self.answering.push((answer, made_at)),
                    // Whoever asked may be gone: then nobody is refused.
                    Err(refusal) => drop(answer.send(Answer::Refused(refusal))),
                }
            }
        }
    }

    fn press(&mut self, cell: (u16, u16)) {
        self.click(cell);
        self.release(cell);
    }

    /// Check `request` against the tree last shown, and do it. An action
    /// goes through the gate a key goes through, and is refused in the
    /// same words. Text goes where a paste goes: none of it runs as keys.
    fn admit(&mut self, request: &Request) -> Result<(), Refusal> {
        match self.published.check(request)? {
            Admitted::Text(text) => self.paste(&text),
            Admitted::Act { at, action } => {
                self.press(at);
                let action = Action::from_name(action).ok_or_else(|| Refusal::NotOffered {
                    offered: Vec::new(),
                })?;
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
                Answer::Unchanged
            } else {
                Answer::Done { revision: now }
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
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        if self.is_locked() {
            self.login.insert(&text);
        } else if let Some(over) = self.focus.top() {
            over.insert(&text);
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
        if self.focus.chord().is_some() && Key::parse("pagedown") == Some(key) {
            self.menu_page += 1;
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
    fn went(&mut self, back: Back) {
        match back {
            Back::CloseLayer => match self.focus.take_left() {
                Some(Over::Review(review)) => self.cancel_review(*review),
                Some(picker @ Over::Picker(_)) => self.last_picker = Some(picker),
                Some(Over::Prompt(_) | Over::Labels(_)) | None => {}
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
