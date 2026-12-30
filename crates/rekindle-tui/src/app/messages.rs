//! What is done with the messages of the focused conversation: selecting,
//! copying, the plain view, and what is asked of the Host about them.

use super::App;
use crate::input::action::Action;
use crate::input::mode::Mode;
use crate::jobs::After;
use crate::overlay::toast::Level;
use crate::pane::requests::requests;
use crate::pane::timeline::{NotInside, Step, Timeline};
use crate::store::conversation::Conversation;
use crate::store::message::Message;
use crate::words::refusal;

impl App {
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
    pub(super) fn selection(&mut self) -> Vec<Message> {
        let mut selected = Vec::new();
        self.on_timeline(|timeline, held| {
            selected = timeline.selection(held).into_iter().cloned().collect();
        });
        selected
    }

    pub(super) fn copy_selection(&mut self) {
        let mut said = Vec::new();
        self.on_timeline(|timeline, held| said = timeline.selected_text(held));
        self.copy(&said.join("\n"));
        self.end_selection();
    }

    /// Move an end of the selection inside the one message selected. Begin
    /// selecting when nothing is: the message under the cursor is the one.
    pub(super) fn select_inside(&mut self, step: Step) {
        if self.focus.mode() != Mode::Select {
            self.select(true);
            self.focus.enter(Mode::Select);
        }
        let mut moved = Ok(());
        self.on_timeline(|timeline, held| moved = timeline.select_inside(step, held));
        match moved {
            Ok(()) => {}
            Err(NotInside::NotOne) => self.say(Level::Info, refusal::NOT_ONE_MESSAGE),
            Err(NotInside::NoText) => self.say(Level::Info, refusal::NO_TEXT),
        }
    }

    /// The conversation as plain text, for the terminal's own screen: every
    /// message held up to the last one on screen, so that it ends where
    /// the reader is. Each line is whole, with nothing of ours around it.
    pub(super) fn plain_view(&mut self) {
        let Some(of) = self.conversation() else {
            return;
        };
        let mut said = Vec::new();
        self.on_timeline(|timeline, held| {
            let last = timeline.last_shown().cloned();
            for row in held.rows().filter(|row| row.is_message()) {
                if last.as_ref().is_some_and(|last| row.place > *last) {
                    break;
                }
                if let Some(text) = timeline.text(row) {
                    said.push((row.author.clone(), text.to_owned()));
                }
            }
        });
        let mut lines: Vec<String> = Vec::new();
        for (author, text) in said {
            lines.push(self.store.author(&of, &author).as_str().to_owned());
            lines.extend(text.lines().map(str::to_owned));
            lines.push(String::new());
        }
        self.plain = Some(lines.join("\n"));
        self.frames.soon();
    }

    fn end_selection(&mut self) {
        if self.focus.mode() == Mode::Select {
            self.select(false);
            self.focus.enter(Mode::Normal);
        }
    }

    pub(super) fn on_messages(&mut self, action: Action) {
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

    pub(super) fn edit_message(&mut self, row: &Message) {
        if let (Some(of), Some(id), Some(text)) = (self.conversation(), &row.id, row.text()) {
            self.composers.change(&of, id.clone(), text.as_str());
            self.focus.enter(Mode::Insert);
        }
    }
}
