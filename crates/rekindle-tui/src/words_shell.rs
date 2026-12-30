pub const TOO_SMALL: &str = "Rekindle needs more room.";
pub const SESSIONS: &str = "Sessions";
pub const TABS: &str = "Tabs";
pub const SIDEBAR: &str = "Sidebar";
pub const MINIMISED: &str = "Minimised";
pub const MINIMISED_LEAD: &str = " minimised: ";
pub const OPEN_TAB: &str = "+";
pub const LOADING: &str = "Loading";
pub const HOME_TAB: &str = "DMs";
pub const PATH_BETWEEN: &str = " > ";
pub const PAUSED: &str = "network paused";
pub const OFFLINE: &str = "offline";
pub const ESCAPE: &str = "Esc";

/// The mode and the network, for whoever is read the screen.
#[must_use]
pub fn status(mode: &str, network: &str) -> String {
    format!("{mode} mode, {network}")
}

/// The network's strength, of five.
#[must_use]
pub fn online(bars: u8) -> String {
    format!("online {bars}/5")
}
