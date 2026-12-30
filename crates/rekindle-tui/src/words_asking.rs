pub const SEARCH: &str = "Search this conversation";
pub const NEW_SESSION: &str = "Name the new session";
pub const RENAME_SESSION: &str = "Rename this session";
pub const REACT: &str = "React with";
pub const SAVE_FILE: &str = "Save the file as";
pub const ATTACH: &str = "Send the file at";
pub const POST: &str = "New post: title | text";
pub const KEY: &str = "New key, such as ctrl-x or space f";
pub const CLEAR_DRAFT: &str = "Clear what you wrote? (y/N)";
pub const WHAT_TO_DO: &str = "What to do";
pub const FRIEND_REQUEST: &str = "Friend request";
pub const ACCEPT: &str = "Accept";
pub const REFUSE: &str = "Refuse";
pub const BLOCK_THEM: &str = "Block";
pub const GROUP_INVITE: &str = "Group invite";
pub const JOIN_GROUP: &str = "Join the group";
pub const DECLINE: &str = "Decline";
pub const THIS_MESSAGE: &str = "This message";
pub const FILE_ON_ITS_WAY: &str = "The file is on its way";
pub const KEPT_DRAFT: &str = "Kept what you wrote";
pub const MESSAGE_GONE: &str = "That message is gone";
pub const POST_FORM: &str = "Write a title, then |, then the text";
pub const NOT_ON_SCREEN: &str = "That is no longer on screen";
pub const NOTHING_MATCHES: &str = "Nothing matches.";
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

/// What to write so that the way panels are told apart now is kept.
#[must_use]
pub fn keep_chrome(name: &str) -> String {
    keep_key(&format!("tui.chrome = \"{name}\""))
}

/// What to write so that the theme shown now is kept.
#[must_use]
pub fn keep_theme(name: &str) -> String {
    keep_key(&format!("tui.theme = \"{name}\""))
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

/// What to write so that a key given now is kept.
#[must_use]
pub fn keep_key(setting: &str) -> String {
    format!("To keep it, add to config.toml: {setting}")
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
