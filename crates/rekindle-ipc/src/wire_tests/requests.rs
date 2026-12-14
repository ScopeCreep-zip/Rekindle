use std::collections::BTreeMap;

use rekindle_types::dto::local_search::LocalSearchScope;
use rekindle_types::dto::skin::{
    OriginalLicence, RegionFit, SkinBase, SkinContrast, SkinCredits, TokenValue,
};
use rekindle_types::dto::skin_action::SkinAction;
use rekindle_types::dto::skin_draft::{SkinDraft, SkinDraftRegion};
use rekindle_types::dto::skin_library::SkinApplyFailure;
use rekindle_types::dto::skin_run::SkinSelection;
use rekindle_types::dto::transfer::TransferTarget;
use rekindle_types::game_server::{JoinSource, ServerAddress};
use rekindle_types::image_kind::ImageKind;
use rekindle_types::intent::{IntentId, IntentProof};
use rekindle_types::presence::SessionStatus;
use rekindle_types::subscription_events::{Cursor, SubscriptionFilter};

use crate::message::AgentType;
use crate::protocol::{
    GroupCallRequest, GroupDmRequest, InfoviewSubject, IpcRequest, LobbyRequest, ServersRequest,
    TransferRequest,
};

use super::community::community_request_samples;

fn server_address() -> ServerAddress {
    ServerAddress::parse("127.0.0.1:27015").expect("server address sample")
}

fn skin_draft() -> SkinDraft {
    SkinDraft {
        name: "Example".into(),
        description: "A skin".into(),
        author: "Author".into(),
        license: "MIT".into(),
        credits: SkinCredits {
            authors: vec!["Author".into()],
            contributors: vec![],
            url: None,
            licence: OriginalLicence::NoneStated,
        },
        base: SkinBase::Dark,
        contrast: SkinContrast::Standard,
        tokens: BTreeMap::from([("padding".into(), TokenValue::Dimension(4))]),
        from: None,
        regions: BTreeMap::from([(
            "titlebar".into(),
            SkinDraftRegion {
                path: "/tmp/titlebar.png".into(),
                fit: RegionFit::Stretch,
                text_backing: None,
            },
        )]),
    }
}

