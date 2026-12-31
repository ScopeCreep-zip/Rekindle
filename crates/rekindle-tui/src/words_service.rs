pub const RESTART: &str = "Restart rekindled? [y/N]";
pub const RESTART_MEANS: &str =
    "Disconnects local clients. Reconnects automatically. Enter defaults to No.";
pub const YES_OR_NO: &str = "Expected y or n (default: n).";
pub const RESTARTING: &str = "Restarting rekindled…";
pub const RESTARTED: &str = "rekindled: restarted; reconnecting…";
pub const RECOVERY_FAILED: &str = "Service recovery failed";
pub const BUILDS: &str = "Build identities";
pub const BUILDS_UNKNOWN: &str = "rekindled: incompatible build; peer provenance unavailable.";

/// The service did not come back, and why.
#[must_use]
pub fn restart_failed(why: &str) -> String {
    format!("rekindled: restart failed: {why}")
}

/// The service that came back is of another build. Another restart does not
/// change that; `build` is the command that makes the two match.
#[must_use]
pub fn other_build(why: impl std::fmt::Display, build: &str) -> String {
    format!(
        "rekindled: {why}. Rebuild or update both the client and service. From source: {build}. Relaunch the rebuilt client."
    )
}
