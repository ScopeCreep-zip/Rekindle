//! One question answered with one line of text.

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use rekindle_types::history_place::HistoryPlace;
use rekindle_types::subscription_events::ConversationRef;

use super::{framed, input_line};
use crate::a11y::{Node, Role};
use crate::input::action::Action;
use crate::pane::editor::Field;
use crate::tokens::{Glyph, Theme};
use crate::words::asking as words;

/// What the answer is for.
#[derive(Debug, Clone)]
pub enum Asking {
    Search,
    NewSession,
    RenameSession,
    /// An emoji for the message at this place.
    React(ConversationRef, HistoryPlace),
    /// Where to save the file of the message at this place.
    SaveFile(ConversationRef, HistoryPlace),
    /// A file to send.
    Attach(ConversationRef),
    /// A new post in this forum, its title and its text.
    Post(ConversationRef),
    /// Another key for this action.
    Key(Action),
    /// Whether to throw away what is written in this conversation. Only
    /// `y` is yes; everything else, and nothing, is no.
    ClearDraft(ConversationRef),
}

impl Asking {
    const fn title(&self) -> &'static str {
        match self {
            Self::Search => words::SEARCH,
            Self::NewSession => words::NEW_SESSION,
            Self::RenameSession => words::RENAME_SESSION,
            Self::React(..) => words::REACT,
            Self::SaveFile(..) => words::SAVE_FILE,
            Self::Attach(_) => words::ATTACH,
            Self::Post(_) => words::POST,
            Self::Key(_) => words::KEY,
            Self::ClearDraft(_) => words::CLEAR_DRAFT,
        }
    }
}

pub struct Prompt {
    pub asking: Asking,
    pub field: Field,
}

impl Prompt {
    #[must_use]
    pub fn new(asking: Asking, text: &str) -> Self {
        Self {
            asking,
            field: Field::holding(text),
        }
    }

    /// The question as a node, and under it the line that answers it.
    #[must_use]
    pub fn node(&self, key: String, area: Rect, focused: bool) -> Node {
        let mut answer = Node::new("answer", Role::Composer, words::ANSWER);
        answer.value = Some(self.field.text.text.clone());
        answer.focused = focused;
        let mut dialog = Node::new(key, Role::Dialog, self.asking.title()).at(area);
        dialog.actions = vec!["accept", "escape"];
        dialog.with(vec![answer])
    }

    pub fn draw(&self, theme: &Theme, area: Rect, buffer: &mut Buffer) -> Option<Position> {
        let inside = framed(self.asking.title(), "", theme, area, buffer);
        let lead = format!("{} ", theme.glyph(Glyph::Bar));
        input_line(&lead, &self.field.text, theme, inside, buffer)
    }
}
