pub const PANE_UNREADABLE: &str = "What was in this pane could not be read back.";
pub const GROUPS_LOADING: &str = "Waiting for your groups to load.";
pub const GROUP_LEFT: &str = "You are no longer in this group.";
pub const COMMUNITY_LOADING: &str =
    "Waiting for this community to finish loading. Your place is kept.";
pub const CATCHING_UP: &str = "Waiting for this community to catch up.";
pub const CHANNEL_DELETED: &str = "This channel was deleted.";
pub const NO_POSTS: &str = "Nothing was posted here yet.";
pub const NO_THREADS: &str =
    "Threads you follow appear here. Reply in a thread to follow the conversation.";
pub const NO_ACTIVITY: &str = "No recent activity. Updates will appear here.";
pub const EMPTY: &str = "There is nothing here.";
pub const NO_PANES: &str = "Choose a conversation from the sidebar, or use Go to to find one.";
pub const ONLINE: &str = "Online";
pub const OFFLINE: &str = "Offline";
pub const THREAD: &str = "Thread";
pub const UNLOADED: &str = "not loaded";
pub const THREADS: &str = "Threads";
pub const ACTIVITY: &str = "Activity";
pub const NOT_READABLE: &str = "Not readable";
pub const ZOOMED: &str = "ZOOMED  ";
pub const BROWSING: &str = "browsing";

/// What a pane showing the thread `name` is called.
#[must_use]
pub fn thread(name: &str) -> String {
    format!("{THREAD}: {name}")
}

/// What a pane showing `count` members is called.
#[must_use]
pub fn members(count: usize) -> String {
    format!("Members {count}")
}

/// Which pane of how many the one shown alone is.
#[must_use]
pub fn nth_of(why: &str, nth: usize, of: usize) -> String {
    format!("{why}{nth} of {of}")
}
