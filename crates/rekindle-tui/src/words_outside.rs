pub const IS_LOCKED: &str = "Rekindle is locked";
pub const LOCKED_WAITING: &str = "Rekindle is locked.";
pub const NO_IDENTITY: &str = concat!(
    "There is no identity on this device yet. Make one with: ",
    rekindle_client::cli_cmd!("init")
);
pub const PASSPHRASE_LEAD: &str = "Passphrase: ";
pub const UNLOCK_HINT: &str = "Enter unlock   Ctrl+C exit";
pub const UNLOCK_CHOOSE_HINT: &str = "Enter unlock   Ctrl+C exit   Up/Down identity";
pub const UNLOCKING_HINT: &str = "Ctrl+C exit";
pub const OPENING: &str = "Opening your session";
pub const SESSION_DELETED: &str =
    "This session was deleted, and there is no other. Start again to make one.";
pub const DISCONNECTED: &str = "NOT CONNECTED";
pub const RECONNECTING: &str = "RECONNECTING";

/// What the terminal is told of us, to show where the person looks instead.
pub const TELLS_LOCKED: &str = "Locked. Unlock a profile to go on";
pub const TELLS_REVIEW: &str = "An action waits to be reviewed";
pub const TELLS_RESTART: &str = "The service has to restart. Waiting for a yes or no";
pub const TELLS_RESTARTING: &str = "Restarting the service";
pub const TELLS_CONNECTING: &str = "Connecting";
pub const TELLS_STOPPED: &str = "Not connected, and not trying again by itself";

/// A try failed at `stage`, and the next one comes by itself.
#[must_use]
pub fn trying_again(stage: &str) -> String {
    format!("Rekindle did not answer while {stage}. Trying again.")
}

/// Why it cannot go on by itself, and that `keys` goes on once that is put
/// right.
#[must_use]
pub fn then_again(why: impl std::fmt::Display, keys: &str) -> String {
    format!("{why} Then {keys} tries again.")
}

/// The Host did not answer at `stage`; `keys` tries again.
#[must_use]
pub fn gave_up(stage: &str, keys: &str) -> String {
    format!("Rekindle did not answer while {stage}. {keys} tries again.")
}
