//! What an act in a community answers when it is more than "done": where
//! its governance entry stands, the id of what it made, or the post it sent.

use serde::{Deserialize, Serialize};

use crate::message::SendState;

/// Where a governance entry we wrote stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryWritten {
    /// Held here until the network takes it.
    pub pending: bool,
    /// The held entry's id, while it is held.
    pub held_op_id: Option<String>,
}

/// A channel we created.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelMade {
    pub id: String,
    pub name: String,
    pub kind: String,
}

/// A category we created.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoryMade {
    pub category_id: String,
}

/// A channel post or forward the Host took: where it stands (its outbox
/// state), its id and its time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelPosted {
    pub status: SendState,
    pub message_id: String,
    pub timestamp: u64,
}

/// A community's waiting room: how it admits, and who waits. Under `open`
/// nobody ever waits, so an empty list alone does not say nobody asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitingRoom {
    pub mode: AdmissionKind,
    pub pending: Vec<WaitingMember>,
}

/// How a community admits who joins it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AdmissionKind {
    Open,
    ApprovalRequired,
}

/// Someone waiting to be admitted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WaitingMember {
    pub pseudonym_hex: String,
    pub display_name: Option<String>,
    pub lamport: u64,
}

/// This device enrolled in a community with a fresh key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceEnrolled {
    pub device_key: String,
    pub pending: bool,
    pub held_op_id: Option<String>,
}

/// This device's new key, community by community.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceReEnrolled {
    pub re_enrolled: Vec<CommunityReEnrolled>,
}

/// One community's share of a re-enrolment: where its entry stands, or why
/// it was not written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommunityReEnrolled {
    pub community: String,
    pub pending: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held_op_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}
