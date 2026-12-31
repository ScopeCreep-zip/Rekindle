//! The audit log and the default notification level (plan E3.1), carried as `CommunityRequest::Audit`.

use rekindle_types::dto::community::CommunityAuditEntry;

use crate::protocol::request::{domain, request};
use crate::protocol::AgentCapability;

request! {
    /// A page of the community's audit log, newest first: the rows older
    /// than `before_timestamp` (a Lamport time) when given, at most `limit`.
    #[derive(Debug)]
    AuditLog { community: String, before_timestamp: Option<u64>, limit: u32 },
    "AuditLog", Query, Authenticated, Some(AgentCapability::CommunitiesRead)
        => Vec<CommunityAuditEntry>
}

request! {
    /// The community's default notification level, if one is set.
    #[derive(Debug)]
    NotificationDefaultGet { community: String },
    "NotificationDefaultGet", Query, Authenticated, Some(AgentCapability::CommunitiesRead)
        => Option<String>
}

request! {
    /// Set the community's default notification level (`all`, `mentions`
    /// or `nothing`).
    #[derive(Debug)]
    NotificationDefaultSet { community: String, level: String },
    "NotificationDefaultSet", Write, Authenticated, Some(AgentCapability::CommunitiesWrite)
        => ()
}

domain! {
    /// An audit log or default notification level request.
    AuditRequest in Community::Audit {
        AuditLog,
        NotificationDefaultGet,
        NotificationDefaultSet,
    }
}
