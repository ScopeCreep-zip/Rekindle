//! One question answered with one line of text.

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use rekindle_types::history_place::HistoryPlace;
use rekindle_types::subscription_events::ConversationRef;

use super::{framed, input_line, prose};
use crate::a11y::{Node, Role};
use crate::input::action::Action;
use crate::pane::editor::Field;
use crate::tokens::{Glyph, Theme, Token};
use crate::words::asking as words;

/// What the answer is for.
#[derive(Debug, Clone)]
pub enum Asking {
    Search,
    /// Words of a message of any conversation.
    Everywhere,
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
    Key(Action, crate::input::keymap::Table),
    /// A link to add a friend or join a community with.
    Link,
    /// The name of a new group of the profile in use and these friends.
    Group(Vec<String>),
    /// Another name for the group of this id, and the name it has.
    RenameGroup(String, String),
    /// How long the messages of this conversation stay: a friend's key, or a
    /// group's id.
    Timer(String),
    /// The name of a new community.
    Community,
    /// Explicit confirmation of a local service restart.
    RestartDaemon,
    /// A failed service operation and its applicable remediation.
    ServiceError(String),
    /// Whether to throw away what is written in this conversation. Only
    /// `y` is yes; everything else, and nothing, is no.
    ClearDraft(ConversationRef),
}

impl Asking {
    fn title(&self) -> String {
        if let Self::Key(action, table) = self {
            return format!(
                "{} · {}",
                crate::words::sentence(action.label()),
                crate::words::shortcuts::scope(*table)
            );
        }
        match self {
            Self::Search => words::SEARCH,
            Self::Everywhere => words::SEARCH_EVERYWHERE,
            Self::NewSession => words::NEW_SESSION,
            Self::RenameSession => words::RENAME_SESSION,
            Self::React(..) => words::REACT,
            Self::SaveFile(..) => words::SAVE_FILE,
            Self::Attach(_) => words::ATTACH,
            Self::Post(_) => words::POST,
            Self::Key(..) => words::KEY,
            Self::Link => words::LINK,
            Self::Group(_) => words::NAME_GROUP,
            Self::RenameGroup(..) => words::RENAME_GROUP,
            Self::Timer(_) => words::TIMER,
            Self::Community => words::NAME_COMMUNITY,
            Self::RestartDaemon => crate::words::service::RESTART,
            Self::ServiceError(_) => crate::words::service::RECOVERY_FAILED,
            Self::ClearDraft(_) => words::CLEAR_DRAFT,
        }
        .to_owned()
    }
}

pub struct Prompt {
    pub id: u64,
    pub asking: Asking,
    pub field: Field,
    pub pending: bool,
    pub error: Option<String>,
    /// A selector replaced by this editor, retained without another visible dialog.
    pub return_picker: Option<Box<super::picker::Picker>>,
}

impl Prompt {
    fn title(&self) -> String {
        if self.pending && matches!(self.asking, Asking::RestartDaemon) {
            crate::words::service::RESTARTING.to_owned()
        } else {
            self.asking.title()
        }
    }

    fn service_notice(&self) -> bool {
        matches!(self.asking, Asking::ServiceError(_))
            || (self.pending && matches!(self.asking, Asking::RestartDaemon))
    }

    fn status(&self) -> &str {
        if let Asking::ServiceError(message) = &self.asking {
            return message;
        }
        if self.pending {
            if matches!(self.asking, Asking::RestartDaemon) {
                crate::words::service::RESTARTING
            } else {
                words::WAITING
            }
        } else {
            let help = match self.asking {
                Asking::Key(..) => crate::words::shortcuts::HELP,
                Asking::RestartDaemon => crate::words::service::RESTART_MEANS,
                _ => "",
            };
            self.error.as_deref().unwrap_or(help)
        }
    }

    pub fn height(&self, width: u16) -> usize {
        3 + if self.status().is_empty() {
            0
        } else {
            crate::pane::list::wrap(self.status(), usize::from(width.saturating_sub(2))).len()
        }
    }

    pub fn takes_text(&self) -> bool {
        !self.pending && !matches!(self.asking, Asking::ServiceError(_))
    }

    #[must_use]
    pub fn new(asking: Asking, text: &str) -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Self {
            id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            asking,
            field: Field::holding(text),
            pending: false,
            error: None,
            return_picker: None,
        }
    }

    /// The question as a node, and under it the line that answers it.
    #[must_use]
    pub fn node(&self, key: String, area: Rect, focused: bool) -> Node {
        if self.service_notice() {
            let mut dialog = Node::new(key, Role::Dialog, self.title()).at(area);
            dialog.value = Some(self.status().to_owned());
            dialog.focused = focused;
            dialog.actions = if self.pending {
                vec!["escape"]
            } else {
                vec!["accept", "escape"]
            };
            return dialog;
        }
        let mut answer = Node::new("answer", Role::Composer, words::ANSWER);
        answer.value = Some(self.field.text.text.clone());
        answer.focused = focused;
        answer.actions = vec!["insert"];
        let mut dialog = Node::new(key, Role::Dialog, self.title()).at(area);
        dialog.actions = if self.pending {
            vec!["escape"]
        } else {
            vec!["accept", "escape"]
        };
        if self.pending {
            dialog.value = Some(self.status().to_owned());
            answer.actions.clear();
        } else {
            dialog.value.clone_from(&self.error);
        }
        dialog.with(vec![answer])
    }

    pub fn draw(&self, theme: &Theme, area: Rect, buffer: &mut Buffer) -> Option<Position> {
        let inside = framed(&self.title(), "", theme, area, buffer);
        if self.service_notice() {
            prose(
                self.status(),
                theme.text(if self.pending {
                    Token::Body
                } else {
                    Token::Warning
                }),
                inside,
                buffer,
            );
            return None;
        }
        let lead = format!("{} ", theme.glyph(Glyph::Bar));
        let field = Rect {
            height: inside.height.min(1),
            ..inside
        };
        let status = Rect {
            y: inside.y + field.height,
            height: inside.height.saturating_sub(field.height),
            ..inside
        };
        prose(
            self.status(),
            theme.text(if self.error.is_some() {
                Token::Warning
            } else {
                Token::Muted
            }),
            status,
            buffer,
        );
        input_line(&lead, &self.field.text, theme, field, buffer).filter(|_| !self.pending)
    }
}

#[cfg(test)]
#[path = "prompt_tests.rs"]
mod tests;
