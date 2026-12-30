pub const CONFIRM: &str = "Confirm";
pub const CANCEL: &str = "Cancel";
pub const COMMIT: &str = "Do it";
pub const TYPE_TO_CONFIRM: &str = "Type this to confirm";
pub const PASSPHRASE_TO_CONFIRM: &str = "Your passphrase, to confirm";
pub const FOCUS: &str = "focus";
pub const SWAP: &str = "swap";
pub const MOVE_BORDER: &str = "move border";
pub const TO_EDGE: &str = "to edge";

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
