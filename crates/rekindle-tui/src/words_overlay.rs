pub const CONFIRM: &str = "Confirm";
pub const CANCEL: &str = "Cancel";
pub const COMMIT: &str = "Do it";
pub const TYPE_TO_CONFIRM: &str = "Type this to confirm";
pub const PASSPHRASE_TO_CONFIRM: &str = "Your passphrase, to confirm";
/// The panel of a page that has no heading of its own.
pub const OVERVIEW: &str = "Overview";
pub const FOCUS: &str = "focus";
pub const SWAP: &str = "swap";
pub const MOVE_BORDER: &str = "move border";
pub const TO_EDGE: &str = "to edge";
pub const MENU_BACK: &str = "Esc back";
pub const MENU_PAGED: &str = "Esc back   PgUp/PgDn pages";

pub const QR_CODE: &str = "QR code";

/// The columns of the action sheet, and how much of it is shown.
pub const TASK_PEOPLE: &str = "People and communities";
pub const TASK_CONVERSATION: &str = "Read and respond";
pub const TASK_VOICE: &str = "Voice and audio";
pub const TASK_WORKSPACE: &str = "Arrange your workspace";
pub const TASK_PROFILE: &str = "Profile and settings";
pub const TASK_HELP: &str = "Help and connection";
pub const SHEET_EXPANDED: &str = "Expanded · all category actions";
pub const SHEET_COMPACT: &str = "Compact · common actions by category";

/// A key that opens `count` more keys of `group`.
#[must_use]
pub fn more(group: &str, count: usize) -> String {
    format!("{group} + {count} more")
}

/// Which page of several is shown.
#[must_use]
pub fn page(shown: usize, of: usize) -> String {
    format!("{shown} of {of}")
}

/// The visible range of a longer explanation.
#[must_use]
pub fn range(first: usize, last: usize, of: usize) -> String {
    format!("{first}-{last} of {of}")
}
