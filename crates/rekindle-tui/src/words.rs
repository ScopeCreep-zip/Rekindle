//! Every sentence this client says of its own, by name. Drawing and acting
//! code names a sentence here and writes none, so that one thing is said
//! one way everywhere, to a person and to an agent alike.
//!
//! What is said in a notice or a footer is a line and ends without a full
//! stop. What stands in a pane in place of its content is a sentence and
//! ends with one. Nothing here holds a name, a key or any text somebody
//! wrote.

/// Something asked for whose outcome is said.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Act {
    Send,
    OpenLink,
    Copy,
    JoinVoice,
    LeaveVoice,
    Unlock,
    /// Anything else: said without naming it.
    Other,
}

/// The five moments an act has words for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Moment {
    UnderWay,
    Worked,
    /// The Host said no. Its reason follows these words.
    Refused,
    /// It stopped with no answer and is known not to have been done.
    BrokeOff,
    /// It stopped with no answer and may have been done.
    NotKnown,
}

impl Act {
    /// What is said of this act at `moment`.
    #[must_use]
    pub const fn at(self, moment: Moment) -> &'static str {
        match moment {
            Moment::UnderWay => match self {
                Self::Send => "Sending",
                Self::OpenLink => "Opening the link",
                Self::Copy => "Copying",
                Self::JoinVoice => "Joining",
                Self::LeaveVoice => "Leaving",
                Self::Unlock => "Unlocking",
                Self::Other => "Working",
            },
            Moment::Worked => match self {
                Self::Send => "Sent",
                Self::OpenLink => "Opened in your browser",
                Self::Copy => "Copied",
                Self::JoinVoice => "Joined",
                Self::LeaveVoice => "Left",
                Self::Unlock => "Unlocked",
                Self::Other => "Done",
            },
            Moment::Refused => match self {
                Self::Send => "Not sent",
                Self::OpenLink => "Not opened",
                Self::Copy => "Could not copy",
                Self::JoinVoice => "Not joined",
                Self::LeaveVoice => "Still in the room",
                Self::Unlock => "Not unlocked",
                Self::Other => "Not done",
            },
            Moment::BrokeOff => match self {
                Self::Send => "Sending stopped before anything was sent",
                Self::OpenLink => "No browser could be opened from here",
                Self::Copy => "No clipboard here",
                Self::JoinVoice => "Joining stopped before you were in the room",
                Self::LeaveVoice => "Leaving stopped while you were in the room",
                Self::Unlock => "Unlocking stopped before it was tried",
                Self::Other => "It stopped before it was done",
            },
            Moment::NotKnown => match self {
                Self::Send => "It is not known whether it was sent",
                Self::OpenLink => "It is not known whether the link was opened",
                Self::Copy => "It is not known whether it was copied",
                Self::JoinVoice => "It is not known whether you joined",
                Self::LeaveVoice => "It is not known whether you left",
                Self::Unlock => "It is not known whether it was unlocked",
                Self::Other => "It is not known whether that was done",
            },
        }
    }
}

/// `label` as it stands by itself in a list. Beside its key, in a line of
/// others, a label is written small.
#[must_use]
pub fn sentence(label: &str) -> String {
    let mut characters = label.chars();
    characters
        .next()
        .map_or_default(|first| first.to_uppercase().chain(characters).collect::<String>())
}

/// Why an action cannot run now.
#[path = "words_refusal.rs"]
pub mod refusal;

/// What a pane says in place of what it cannot show, or has none of.
#[path = "words_standing.rs"]
pub mod standing;

/// What stands among and under messages, and beside a conversation.
#[path = "words_message.rs"]
pub mod message;

/// What a notice says of something that happened. The names are other
/// people's: whoever shows the sentence makes it inert.
#[path = "words_news.rs"]
pub mod news;

/// What a question asks, and what choosing says.
#[path = "words_asking.rs"]
pub mod asking;

/// What seeing and changing shortcuts says.
#[path = "words_shortcuts.rs"]
pub mod shortcuts;

/// What is said of the local service and of restarting it.
#[path = "words_service.rs"]
pub mod service;

/// What a search of every conversation found.
#[path = "words_finding.rs"]
pub mod finding;

/// What the composer says of itself.
#[path = "words_composer.rs"]
pub mod composer;

/// What is drawn when there is no session to draw.
#[path = "words_outside.rs"]
pub mod outside;

/// What is shown over the panes.
#[path = "words_overlay.rs"]
pub mod overlay;

/// What the rows around the panes say.
#[path = "words_shell.rs"]
pub mod shell;

/// The sidebar's own rows and marks.
#[path = "words_sidebar.rs"]
pub mod sidebar;

/// Why "next that needs you" went where it went.
#[path = "words_attention.rs"]
pub mod attention;

/// Where there is no pane to go to.
#[path = "words_edge.rs"]
pub mod edge;

/// Where copied text went, and why it went nowhere.
#[path = "words_copying.rs"]
pub mod copying;

/// What is said when something did not arrive.
#[path = "words_fault.rs"]
pub mod fault;

#[cfg(test)]
#[path = "words_tests.rs"]
mod tests;
