//! Custom `Debug` impl for `IpcRequest` that redacts secret-bearing fields.

use super::IpcRequest;

mod community;

/// A domain's requests state their own `Debug`, secrets redacted there. The
/// flat variants are formatted here: body content as a length only, never
/// message text.
impl std::fmt::Debug for IpcRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Identity(request) => std::fmt::Debug::fmt(request, f),
            Self::Factor(request) => std::fmt::Debug::fmt(request, f),
            Self::Node(request) => std::fmt::Debug::fmt(request, f),
            Self::QuickWipe(request) => std::fmt::Debug::fmt(request, f),
            Self::Dm(request) => std::fmt::Debug::fmt(request, f),
            Self::Outbox(request) => std::fmt::Debug::fmt(request, f),
            Self::Disappearing(request) => std::fmt::Debug::fmt(request, f),

            Self::PermissionCatalogue => write!(f, "PermissionCatalogue"),
            Self::PrekeyStatus => write!(f, "PrekeyStatus"),
            // `IntentProof`'s own `Debug` redacts a passphrase.
            Self::IntentCommit { intent_id, proof } => f
                .debug_struct("IntentCommit")
                .field("intent_id", intent_id)
                .field("proof", proof)
                .finish(),
            Self::IntentCancel { intent_id } => f
                .debug_struct("IntentCancel")
                .field("intent_id", intent_id)
                .finish(),
            Self::IntentListHeld => f.write_str("IntentListHeld"),
            Self::GroupDm(request) => std::fmt::Debug::fmt(request, f),
            Self::GroupCall(request) => std::fmt::Debug::fmt(request, f),
            Self::Friend(request) => std::fmt::Debug::fmt(request, f),
            #[cfg(all(feature = "webdriver-test", debug_assertions))]
            Self::WebdriverPostSkippingLocalPermission {
                channel,
                body,
                reply_to,
            } => f
                .debug_struct(self.name())
                .field("channel", channel)
                .field("body_len", &body.len())
                .field("reply_to", reply_to)
                .finish(),
            #[cfg(all(feature = "webdriver-test", debug_assertions))]
            Self::WebdriverHoldGovernanceOps { community }
            | Self::WebdriverReleaseGovernanceOps { community } => f
                .debug_struct(self.name())
                .field("community", community)
                .finish(),
            Self::Community(request) => std::fmt::Debug::fmt(request, f),
            Self::Transfer(request) => std::fmt::Debug::fmt(request, f),
            Self::Servers(request) => std::fmt::Debug::fmt(request, f),
            Self::Lobby(request) => std::fmt::Debug::fmt(request, f),
            Self::Reading(request) => std::fmt::Debug::fmt(request, f),
            Self::Following(request) => std::fmt::Debug::fmt(request, f),
            Self::Draft(request) => std::fmt::Debug::fmt(request, f),
            Self::Workspace(request) => std::fmt::Debug::fmt(request, f),
            Self::Subscribe { filters, from } => f
                .debug_struct("Subscribe")
                .field("filter_count", &filters.len())
                .field("from", from)
                .finish(),
            Self::Unsubscribe { filters } => f
                .debug_struct("Unsubscribe")
                .field("filter_count", &filters.len())
                .finish(),

            // The remaining variants are formatted by `fmt_rest` to keep this
            // method under the clippy::too_many_lines limit. They are listed
            // explicitly rather than via `_` so adding an `IpcRequest` variant
            // remains a compile error here — exhaustiveness is preserved.
            Self::Undo { .. }
            | Self::PresenceSetMessage { .. }
            | Self::PresenceGet
            | Self::GameTotalsGet
            | Self::LocalSearch { .. }
            | Self::FriendGameTotalsGet { .. }
            | Self::ProfileBioGet
            | Self::FriendBioGet { .. }
            | Self::ProfileSetBio { .. }
            | Self::ProfileSetNickname { .. }
            | Self::SetReadReceiptsEnabled { .. }
            | Self::SetShareGameTotals { .. }
            | Self::SetGameDetection { .. }
            | Self::SetAutoAway { .. }
            | Self::SetShareCurrentGame { .. }
            | Self::SetKeepActivityLog { .. }
            | Self::ActivityList { .. }
            | Self::InfoviewGet { .. }
            | Self::HiddenGamesGet
            | Self::GameHide { .. }
            | Self::GameUnhide { .. }
            | Self::InstalledGamesGet
            | Self::GameLaunch { .. }
            | Self::GameInviteSend { .. }
            | Self::ProfileSetAvatar { .. }
            | Self::AvatarGet { .. }
            | Self::AuditVerify
            | Self::AuditExport { .. }
            | Self::LinkOpen { .. } => self.fmt_own(f),
            Self::Skin(request) => std::fmt::Debug::fmt(request, f),
            Self::PresenceSet { .. }
            | Self::GamePresenceSet { .. }
            | Self::GamePresenceClear
            | Self::VoiceJoin { .. }
            | Self::VoiceLeave
            | Self::MediaDevicesGet
            | Self::SetMediaDevice { .. }
            | Self::NetworkStatus
            | Self::NetworkPeers
            | Self::AgentRegister { .. }
            | Self::AgentRevoke { .. }
            | Self::PolicyReload => self.fmt_rest(f),
        }
    }
}

