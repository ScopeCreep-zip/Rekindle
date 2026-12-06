//! The withdrawal notice carried by the retained community view.

use serde::{Deserialize, Serialize};

/// A withdrawn join (plan JW), in the Host's words: what
/// `MembershipEvent::JoinWithdrawn` carried.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommunityWithdrawalView {
    pub reason_text: String,
    /// The refused `MemberJoined` (hex).
    pub op: String,
    pub posting_disabled_reason: String,
}
