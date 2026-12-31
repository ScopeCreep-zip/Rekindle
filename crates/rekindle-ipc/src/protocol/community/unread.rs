//! A community's members on screen (plan E3.4 Q1), carried as
//! `CommunityRequest::Unread`.

use crate::protocol::request::{domain, redacted, request};
use crate::protocol::AgentCapability;

request! {
    /// The members (pseudonym hex) the frontend shows of `community` now,
    /// at most 50 (plan E3.4 Q1): the Host keeps their beats live beside
    /// the ring's. An empty list: none shown.
    MembersOnScreen { community: String, members: Vec<String> },
    "MembersOnScreen", Query, Authenticated, Some(AgentCapability::CommunitiesRead)
        => ()
}

// Who is on screen is the user's own.
redacted!(
    MembersOnScreen { community; members },
);

domain! {
    /// An on-screen request.
    UnreadRequest in Community::Unread { MembersOnScreen }
}
