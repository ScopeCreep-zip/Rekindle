use rekindle_types::draft::Draft;
use rekindle_types::dto::local_search::LocalSearchScope;
use rekindle_types::dto::transfer::TransferTarget;
use rekindle_types::epoch::Epoch;
use rekindle_types::game_server::{JoinSource, ServerAddress};
use rekindle_types::image_kind::ImageKind;
use rekindle_types::intent::{IntentId, IntentProof};
use rekindle_types::presence::SessionStatus;
use rekindle_types::read_position::{MessageRef, Seen};
use rekindle_types::subscription_events::{ConversationRef, Cursor, SubscriptionFilter};
use rekindle_workspace::layout::{PaneId, Side};
use rekindle_workspace::session::{SessionId, SessionName};
use rekindle_workspace::target::Target;
use rekindle_workspace::workspace::Change;

use crate::message::AgentType;
use crate::protocol::{
    DraftRequest, FollowingRequest, GroupCallRequest, InfoviewSubject, IpcRequest, ReadingRequest,
    ServersRequest, TransferRequest, WorkspaceRequest,
};

use super::community::community_request_samples;
use super::history_cursor;
use super::typed::{
    disappearing_request_samples, dm_request_samples, factor_request_samples,
    friend_request_samples, group_dm_request_samples, identity_request_samples,
    lobby_request_samples, node_request_samples, outbox_request_samples,
    quick_wipe_request_samples, skin_request_samples,
};

fn server_address() -> ServerAddress {
    ServerAddress::parse("127.0.0.1:27015").expect("server address sample")
}

pub(super) fn request_samples() -> Vec<IpcRequest> {
    samples!(IpcRequest {
        Identity => identity_request_samples,
        Factor => factor_request_samples,
        Node => node_request_samples,
        QuickWipe => quick_wipe_request_samples,
        Friend => friend_request_samples,
        Community => community_request_samples,
        Transfer => transfer_request_samples,
        LocalSearch {
            scope: LocalSearchScope::Conversation { conversation_id: "conversation".into() },
            query: "query".into(),
        },
        Dm => dm_request_samples,
        Reading => reading_request_samples,
        Following => following_request_samples,
        Draft => draft_request_samples,
        Workspace => workspace_request_samples,
        Outbox => outbox_request_samples,
        GroupDm => group_dm_request_samples,
        GroupCall => group_call_request_samples,
        Lobby => lobby_request_samples,
        Disappearing => disappearing_request_samples,
        IntentCommit {
            intent_id: IntentId::v7(1_000, [7; 10]),
            proof: IntentProof::Passphrase(rekindle_test_fixtures::PASSPHRASE_SPOKEN.to_owned().into()),
        },
        IntentCancel { intent_id: IntentId::v7(1_000, [7; 10]) },
        IntentListHeld,
        Undo { id: IntentId::v7(1_000, [7; 10]) },
        Subscribe {
            filters: vec![SubscriptionFilter::all()],
            from: Some(Cursor { epoch: Epoch::restored(1), seq: 2 }),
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
        Skin => skin_request_samples,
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

fn reading_request_samples() -> Vec<ReadingRequest> {
    let message = || MessageRef {
        author: "author".into(),
        message_id: "message-id".into(),
    };
    samples!(ReadingRequest {
        MarkRead {
            conversation: ConversationRef::thread("community", "thread"),
            seen: Seen::Messages(vec![message()]),
        },
        MarkUnread {
            conversation: ConversationRef::dm("peer-key"),
            from: message(),
        },
        UnreadList,
    })
}

fn following_request_samples() -> Vec<FollowingRequest> {
    samples!(FollowingRequest {
        ThreadFollow {
            community: "community".into(),
            thread_id: "thread-id".into(),
            following: true,
        },
        ThreadsFollowed {
            limit: 3,
            before: Some(history_cursor()),
        },
    })
}

fn draft_request_samples() -> Vec<DraftRequest> {
    let conversation = || ConversationRef::group("group-id");
    samples!(DraftRequest {
        DraftList,
        DraftGet { conversation: conversation() },
        DraftSave {
            conversation: conversation(),
            from: 3,
            draft: Draft {
                text: "text".into(),
                caret: 2,
                reply_to: Some("option".into()),
            },
        },
    })
}

fn workspace_request_samples() -> Vec<WorkspaceRequest> {
    let session = || SessionId::try_from("01".repeat(16)).expect("session id sample");
    let name = SessionName::try_from("release".to_owned()).expect("session name sample");
    samples!(WorkspaceRequest {
        WorkspaceList,
        WorkspaceCreate { name: name },
        WorkspaceGet { session: session() },
        WorkspaceChange {
            session: session(),
            change: Change::OpenBeside {
                target: Target::Threads,
                kept: true,
                beside: PaneId(2),
                side: Side::Right,
            },
        },
        WorkspaceDelete { session: session() },
        WorkspaceReopen { session: session() },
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
