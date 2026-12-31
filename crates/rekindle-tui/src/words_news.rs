pub const INFORMATION: &str = "info";
pub const DONE: &str = "done";
pub const WARNING: &str = "warning";
pub const ERROR: &str = "error";
pub const GROUP_INVITE: &str = "You were invited to a group. It is under Requests in DMs";
pub const CALL: &str = "A call is coming in. Answer it in the desktop app";
pub const WIPE_ARMED: &str = "Quick wipe is armed";
pub const WIPE_DISARMED: &str = "Quick wipe is not armed any more";
pub const AUDIT_BROKEN: &str = "This device's audit log was changed or damaged";
pub const KEY_PENDING: &str = "Waiting for the community key from a member who has it";
pub const KEY_ARRIVED: &str = "The community key arrived";
pub const BANNED: &str = "banned";
pub const REMOVED: &str = "removed";
pub const A_COMMUNITY: &str = "a community";

#[must_use]
pub fn new_event(title: &str) -> String {
    format!("New event: {title}")
}

#[must_use]
pub fn event_soon(title: &str, minutes: impl std::fmt::Display) -> String {
    format!("{title} starts in {minutes} minutes")
}

#[must_use]
pub fn new_server(label: &str) -> String {
    format!("New game server: {label}")
}

#[must_use]
pub fn wipe_armed_on(chord: &str) -> String {
    format!("{WIPE_ARMED}, on {chord} in the desktop app")
}

#[must_use]
pub fn raid(joins: impl std::fmt::Display) -> String {
    format!("{joins} members joined within moments. This may be a raid")
}

#[must_use]
pub fn wants_friendship(name: &str) -> String {
    format!("{name} wants to be friends")
}

#[must_use]
pub fn accepted(name: &str) -> String {
    format!("{name} accepted your friend request")
}

#[must_use]
pub fn rejected(name: &str) -> String {
    format!("{name} refused your friend request")
}

#[must_use]
pub fn unfriended(name: &str) -> String {
    format!("{name} is no longer your friend")
}

#[must_use]
pub fn pin_mismatch(name: &str) -> String {
    format!(
        "{name}'s keys are not signed by the identity you know. Nothing was sent; compare \
             your safety numbers"
    )
}

#[must_use]
pub fn no_session(name: &str, reason: &str) -> String {
    format!("No secure session with {name}: {reason}")
}

#[must_use]
pub fn game_invite(name: &str, server: impl std::fmt::Display) -> String {
    format!("{name} invites you to play on {server}")
}

#[must_use]
pub fn found_with(name: &str, community: &str) -> String {
    format!("{name} asks you to found {community} with them")
}

#[must_use]
pub fn joined(name: &str) -> String {
    format!("{name} joined")
}

#[must_use]
pub fn left(name: &str) -> String {
    format!("{name} left")
}

#[must_use]
pub fn you_joined(community: &str) -> String {
    format!("You joined {community}")
}

#[must_use]
pub fn asks_to_join(name: &str) -> String {
    format!("{name} asks to join")
}

/// `name` was `what` ([`BANNED`] or [`REMOVED`]).
#[must_use]
pub fn was(name: &str, what: &str) -> String {
    format!("{name} was {what}")
}

/// We were `what` from `community`, by `by` when it is known, for `why`
/// when a reason was given.
#[must_use]
pub fn you_were(what: &str, community: &str, by: Option<&str>, why: Option<&str>) -> String {
    let mut text = format!("You were {what} from {community}");
    if let Some(by) = by {
        text = format!("{text} by {by}");
    }
    if let Some(why) = why {
        text = format!("{text}: {why}");
    }
    text
}