impl IpcRequest {
    /// Our own profile, presence, audit log and links: text the user wrote
    /// and a URL that may carry a token are logged by length only.
    fn fmt_own(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PresenceSetMessage { message } => f
                .debug_struct("PresenceSetMessage")
                .field("message_len", &message.len())
                .finish(),
            Self::PresenceGet => write!(f, "PresenceGet"),
            Self::GameTotalsGet => write!(f, "GameTotalsGet"),
            // The query is the user's text: only its length is logged.
            Self::LocalSearch { scope, query } => f
                .debug_struct("LocalSearch")
                .field("scope", scope)
                .field("query_len", &query.len())
                .finish(),
            Self::FriendGameTotalsGet { public_key } => f
                .debug_struct("FriendGameTotalsGet")
                .field("public_key", public_key)
                .finish(),
            Self::Undo { id } => f.debug_struct("Undo").field("id", id).finish(),
            Self::ProfileBioGet => write!(f, "ProfileBioGet"),
            Self::FriendBioGet { public_key } => f
                .debug_struct("FriendBioGet")
                .field("public_key", public_key)
                .finish(),
            Self::ProfileSetBio { bio } => f
                .debug_struct("ProfileSetBio")
                .field("bio_len", &bio.chars().count())
                .finish(),
            Self::ProfileSetNickname { display_name } => f
                .debug_struct("ProfileSetNickname")
                .field("display_name_len", &display_name.len())
                .finish(),
            Self::SetReadReceiptsEnabled { enabled } => f
                .debug_struct("SetReadReceiptsEnabled")
                .field("enabled", enabled)
                .finish(),
            Self::SetShareGameTotals { enabled } => f
                .debug_struct("SetShareGameTotals")
                .field("enabled", enabled)
                .finish(),
            Self::SetGameDetection { enabled } => f
                .debug_struct("SetGameDetection")
                .field("enabled", enabled)
                .finish(),
            Self::SetAutoAway { minutes } => f
                .debug_struct("SetAutoAway")
                .field("minutes", minutes)
                .finish(),
            Self::SetKeepActivityLog { enabled } => f
                .debug_struct("SetKeepActivityLog")
                .field("enabled", enabled)
                .finish(),
            Self::ActivityList { before, limit } => f
                .debug_struct("ActivityList")
                .field("before", before)
                .field("limit", limit)
                .finish(),
            Self::InfoviewGet { subject, window } => f
                .debug_struct("InfoviewGet")
                .field("subject", subject)
                .field("window", window)
                .finish(),
            Self::SetShareCurrentGame { enabled } => f
                .debug_struct("SetShareCurrentGame")
                .field("enabled", enabled)
                .finish(),
            Self::HiddenGamesGet => write!(f, "HiddenGamesGet"),
            Self::GameHide { game_id } => f
                .debug_struct("GameHide")
                .field("game_id", game_id)
                .finish(),
            Self::GameUnhide { game_id } => f
                .debug_struct("GameUnhide")
                .field("game_id", game_id)
                .finish(),
            Self::InstalledGamesGet => write!(f, "InstalledGamesGet"),
            Self::GameLaunch {
                game_id, source, ..
            } => f
                .debug_struct("GameLaunch")
                .field("game_id", game_id)
                .field("source", source)
                .finish_non_exhaustive(),
            Self::GameInviteSend {
                public_key,
                game_id,
                ..
            } => f
                .debug_struct("GameInviteSend")
                .field("public_key", public_key)
                .field("game_id", game_id)
                .finish_non_exhaustive(),
            Self::ProfileSetAvatar { image, kind } => f
                .debug_struct("ProfileSetAvatar")
                .field("image_len", &image.len())
                .field("kind", kind)
                .finish(),
            Self::AvatarGet { public_key } => f
                .debug_struct("AvatarGet")
                .field("public_key", public_key)
                .finish(),
            Self::AuditVerify => write!(f, "AuditVerify"),
            Self::AuditExport { since, path } => f
                .debug_struct("AuditExport")
                .field("since", since)
                .field("path", path)
                .finish(),
            Self::LinkOpen { url } => f
                .debug_struct("LinkOpen")
                .field("url_len", &url.len())
                .finish(),
            other => unreachable!("{} is formatted by fmt", other.name()),
        }
    }

    /// Tail of the [`std::fmt::Debug`] impl — formats the variants not handled
    /// inline by `fmt`. See that impl for the split rationale. Variants handled
    /// by `fmt` are routed there and never reach the `unreachable!` arm below.
    fn fmt_rest(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PresenceSet { status } => f
                .debug_struct("PresenceSet")
                .field("status", status)
                .finish(),
            Self::GamePresenceSet {
                game_name,
                game_id,
                elapsed_seconds,
                server_address,
            } => f
                .debug_struct("GamePresenceSet")
                .field("game_name", game_name)
                .field("game_id", game_id)
                .field("elapsed_seconds", elapsed_seconds)
                .field("server_address", server_address)
                .finish(),
            Self::GamePresenceClear => write!(f, "GamePresenceClear"),
            Self::VoiceJoin {
                community,
                channel,
                muted,
                deafened,
            } => f
                .debug_struct("VoiceJoin")
                .field("community", community)
                .field("channel", channel)
                .field("muted", muted)
                .field("deafened", deafened)
                .finish(),
            Self::VoiceLeave => write!(f, "VoiceLeave"),
            Self::MediaDevicesGet => write!(f, "MediaDevicesGet"),
            Self::SetMediaDevice { .. } => write!(f, "SetMediaDevice"),
            Self::NetworkStatus => write!(f, "NetworkStatus"),
            Self::NetworkPeers => write!(f, "NetworkPeers"),
            Self::AgentRegister {
                name,
                agent_type,
                capabilities,
            } => f
                .debug_struct("AgentRegister")
                .field("name", name)
                .field("agent_type", agent_type)
                .field("capabilities", capabilities)
                .finish(),
            Self::AgentRevoke { name } => {
                f.debug_struct("AgentRevoke").field("name", name).finish()
            }
            Self::PolicyReload => write!(f, "PolicyReload"),

            // Unreachable: the variants above are the only ones routed here by
            // `fmt`, whose match is exhaustive — a new `IpcRequest` variant is
            // a compile error there, not a silent fall-through to this arm.
            _ => unreachable!("fmt_rest received a variant owned by the Debug impl"),
        }
    }
}

#[cfg(test)]
#[path = "debug_tests.rs"]
mod tests;
