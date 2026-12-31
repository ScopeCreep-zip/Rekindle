//! Verified calls of a held group, carried as `IpcRequest::GroupCall`:
//! ringing one, answering or declining it, ending ours, muting a caller for
//! a while, and where a call stands.

use rekindle_types::dto::group_ring::GroupRingStatus;

use super::request::{domain, request};
use super::AgentCapability;

request! {
    /// Ring `invitees` of a group we are in. The call's id.
    Start { group_id: String, invitees: Vec<String>, video: bool },
    "GroupCallStart", Write, Authenticated, Some(AgentCapability::VoiceWrite) => String
}

request! {
    /// Answer a call that is ringing us.
    Join { call_id: String },
    "GroupCallJoin", Write, Authenticated, Some(AgentCapability::VoiceWrite) => ()
}

request! {
    /// Decline a call that is ringing us.
    Decline { call_id: String },
    "GroupCallDecline", Write, Authenticated, Some(AgentCapability::VoiceWrite) => ()
}

request! {
    /// End our own ring, or leave the call we are in.
    End { call_id: String },
    "GroupCallEnd", Write, Authenticated, Some(AgentCapability::VoiceWrite) => ()
}

request! {
    /// Let no call from `peer` ring for `duration_ms`; 0 lets them ring
    /// again.
    MuteCaller { peer: String, duration_ms: u64 },
    "GroupCallMuteCaller", Write, Authenticated, Some(AgentCapability::VoiceWrite) => ()
}

request! {
    /// Where a call stands; `None` for one the Host does not hold.
    Status { call_id: String },
    "GroupCallStatus", Query, Authenticated, Some(AgentCapability::VoiceWrite)
        => Option<GroupRingStatus>
}

/// Who calls whom is the group's own: no field is logged.
macro_rules! debug_name_only {
    ($($request:ident),+) => {$(
        impl std::fmt::Debug for $request {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.debug_struct(<$request as super::Request>::NAME)
                    .finish_non_exhaustive()
            }
        }
    )+};
}
debug_name_only!(Start, Join, Decline, End, MuteCaller, Status);

domain! {
    /// A group call request. The order is the wire: a request is added at
    /// the end.
    GroupCallRequest in GroupCall { Start, Join, Decline, End, MuteCaller, Status }
}
