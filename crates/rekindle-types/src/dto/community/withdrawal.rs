//! The withdrawal notice carried by the retained community view.

use serde::{Deserialize, Serialize};

/// The banner explains the refusal once. Related controls and panels describe their own state.
pub const WITHDRAWN_ACTION: &str = "This action is unavailable because the join was refused.";
pub const WITHDRAWN_POSTING: &str = "Posting is disabled because the join was refused.";
pub const WITHDRAWN_MEMBERS: &str = "Members are unavailable because the join was refused.";
pub const WITHDRAWN_MESSAGES: &str = "Messages are unavailable because the join was refused.";

/// A withdrawn join (plan JW), in the Host's words: what
/// `MembershipEvent::JoinWithdrawn` carried.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommunityWithdrawalView {
    pub reason_text: String,
    /// The refused `MemberJoined` (hex).
    pub op: String,
    pub posting_disabled_reason: String,
    pub controls: WithdrawalControls,
}

/// Controls the Host denies in the retained community window.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WithdrawalControls {
    pub community: super::super::community_capability::DeniedCapabilities,
    pub channel: super::super::community_capability::ChannelDeniedCapabilities,
    pub actions: std::collections::BTreeMap<WithdrawalAction, String>,
}

/// Membership-dependent controls outside the permission capability maps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WithdrawalAction {
    Settings,
    JoinVoice,
    JoinGameServer,
    ChannelNotifications,
    SearchCommunity,
    SearchMembers,
    ViewPins,
    ViewThreads,
}