pub(super) fn request_samples() -> Vec<IpcRequest> {
    samples!(IpcRequest {
        Unlock {
            identity: "identity".into(),
            passphrase: rekindle_test_fixtures::PASSPHRASE_SPOKEN.to_owned().into(),
        },
        Lock,
        Logout,
        Status,
        Shutdown,
        IdentityCreate {
            display_name: Some("option".into()),
            passphrase: rekindle_test_fixtures::PASSPHRASE_SPOKEN.to_owned().into(),
        },
        IdentityList,
        IdentityShow,
        IdentityExport { passphrase: rekindle_test_fixtures::PASSPHRASE_SPOKEN.to_owned().into() },
        IdentityImport {
            archive: "archive".into(),
            passphrase: rekindle_test_fixtures::PASSPHRASE_SPOKEN.to_owned().into(),
        },
        IdentityRotate { passphrase: rekindle_test_fixtures::PASSPHRASE_SPOKEN.to_owned().into() },
        IdentityDelete { identity: "identity".into() },
        IdentityWipe,
        QuickWipeArm {
            duress_passphrase: rekindle_test_fixtures::PASSPHRASE_SPOKEN.to_owned().into(),
            shortcut: Some("option".into()),
        },
        QuickWipeDisarm,
        QuickWipeTrigger,
        IdentitySafetyNumber { peer: "peer".into() },
        IdentityMarkVerified { peer: "peer".into() },
        IdentityClearVerification { peer: "peer".into() },
        FriendAddFromCode {
            code: "code".into(),
            message: "message".into(),
        },
        FriendAccept { public_key: "public-key".into() },
        FriendReject { public_key: "public-key".into() },
        FriendRemove { public_key: "public-key".into() },
        FriendList,
        FriendRequests,
        FriendCancelRequest { public_key: "public-key".into() },
        FriendRetryHandshake { public_key: "public-key".into() },
        FriendAddFromInvite { invite: "invite".into() },
        FriendInviteCreate,
        FriendInviteList,
        FriendInviteCancel { invite_id: "invite-id".into() },
        FriendCode,
        FriendTokenRotate,
        FriendBlock { public_key: "public-key".into() },
        FriendUnblock { public_key: "public-key".into() },
        FriendBlockedList,
        FriendSetNickname {
            public_key: "public-key".into(),
            nickname: Some("option".into()),
        },
        FriendGroupCreate { name: "name".into() },
        FriendGroupRename {
            group_id: -5,
            name: "name".into(),
        },
        FriendGroupMove {
            public_key: "public-key".into(),
            group_id: Some(-5),
        },
        FriendGroupDelete { group_id: -5 },
        SessionResetStart { public_key: "public-key".into() },
        SessionReinitiate { public_key: "public-key".into() },
        SessionResetAccept { public_key: "public-key".into() },
        SessionResetDecline { public_key: "public-key".into() },
        IdentityRotationAccept {
            public_key: "public-key".into(),
            new_key: "new-key".into(),
        },
        IdentityRotationDecline {
            public_key: "public-key".into(),
            new_key: "new-key".into(),
        },
        Community => community_request_samples,
        Transfer => transfer_request_samples,
        LocalSearch {
            scope: LocalSearchScope::Conversation { conversation_id: "conversation".into() },
            query: "query".into(),
        },
        DmSend {
            peer_key: "peer-key".into(),
            body: "body".into(),
            reply_to: Some("option".into()),
        },
        DmTyping {
            peer_key: "peer-key".into(),
            typing: true,
        },
        DmInbox { limit: 3 },
        DmHistory {
            peer_key: "peer-key".into(),
            limit: 3,
            before: Some(-5),
        },
        DmMarkRead {
            peer_key: "peer-key".into(),
            rendered_through: Some("option".into()),
        },
        OutboxRetry { client_id: "client-id".into() },
        OutboxDiscard { client_id: "client-id".into() },
        GroupDm => group_dm_request_samples,
        GroupCall => group_call_request_samples,
        Lobby => lobby_request_samples,
        DisappearingSet {
            conversation: "conversation".into(),
            seconds: 3,
        },
        DisappearingGet { conversation: "conversation".into() },
        IntentCommit {
            intent_id: IntentId::v7(1_000, [7; 10]),
            proof: IntentProof::Passphrase(rekindle_test_fixtures::PASSPHRASE_SPOKEN.to_owned().into()),
        },
        IntentCancel { intent_id: IntentId::v7(1_000, [7; 10]) },
        IntentListHeld,
        Undo { id: IntentId::v7(1_000, [7; 10]) },
        Subscribe {
            filters: vec![SubscriptionFilter::all()],
            from: Some(Cursor { epoch: 1, seq: 2 }),
        },
        Unsubscribe { filters: vec![SubscriptionFilter::all()] },
        PrekeyStatus,
        PresenceSet { status: SessionStatus::Away },
        PresenceSetMessage { message: "message".into() },
        PresenceGet,
        GameTotalsGet,
        FriendGameTotalsGet { public_key: "public-key".into() },
        ProfileBioGet,
        FriendBioGet { public_key: "public-key".into() },
        ProfileSetBio { bio: "bio".into() },
        ProfileSetNickname { display_name: "display-name".into() },
        SetReadReceiptsEnabled { enabled: true },
        SetShareGameTotals { enabled: true },
        SetGameDetection { enabled: true },
        SetAutoAway { minutes: 3 },
        SetShareCurrentGame { enabled: true },
        SetKeepActivityLog { enabled: true },
        ActivityList {
            before: Some(-5),
            limit: 2,
        },
        InfoviewGet {
            subject: InfoviewSubject::Community { community: "community".into() },
            window: "window".into(),
        },
        HiddenGamesGet,
        GameHide { game_id: 3 },
        GameUnhide { game_id: 3 },
        InstalledGamesGet,
        GameLaunch {
            game_id: 3,
            server: Some(server_address()),
            source: JoinSource::Favourite,
        },
        Servers => servers_request_samples,
        GameInviteSend {
            public_key: "public-key".into(),
            game_id: 3,
            server: server_address(),
        },
        ProfileSetAvatar {
            image: vec![0, 1, 255],
            kind: ImageKind::Png,
        },
        AvatarGet { public_key: "public-key".into() },
        SkinList,
        SkinImport { bytes: vec![0, 1, 255] },
        SkinRemove { id: "id".into() },
        SkinSelect { id: "id".into() },
        SkinSetLogin { id: "id".into() },
        SkinKeep {
            id: "id".into(),
            keep: true,
        },
        SkinGet { id: Some("option".into()) },
        SkinFile { path: "path".into() },
        SkinFrames,
        SkinValidateDraft { draft: skin_draft() },
        SkinDraftStart { id: Some("option".into()) },
        SkinExportDraft {
            draft: skin_draft(),
            path: "path".into(),
        },
        SkinDraftCheck { draft: skin_draft() },
        SkinExportSchema { path: "path".into() },
        RunSkinAction {
            window: "window".into(),
            node: "node".into(),
            action: SkinAction::DragWindow,
        },
        SkinSelectionSet {
            window: "window".into(),
            selection: Some(SkinSelection::Friend { public_key: "friend".into() }),
        },
        SkinApplyFailed {
            window: "window".into(),
            skin: Some("option".into()),
            cause: SkinApplyFailure::load_timeout(),
        },
        GamePresenceSet {
            game_name: "game-name".into(),
            game_id: Some(3),
            elapsed_seconds: 3,
            server_address: Some("option".into()),
        },
        GamePresenceClear,
        AuditVerify,
        AuditExport {
            since: 7,
            path: "path".into(),
        },
        LinkOpen { url: "url".into() },
        VoiceJoin {
            community: "community".into(),
            channel: "channel".into(),
            muted: true,
            deafened: true,
        },
        VoiceLeave,
        NetworkStatus,
        NetworkPeers,
        AgentRegister {
            name: "name".into(),
            agent_type: AgentType::Human,
            capabilities: vec!["one".into(), "two".into()],
        },
        AgentRevoke { name: "name".into() },
        PolicyReload,
        PermissionCatalogue,
        MediaDevicesGet,
        SetMediaDevice {
            choice: rekindle_types::preferences::MediaDeviceChoice::Input {
                id: Some("mic".into()),
            },
        },
        #[cfg(all(feature = "webdriver-test", debug_assertions))]
        WebdriverPostSkippingLocalPermission {
            channel: "channel".into(),
            body: "body".into(),
            reply_to: Some("option".into()),
        },
        #[cfg(all(feature = "webdriver-test", debug_assertions))]
        WebdriverHoldGovernanceOps { community: "community".into() },
        #[cfg(all(feature = "webdriver-test", debug_assertions))]
        WebdriverReleaseGovernanceOps { community: "community".into() },
    })
}

