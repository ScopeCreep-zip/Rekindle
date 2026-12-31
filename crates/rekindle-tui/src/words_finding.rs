pub const FOUND: &str = "Found on this device";
pub const NOTHING: &str = "No message on this device says that";
pub const FOUND_UNREADABLE: &str = "What was found could not be read. Search again";
pub const NOT_LISTED: &str = "Its conversation is not in the list now. Open its channel first";
pub const GONE: &str = "That message is not in the history any more";
pub const HISTORY_FAILED: &str =
    "The message history could not be loaded. Open Connection to check the service";

/// More was found than is shown.
#[must_use]
pub fn only_newest(most: impl std::fmt::Display) -> String {
    format!("Only the newest {most} are shown. Search for more of the words")
}
