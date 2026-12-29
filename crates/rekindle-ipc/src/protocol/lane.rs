//! Request classification: each `IpcRequest`'s stable name (for the audit
//! log), the dispatch lane it runs in, and the clearance it requires.

use super::IpcRequest;
use crate::message::SecurityLevel;

/// How a request may overlap the requests in flight with it.
///
/// The daemon dispatches every request as its own task. `Write` requests
/// share a lane with each other; an `Exclusive` request — one that loads,
/// replaces or removes the identity or its signing key — waits for every
/// in-flight write and holds the lane alone, so no write that cloned the
/// signing key can complete after a lock. `Query` requests take no lane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lane {
    Query,
    Write,
    Exclusive,
}

impl IpcRequest {
    /// The variant name, without its fields.
    #[must_use]
    pub fn name(&self) -> &'static str {
        self.class().0
    }

    /// The dispatch lane this request runs in.
    #[must_use]
    pub fn lane(&self) -> Lane {
        self.class().1
    }

    /// The clearance the sending connection needs (plan D1), checked by the
    /// daemon against the level the bus server stamped. `Open`: the
    /// locked-state requests, each proved by a passphrase or a typed phrase
    /// (and `Status`). `Admin`: agents, policy, and moving the identity's
    /// key (rotate, export). `Authenticated`: everything else.
    #[must_use]
    pub fn required_clearance(&self) -> SecurityLevel {
        self.class().2
    }

    fn class(&self) -> (&'static str, Lane, SecurityLevel) {
        use Lane::{Query, Write};
        use SecurityLevel::{Admin, Authenticated, Open};
        match self {
            Self::GroupCall(request) => (
                request.name(),
                if matches!(request, super::GroupCallRequest::Status { .. }) {
                    Query
                } else {
                    Write
                },
                Authenticated,
            ),
            Self::Identity(request) => request.class(),
            Self::Factor(request) => request.class(),
            Self::Node(request) => request.class(),
            Self::QuickWipe(request) => request.class(),
            // The gate checks who may commit (plan D3.3); the held request
            // runs in its own lane.
            Self::IntentCommit { .. } => ("IntentCommit", Write, Open),
            Self::IntentListHeld => ("IntentListHeld", Query, Authenticated),
            Self::IntentCancel { .. } => ("IntentCancel", Write, Open),

            Self::Friend(request) => request.class(),

            #[cfg(all(feature = "webdriver-test", debug_assertions))]
            Self::WebdriverPostSkippingLocalPermission { .. } => {
                ("WebdriverPostSkippingLocalPermission", Write, Authenticated)
            }
            #[cfg(all(feature = "webdriver-test", debug_assertions))]
            Self::WebdriverHoldGovernanceOps { .. } => {
                ("WebdriverHoldGovernanceOps", Write, Authenticated)
            }
            #[cfg(all(feature = "webdriver-test", debug_assertions))]
            Self::WebdriverReleaseGovernanceOps { .. } => {
                ("WebdriverReleaseGovernanceOps", Write, Authenticated)
            }
            Self::Community(request) => request.class(),
            Self::PermissionCatalogue => ("PermissionCatalogue", Query, Open),
            Self::Transfer(request) => request.class(),
            Self::LocalSearch { .. } => ("LocalSearch", Query, Authenticated),
            Self::Servers(request) => request.class(),
            Self::Lobby(request) => request.class(),

            Self::Dm(request) => request.class(),
            Self::Reading(request) => request.class(),
            Self::Following(request) => request.class(),
            Self::Draft(request) => request.class(),
            Self::Workspace(request) => request.class(),
            Self::Outbox(request) => request.class(),
            Self::GroupDm(request) => request.class(),
            Self::Disappearing(request) => request.class(),

            Self::Undo { .. } => ("Undo", Write, Authenticated),
            Self::Subscribe { .. } => ("Subscribe", Query, Authenticated),
            Self::Unsubscribe { .. } => ("Unsubscribe", Query, Authenticated),

            Self::PrekeyStatus => ("PrekeyStatus", Query, Authenticated),

            Self::PresenceSet { .. } => ("PresenceSet", Write, Authenticated),
            Self::PresenceSetMessage { .. } => ("PresenceSetMessage", Write, Authenticated),
            Self::PresenceGet => ("PresenceGet", Query, Authenticated),
            Self::GameTotalsGet => ("GameTotalsGet", Query, Authenticated),
            Self::FriendGameTotalsGet { .. } => ("FriendGameTotalsGet", Query, Authenticated),
            Self::ProfileBioGet => ("ProfileBioGet", Query, Authenticated),
            Self::FriendBioGet { .. } => ("FriendBioGet", Query, Authenticated),
            Self::ProfileSetBio { .. } => ("ProfileSetBio", Write, Authenticated),
            Self::ProfileSetNickname { .. } => ("ProfileSetNickname", Write, Authenticated),
            Self::SetReadReceiptsEnabled { .. } => ("SetReadReceiptsEnabled", Write, Authenticated),
            Self::SetShareGameTotals { .. } => ("SetShareGameTotals", Write, Authenticated),
            Self::SetGameDetection { .. } => ("SetGameDetection", Write, Authenticated),
            Self::SetAutoAway { .. } => ("SetAutoAway", Write, Authenticated),
            Self::SetShareCurrentGame { .. } => ("SetShareCurrentGame", Write, Authenticated),
            Self::SetKeepActivityLog { .. } => ("SetKeepActivityLog", Write, Authenticated),
            Self::ActivityList { .. } => ("ActivityList", Query, Authenticated),
            Self::InfoviewGet { .. } => ("InfoviewGet", Query, Authenticated),
            Self::HiddenGamesGet => ("HiddenGamesGet", Query, Authenticated),
            Self::GameHide { .. } => ("GameHide", Write, Authenticated),
            Self::GameUnhide { .. } => ("GameUnhide", Write, Authenticated),
            Self::InstalledGamesGet => ("InstalledGamesGet", Query, Authenticated),
            Self::GameLaunch { .. } => ("GameLaunch", Write, Authenticated),
            Self::GameInviteSend { .. } => ("GameInviteSend", Write, Authenticated),
            Self::ProfileSetAvatar { .. } => ("ProfileSetAvatar", Write, Authenticated),
            Self::AvatarGet { .. } => ("AvatarGet", Query, Authenticated),
            Self::Skin(request) => request.class(),
            Self::GamePresenceSet { .. } => ("GamePresenceSet", Write, Authenticated),
            Self::GamePresenceClear => ("GamePresenceClear", Write, Authenticated),

            Self::AuditVerify => ("AuditVerify", Query, Authenticated),
            Self::AuditExport { .. } => ("AuditExport", Query, Authenticated),
            Self::LinkOpen { .. } => ("LinkOpen", Query, Authenticated),

            Self::VoiceJoin { .. } => ("VoiceJoin", Write, Authenticated),
            Self::VoiceLeave => ("VoiceLeave", Write, Authenticated),
            Self::MediaDevicesGet => ("MediaDevicesGet", Query, Authenticated),
            Self::SetMediaDevice { .. } => ("SetMediaDevice", Write, Authenticated),

            Self::NetworkStatus => ("NetworkStatus", Query, Authenticated),
            Self::NetworkPeers => ("NetworkPeers", Query, Authenticated),

            Self::AgentRegister { .. } => ("AgentRegister", Write, Admin),
            Self::AgentRevoke { .. } => ("AgentRevoke", Write, Admin),
            Self::PolicyReload => ("PolicyReload", Write, Admin),
        }
    }
}

#[cfg(test)]
#[path = "lane_tests.rs"]
mod tests;
