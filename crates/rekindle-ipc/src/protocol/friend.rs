//! Friends (plans E2.1, E2.3), carried as `IpcRequest::Friend`: requests
//! and invites, the buddy list and its groups, blocking, session resets, a
//! friend's identity rotation, and whether we verified their key.
//!
//! Each request is a type here, with its answer, its name, its lane and who
//! may send it stated once, beside it ([`Request`](super::Request)).

use rekindle_types::dto::friends::{
    BlockedUser, Friend, FriendCodeView, FriendGroupCreated, InviteCreated, OutgoingInvite,
    PendingRequest, SafetyNumberView,
};

use super::request::{domain, request};
use super::AgentCapability::{FriendsRead, FriendsWrite};

request! {
    /// Send a friend request to the identity a friend code names
    /// (`rekindle://add/<key>/<profile>/<token>`, plan E2.5 D17). Their name
    /// is the Host's (plan audit U-7), never the caller's.
    AddFromCode { code: String, message: String },
    "FriendAddFromCode", Write, Authenticated, Some(FriendsWrite) => ()
}

/// The code names their key and carries a token, and the note is the
/// user's words: lengths only.
impl std::fmt::Debug for AddFromCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AddFromCode")
            .field("code_len", &self.code.len())
            .field("message_len", &self.message.len())
            .finish()
    }
}

request! {
    /// Accept the pending request from `public_key` (named by the request).
    #[derive(Debug)]
    Accept { public_key: String },
    "FriendAccept", Write, Authenticated, Some(FriendsWrite) => ()
}

request! {
    /// Reject the pending request from `public_key`.
    #[derive(Debug)]
    Reject { public_key: String },
    "FriendReject", Write, Authenticated, Some(FriendsWrite) => ()
}

request! {
    /// Remove a friend.
    #[derive(Debug)]
    Remove { public_key: String },
    "FriendRemove", Write, Authenticated, Some(FriendsWrite) => ()
}

request! {
    /// The buddy list.
    #[derive(Debug)]
    List,
    "FriendList", Query, Authenticated, Some(FriendsRead) => Vec<Friend>
}

request! {
    /// The requests waiting for our answer.
    #[derive(Debug)]
    Requests,
    "FriendRequests", Query, Authenticated, Some(FriendsRead) => Vec<PendingRequest>
}

request! {
    /// Cancel the request we sent `public_key`.
    #[derive(Debug)]
    CancelRequest { public_key: String },
    "FriendCancelRequest", Write, Authenticated, Some(FriendsWrite) => ()
}

request! {
    /// Retry the first contact with `public_key` that failed (plan E2.4,
    /// B7): our accept, or our reset accept when that was the one pending,
    /// from a fresh slot of their prekey record.
    #[derive(Debug)]
    RetryHandshake { public_key: String },
    "FriendRetryHandshake", Write, Authenticated, Some(FriendsWrite) => ()
}

request! {
    /// Add the friend an invite link names (reviewed with their key's
    /// fingerprint).
    AddFromInvite { invite: String },
    "FriendAddFromInvite", Write, Authenticated, Some(FriendsWrite) => ()
}

/// The link carries our peer's route and records: its length only.
impl std::fmt::Debug for AddFromInvite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AddFromInvite")
            .field("invite_len", &self.invite.len())
            .finish()
    }
}

request! {
    /// Make a tracked friend invite link.
    #[derive(Debug)]
    InviteCreate,
    "FriendInviteCreate", Write, Authenticated, Some(FriendsWrite) => InviteCreated
}

request! {
    /// Our open invites.
    #[derive(Debug)]
    InviteList,
    "FriendInviteList", Query, Authenticated, Some(FriendsRead) => Vec<OutgoingInvite>
}

request! {
    /// Cancel an open invite.
    #[derive(Debug)]
    InviteCancel { invite_id: String },
    "FriendInviteCancel", Write, Authenticated, Some(FriendsWrite) => ()
}

request! {
    /// Our friend code, its parts and its QR (plan E2.5 D17).
    #[derive(Debug)]
    Code,
    "FriendCode", Query, Authenticated, Some(FriendsRead) => FriendCodeView
}

request! {
    /// Mint a new friend-request token: codes carrying the old one stop
    /// working and friends are untouched.
    #[derive(Debug)]
    TokenRotate,
    "FriendTokenRotate", Write, Authenticated, Some(FriendsWrite) => FriendCodeView
}

request! {
    /// Block `public_key` (our profile moves to a new key).
    #[derive(Debug)]
    Block { public_key: String },
    "FriendBlock", Write, Authenticated, Some(FriendsWrite) => ()
}

request! {
    /// Unblock `public_key`.
    #[derive(Debug)]
    Unblock { public_key: String },
    "FriendUnblock", Write, Authenticated, Some(FriendsWrite) => ()
}

