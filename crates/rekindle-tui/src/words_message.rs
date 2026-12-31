pub const NEW: &str = "new";
pub const UNLOADED_MESSAGE: &str = "a message that is not loaded";
pub const A_FILE: &str = "[file]";
pub const NO_PICTURE: &str = "The picture is not shown";
pub const PICTURE_TOO_LARGE: &str = "it is too large a file";
pub const PICTURE_NOT_HERE: &str = "the file is no longer where it was saved";
pub const PICTURE_UNREADABLE: &str = "it could not be read as the picture it says it is";
pub const SAVED: &str = ", saved";
pub const POLL: &str = "[poll]";
pub const CLOSED: &str = " (closed)";
pub const THREAD: &str = "thread";
pub const ONE_REPLY: &str = "1 reply";
pub const REPLIES: &str = "replies";
pub const LAST: &str = "last";
pub const AWAITING_KEY: &str = "waiting for a key";
pub const SENDING: &str = "sending";
pub const NOT_SENT: &str = "not sent";
pub const SEND_FAILED: &str = "Failed";
pub const PINNED: &str = "pinned";
pub const FORWARDED_FROM: &str = "forwarded from";
pub const REPLIED_IN: &str = "replied in";
pub const A_THREAD: &str = "a thread";
pub const WAITING_FOR_KEY: &str = "Waiting for the key";
pub const UNDECRYPTABLE: &str = "This message could not be decrypted.";
pub const HERE: &str = "here";
pub const NOBODY_IN_ROOM: &str = "Nobody is in this room";
pub const DEAFENED: &str = " (deafened)";
pub const MUTED: &str = " (muted)";
pub const SPEAKING: &str = " (speaking)";
pub const ACCEPT_INVITE: &str = "Accept the invite to write here";
pub const NOT_A_MEMBER: &str = "You are no longer in this community";

/// A gap in what `who` wrote.
#[must_use]
pub fn gap(who: &str) -> String {
    format!("Some messages by {who} may be missing here")
}

/// Who is typing, by the `names` the Host gave. Ends in a space: a rule
/// follows it.
#[must_use]
pub fn typing(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => format!("{one} is typing "),
        [one, two] => format!("{one} and {two} are typing "),
        [_, _, ..] => format!("{} people are typing ", names.len()),
    }
}
