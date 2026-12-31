pub const NOTHING_SENT: &str = "Nothing was sent from here yet";
pub const CHANGE_MESSAGE: &str = "Change your message";
pub const WRITE_HERE: &str = "Write here";
pub const NOTHING_SAID: &str = "Nothing has been said here yet.";
pub const ALSO_TO_CHANNEL: &str = "also to channel";

pub const NOTHING_TO_COMPLETE: &str = "Nothing to complete. Begin with @, # or :";

/// What the word being written can become.
#[must_use]
pub const fn offered(kind: crate::pane::completion::Kind) -> &'static str {
    use crate::pane::completion::Kind;
    match kind {
        Kind::Member => "Members",
        Kind::Channel => "Channels",
        Kind::Emoji => "Emoji",
    }
}

/// How long what is written is, against the most a message holds.
#[must_use]
pub fn length(now: impl std::fmt::Display, most: impl std::fmt::Display) -> String {
    format!("{now} of {most}")
}

#[must_use]
pub fn too_long(over: impl std::fmt::Display, most: impl std::fmt::Display) -> String {
    format!("This is {over} characters too long. A message holds {most}")
}

#[must_use]
pub fn reply(where_to: &str) -> String {
    format!("Reply {where_to}")
}

#[must_use]
pub fn message(where_to: &str) -> String {
    format!("Message {where_to}")
}