request! {
    /// Everyone we blocked.
    #[derive(Debug)]
    BlockedList,
    "FriendBlockedList", Query, Authenticated, Some(FriendsRead) => Vec<BlockedUser>
}

request! {
    /// Set (or clear) our nickname for a friend.
    #[derive(Debug)]
    SetNickname { public_key: String, nickname: Option<String> },
    "FriendSetNickname", Write, Authenticated, Some(FriendsWrite) => ()
}

request! {
    /// Create a friend group.
    #[derive(Debug)]
    GroupCreate { name: String },
    "FriendGroupCreate", Write, Authenticated, Some(FriendsWrite) => FriendGroupCreated
}

request! {
    /// Rename a friend group.
    #[derive(Debug)]
    GroupRename { group_id: i64, name: String },
    "FriendGroupRename", Write, Authenticated, Some(FriendsWrite) => ()
}

request! {
    /// Move a friend into a group, or out of any with `None`.
    #[derive(Debug)]
    GroupMove { public_key: String, group_id: Option<i64> },
    "FriendGroupMove", Write, Authenticated, Some(FriendsWrite) => ()
}

request! {
    /// Delete a friend group; its friends fall back to no group.
    #[derive(Debug)]
    GroupDelete { group_id: i64 },
    "FriendGroupDelete", Write, Authenticated, Some(FriendsWrite) => ()
}

request! {
    /// Reset our secure session with a friend (safety-number checked).
    #[derive(Debug)]
    ResetStart { public_key: String },
    "SessionResetStart", Write, Authenticated, Some(FriendsWrite) => ()
}

request! {
    /// Re-initiate our secure session with a friend whose retry requests
    /// are exhausted (plan E2.5 last stage, ruling Q1): the backend holds
    /// it for the user's review, and commit runs the same reset.
    #[derive(Debug)]
    Reinitiate { public_key: String },
    "SessionReinitiate", Write, Authenticated, Some(FriendsWrite) => ()
}

request! {
    /// Accept the session reset a friend asked for.
    #[derive(Debug)]
    ResetAccept { public_key: String },
    "SessionResetAccept", Write, Authenticated, Some(FriendsWrite) => ()
}

request! {
    /// Decline the session reset a friend asked for.
    #[derive(Debug)]
    ResetDecline { public_key: String },
    "SessionResetDecline", Write, Authenticated, Some(FriendsWrite) => ()
}

request! {
    /// Accept the identity rotation a friend (by their current key) sent:
    /// they move to the new key (owner ruling R1). `new_key` is the key the
    /// review named; a rotation replaced since is refused, never accepted
    /// unreviewed (finding 79 review, M2).
    #[derive(Debug)]
    RotationAccept { public_key: String, new_key: String },
    "IdentityRotationAccept", Write, Authenticated, Some(FriendsWrite) => ()
}

request! {
    /// Decline a friend's identity rotation to `new_key`: it is dropped,
    /// nothing moves; a rotation replaced since is refused as above.
    #[derive(Debug)]
    RotationDecline { public_key: String, new_key: String },
    "IdentityRotationDecline", Write, Authenticated, Some(FriendsWrite) => ()
}

request! {
    /// Our safety number with `peer` and whether we verified their key
    /// (plan E2.3).
    #[derive(Debug)]
    SafetyNumber { peer: String },
    "IdentitySafetyNumber", Query, Authenticated, Some(FriendsRead) => SafetyNumberView
}

// Which keys the user trusts is the user's own decision: no agent marks or
// clears a verification.
request! {
    /// Mark `peer`'s identity key verified, after comparing the safety
    /// number out of band; acknowledges an unacknowledged key change.
    #[derive(Debug)]
    MarkVerified { peer: String },
    "IdentityMarkVerified", Write, Authenticated, None => ()
}

request! {
    /// Withdraw `peer`'s verification.
    #[derive(Debug)]
    ClearVerification { peer: String },
    "IdentityClearVerification", Write, Authenticated, None => ()
}

domain! {
    /// A friend request. The order is the wire: a request is added at the
    /// end.
    FriendRequest in Friend {
        AddFromCode,
        Accept,
        Reject,
        Remove,
        List,
        Requests,
        CancelRequest,
        RetryHandshake,
        AddFromInvite,
        InviteCreate,
        InviteList,
        InviteCancel,
        Code,
        TokenRotate,
        Block,
        Unblock,
        BlockedList,
        SetNickname,
        GroupCreate,
        GroupRename,
        GroupMove,
        GroupDelete,
        ResetStart,
        Reinitiate,
        ResetAccept,
        ResetDecline,
        RotationAccept,
        RotationDecline,
        SafetyNumber,
        MarkVerified,
        ClearVerification,
    }
}
