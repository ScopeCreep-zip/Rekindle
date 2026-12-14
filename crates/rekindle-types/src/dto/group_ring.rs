//! Caller-local status of a verified group ring.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GroupRingLegState {
    Pending,
    Confirmed,
    Withdrawn,
    NotReached,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupRingLeg {
    pub ordinal: u8,
    pub display_name: String,
    pub state: GroupRingLegState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupRingStatus {
    pub call_id: String,
    pub group_id: String,
    pub kind: String,
    pub expires_at_ms: i64,
    pub legs: Vec<GroupRingLeg>,
}
