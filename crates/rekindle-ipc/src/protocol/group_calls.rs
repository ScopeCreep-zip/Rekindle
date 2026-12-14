//! Local actions for verified held-group calls.

use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all_fields = "camelCase")]
pub enum GroupCallRequest {
    #[serde(rename = "GroupCallStart")]
    Start {
        group_id: String,
        invitees: Vec<String>,
        video: bool,
    },
    #[serde(rename = "GroupCallJoin")]
    Join { call_id: String },
    #[serde(rename = "GroupCallDecline")]
    Decline { call_id: String },
    #[serde(rename = "GroupCallEnd")]
    End { call_id: String },
    #[serde(rename = "GroupCallMuteCaller")]
    MuteCaller { peer: String, duration_ms: u64 },
    #[serde(rename = "GroupCallStatus")]
    Status { call_id: String },
}

impl GroupCallRequest {
    pub(super) fn name(&self) -> &'static str {
        match self {
            Self::Start { .. } => "GroupCallStart",
            Self::Join { .. } => "GroupCallJoin",
            Self::Decline { .. } => "GroupCallDecline",
            Self::End { .. } => "GroupCallEnd",
            Self::MuteCaller { .. } => "GroupCallMuteCaller",
            Self::Status { .. } => "GroupCallStatus",
        }
    }
}

impl std::fmt::Debug for GroupCallRequest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct(self.name()).finish_non_exhaustive()
    }
}
