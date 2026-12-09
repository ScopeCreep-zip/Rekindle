//! What a user's friend action reports when the friendship moved on
//! before it applied (#113 invariant I2): each transition is a
//! compare-and-set from the states it may leave, and one that finds
//! another state changes nothing and says why, in the Host's words.

use super::error::FriendError;

/// An add by friend code for someone already an accepted friend: nothing
/// changes. (Their invite is different: it replaces the row, which is how
/// a friendship whose unfriend never reached us starts again.)
pub(crate) fn already_friends() -> FriendError {
    FriendError::Conflict("You are already friends".to_string())
}

/// An add for someone our request is already waiting on.
pub(crate) fn request_already_sent() -> FriendError {
    FriendError::Conflict("Your friend request is already waiting for an answer".to_string())
}

/// An answer to a request that went meanwhile (blocked, expired, already
/// answered or cancelled).
pub(crate) fn no_longer_pending() -> FriendError {
    FriendError::NotFound("This friend request is no longer pending".to_string())
}

/// A removal of someone who is no longer a friend (already removed, or
/// they removed us).
pub(crate) fn not_a_friend() -> FriendError {
    FriendError::NotFound("This person is no longer your friend".to_string())
}
