pub const SEARCH: &str = "Search this conversation";
pub const SEARCH_EVERYWHERE: &str = "Find a message in any conversation";
pub const NEW_SESSION: &str = "Name the new session";
pub const RENAME_SESSION: &str = "Rename this session";
pub const REACT: &str = "React with";
pub const SAVE_FILE: &str = "Save the file as";
pub const ATTACH: &str = "Send the file at";
pub const POST: &str = "New post: title | text";
pub const KEY: &str = "New key, such as ctrl-x or space f";
pub const CLEAR_DRAFT: &str = "Clear what you wrote? (y/N)";
pub const LINK: &str = "Paste a friend link or an invite";
pub const NAME_GROUP: &str = "Name the new group";
pub const RENAME_GROUP: &str = "Rename this group";
pub const TIMER: &str = "Messages disappear after, such as 90m or 1d 6h";
pub const NOT_A_TIMER: &str = "Write a number and s, m, h, d or w, or off";
pub const NAME_COMMUNITY: &str = "Name the new community";
pub const GATHER_WHOM: &str = "New group: who is in it";
pub const GATHER_DONE: &str = "Go on and name it";
pub const PAIRING_LINK: &str = "That link adds a device. Use it on the device to add";
pub const ASKED_FRIEND: &str = "Asked. They are a friend once they accept";
pub const ASKED_JOIN: &str = "Community joined";
pub const COMMUNITY_MADE: &str = "Community created";
pub const NOT_A_COMMUNITY: &str = "Go to a community first";
pub const NOT_CONFIRMED: &str = "Rekindle is not reached now, so this was not confirmed";
pub const NOTHING_ANSWERED: &str = "Write something first";
pub const WAITING: &str = "Waiting for Rekindle. Going back does not cancel this";
pub const GROUP_UNREADABLE: &str =
    "The group may be made: the answer could not be read. Look in DMs before making another";
pub const COMMUNITY_WAITS: &str = "The community waits for the others who create it";
pub const COMMUNITY_UNREADABLE: &str =
    "The community may be made: the answer could not be read. Look for it before making another";
pub const JOIN_WAITS: &str = "Joined. Others see it once it is published";
pub const JOIN_UNREADABLE: &str =
    "The community may be joined: the answer could not be read. Look for it before joining again";

/// A picture made of cells does not fit, and what would hold it.
#[must_use]
pub fn needs_room(columns: usize, rows: usize) -> String {
    format!("Enlarge this pane to show the complete QR code ({columns} columns × {rows} rows).")
}

/// Too few are chosen for a new group.
#[must_use]
pub fn gather_few(fewest: usize) -> String {
    format!("Choose at least {fewest} friends")
}

/// No more can be chosen for a new group.
#[must_use]
pub fn gather_many(most: usize) -> String {
    format!("A group holds at most {most} friends")
}

/// How many are chosen for a new group.
#[must_use]
pub fn gathered(count: usize) -> String {
    format!("{count} chosen")
}
pub const THIS_MESSAGE: &str = "This message";
pub const FILE_ON_ITS_WAY: &str = "The file is on its way";
pub const KEPT_DRAFT: &str = "Kept what you wrote";
pub const MESSAGE_GONE: &str = "That message is gone";
pub const POST_FORM: &str = "Write a title, then |, then the text";
pub const NOT_ON_SCREEN: &str = "That is no longer on screen";
pub const NOTHING_MATCHES: &str = "No matches. Try a shorter search.";
pub const FILTER_HINT: &str = "Type to filter";
pub const DIRECT_MESSAGE: &str = "direct message";

pub const A_GROUP: &str = "group";
pub const QUERY: &str = "Search";
pub const ANSWER: &str = "Answer";
pub const OPEN_COMMUNITY: &str = "Open a community";
pub const GO_TO_SESSION: &str = "Go to a session";
pub const ALL_KEYS: &str = "All keys";
pub const COMMAND_LIST: &str = "Commands";
pub const GO_TO: &str = "Go to";
pub const WHICH_LINK: &str = "Open which link";
pub const FILES_IN_CHANNELS: &str = "Files can only be sent in a channel";
pub const CHOOSE_ACTION_FIRST: &str = "Choose an action in the commands first";
pub const CALL_ELSEWHERE: &str = "A call is changed where it was answered";
pub const COLOURS_NOT_FOLLOWED: &str = "The terminal's new colours were not followed";
pub const THEMES: &str = "Themes";

/// Whether a theme is light or dark, in a word.
#[must_use]
pub const fn polarity(light: bool) -> &'static str {
    if light {
        "light"
    } else {
        "dark"
    }
}

/// What a theme's colours miss, said under its name where it is offered:
/// how many floors, and the first of them. Nothing for a theme that misses
/// none.
#[must_use]
pub fn theme_misses(missed: &[String]) -> Option<String> {
    match missed {
        [] => None,
        [only] => Some(format!("1 contrast exception: {only}")),
        [first, ..] => Some(format!(
            "{} contrast exceptions, the first: {first}",
            missed.len()
        )),
    }
}

/// The title of a chooser whose rows are tried on as the cursor goes.
#[must_use]
pub fn tried_on(title: &str) -> String {
    format!("{title} · Preview")
}

pub const PREVIEW_ONLY: &str = "Preview only. Save applies to this client.";

/// The look kept and the one tried on, a line each.
#[must_use]
pub fn trying(saved: &str, tried: &str) -> [String; 2] {
    [format!("Saved: {saved}"), format!("Preview: {tried}")]
}

/// A look was stored.
#[must_use]
pub const fn look_kept(look: &crate::overlay::picker::Look) -> &'static str {
    use crate::overlay::picker::Look;
    match look {
        Look::Theme(_) => "Theme saved",
        Look::Chrome(_) => "Panel style saved",
        Look::Animations(_) => "Motion saved",
    }
}

/// A preference could not be stored, and why. What was chosen is still
/// chosen, so that it can be tried again.
#[must_use]
pub fn not_kept(why: impl std::fmt::Display) -> String {
    format!("Not saved: {why}")
}

/// What is shown stays, and is not of now.
#[must_use]
pub fn not_updated(why: &str) -> String {
    format!("Not updated: {why}")
}

/// How many of a picker's rows match, and whether matching goes on.
#[must_use]
pub fn matched(
    shown: impl std::fmt::Display,
    of: impl std::fmt::Display,
    matching: bool,
) -> String {
    if matching {
        format!("{shown} of {of}, matching")
    } else {
        format!("{shown} of {of}")
    }
}

/// How what was just done is undone.
#[must_use]
pub fn undo(id: impl std::fmt::Display) -> String {
    format!("Done. To undo it: rekindle undo {id}")
}

/// How many pictures are kept decoded.
#[must_use]
pub fn pictures(kept: usize) -> String {
    format!("pictures: {kept} kept decoded")
}

/// How many changes wait for a message, and how many gave way.
#[must_use]
pub fn early(waiting: usize, dropped: u64) -> String {
    format!("early changes: {waiting} waiting for their message, {dropped} dropped")
}
