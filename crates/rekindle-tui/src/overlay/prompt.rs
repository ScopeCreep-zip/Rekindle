//! One question answered with one line of text.

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use rekindle_types::history_place::HistoryPlace;
use rekindle_types::subscription_events::ConversationRef;

use super::{framed, input_line};
use crate::input::action::Action;
use crate::pane::editor::Field;
use crate::theme::ThemeManager;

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
}

impl Asking {
    const fn title(&self) -> &'static str {
        match self {
            Self::Search => "Search this conversation",
            Self::NewSession => "Name the new session",
            Self::RenameSession => "Rename this session",
            Self::React(..) => "React with",
            Self::SaveFile(..) => "Save the file as",
            Self::Attach(_) => "Send the file at",
            Self::Post(_) => "New post: title | text",
            Self::Key(_) => "New key, such as ctrl-x or space f",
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

    pub fn draw(&self, theme: &ThemeManager, area: Rect, buffer: &mut Buffer) -> Option<Position> {
        let inside = framed(self.asking.title(), "", theme, area, buffer);
        input_line("> ", &self.field.text, theme, inside, buffer)
    }
}
