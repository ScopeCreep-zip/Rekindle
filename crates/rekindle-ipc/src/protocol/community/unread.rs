//! A community's members on screen (plan E3.4 Q1), carried as
//! `CommunityRequest::Unread`.

use serde::{Deserialize, Serialize};

use crate::message::SecurityLevel;
use crate::protocol::{AgentCapability, Lane};

/// An on-screen request.
#[derive(Clone, Serialize, Deserialize)]
pub enum UnreadRequest {
    /// The members (pseudonym hex) the frontend shows of `community` now,
    /// at most 50 (plan E3.4 Q1): the Host keeps their beats live beside
    /// the ring's. An empty list: none shown.
    MembersOnScreen {
        community: String,
        members: Vec<String>,
    },
}

impl UnreadRequest {
    /// The variant name, without its fields.
    #[must_use]
    pub fn name(&self) -> &'static str {
        self.class().0
    }

    pub(crate) fn class(&self) -> (&'static str, Lane, SecurityLevel) {
        use Lane::Query;
        use SecurityLevel::Authenticated;
        match self {
            Self::MembersOnScreen { .. } => ("MembersOnScreen", Query, Authenticated),
        }
    }

    /// The capability an `Agent`-level sender needs for this request, which every
    /// request of this domain has.
    #[must_use]
    pub fn agent_capability(&self) -> AgentCapability {
        use AgentCapability as C;
        match self {
            Self::MembersOnScreen { .. } => C::CommunitiesRead,
        }
    }
}