fn group_call_request_samples() -> Vec<GroupCallRequest> {
    samples!(GroupCallRequest {
        Start { group_id: "01".repeat(16), invitees: vec!["02".repeat(32)], video: true },
        Join { call_id: "03".repeat(16) },
        Decline { call_id: "03".repeat(16) },
        End { call_id: "03".repeat(16) },
        MuteCaller { peer: "02".repeat(32), duration_ms: 60_000 },
        Status { call_id: "03".repeat(16) },
    })
}

fn group_dm_request_samples() -> Vec<GroupDmRequest> {
    samples!(GroupDmRequest {
        Create {
            name: "name".into(),
            members: vec!["one".into(), "two".into()],
            origin_peer: Some("option".into()),
        },
        Accept { group_id: "group-id".into() },
        Decline { group_id: "group-id".into() },
        Leave { group_id: "group-id".into() },
        Rename {
            group_id: "group-id".into(),
            name: "name".into(),
        },
        Invite {
            group_id: "group-id".into(),
            members: vec!["one".into(), "two".into()],
        },
        Send {
            group_id: "group-id".into(),
            body: "body".into(),
            reply_to: Some("option".into()),
        },
        Typing {
            group_id: "group-id".into(),
            typing: true,
        },
        List,
        Messages {
            group_id: "group-id".into(),
            limit: 3,
            before: Some(-5),
        },
        MarkRead { group_id: "group-id".into() },
    })
}

fn lobby_request_samples() -> Vec<LobbyRequest> {
    samples!(LobbyRequest {
        Host { group_id: "group-id".into() },
        Join {
            group_id: "group-id".into(),
            lobby_id: "lobby-id".into(),
        },
        Leave {
            group_id: "group-id".into(),
            lobby_id: "lobby-id".into(),
        },
        Close {
            group_id: "group-id".into(),
            lobby_id: "lobby-id".into(),
        },
        Launch {
            group_id: "group-id".into(),
            lobby_id: "lobby-id".into(),
            server: Some(server_address()),
        },
        Get { group_id: "group-id".into() },
    })
}

fn servers_request_samples() -> Vec<ServersRequest> {
    samples!(ServersRequest {
        View,
        RecentRemove {
            game_id: 3,
            server: server_address(),
        },
        FavouritesGet,
        FavouriteAdd {
            game_id: 3,
            server: server_address(),
            label: "label".into(),
        },
        FavouriteRemove {
            game_id: 3,
            server: server_address(),
        },
        Refresh,
    })
}

fn transfer_request_samples() -> Vec<TransferRequest> {
    samples!(TransferRequest {
        List,
        Start {
            attachment_id: "attachment-id".into(),
            target: TransferTarget::Channel { community: "community".into(), channel_id: "channel".into() },
            dest: Some("option".into()),
        },
        Stop { attachment_id: "attachment-id".into() },
        Open { attachment_id: "attachment-id".into() },
        Remove {
            attachment_id: "attachment-id".into(),
            delete_file: true,
        },
    })
}
