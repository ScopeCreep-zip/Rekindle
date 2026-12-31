use rekindle_types::dto::local_search::LocalSearchScope;
use rekindle_types::dto::transfer::TransferTarget;
use rekindle_types::epoch::Epoch;
use rekindle_types::game_server::ServerAddress;
use rekindle_types::intent::{IntentId, IntentProof};
use rekindle_types::subscription_events::{Cursor, SubscriptionFilter};

use crate::message::AgentType;
use crate::protocol::{
    GroupCallRequest, HostRequest, InfoviewSubject, IpcRequest, ServersRequest, TransferRequest,
};

use super::community::community_request_samples;
use super::own::{
    draft_request_samples, following_request_samples, game_request_samples,
    preferences_request_samples, presence_request_samples, profile_request_samples,
    reading_request_samples, voice_request_samples, workspace_request_samples,
};
use super::typed::{
    disappearing_request_samples, dm_request_samples, factor_request_samples,
    friend_request_samples, group_dm_request_samples, identity_request_samples,
    lobby_request_samples, node_request_samples, outbox_request_samples,
    quick_wipe_request_samples, skin_request_samples,
};

pub(super) fn server_address() -> ServerAddress {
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
        Undo { id: IntentId::v7(1_000, [7; 10]) },
        Subscribe {
            filters: vec![SubscriptionFilter::all()],
            from: Some(Cursor { epoch: Epoch::restored(1), seq: 2 }),
        },
        Unsubscribe { filters: vec![SubscriptionFilter::all()] },
        Presence => presence_request_samples,
        Profile => profile_request_samples,
        Preferences => preferences_request_samples,
        Game => game_request_samples,
        Servers => servers_request_samples,
        Skin => skin_request_samples,
        Voice => voice_request_samples,
        Host => host_request_samples,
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

fn host_request_samples() -> Vec<HostRequest> {
    requests!(HostRequest in host {
        LocalSearch {
            scope: LocalSearchScope::Conversation { conversation_id: "conversation".into() },
            query: "query".into(),
        },
        PrekeyStatus,
        ActivityList {
            before: Some(-5),
            limit: 2,
        },
        InfoviewGet {
            subject: InfoviewSubject::Community { community: "community".into() },
            window: "window".into(),
        },
        AuditVerify,
        AuditExport {
            since: 7,
            path: "path".into(),
        },
        LinkOpen { url: "url".into() },
        NetworkStatus,
        NetworkPeers,
        AgentRegister {
            public_key: "31".repeat(32),
            name: "name".into(),
            agent_type: AgentType::Human,
            capabilities: vec!["one".into(), "two".into()],
        },
        AgentRevoke { name: "name".into() },
        PolicyReload,
        PermissionCatalogue,
        IntentListHeld,
    })
}

fn group_call_request_samples() -> Vec<GroupCallRequest> {
    requests!(GroupCallRequest in group_calls {
        Start { group_id: "01".repeat(16), invitees: vec!["02".repeat(32)], video: true },
        Join { call_id: "03".repeat(16) },
        Decline { call_id: "03".repeat(16) },
        End { call_id: "03".repeat(16) },
        MuteCaller { peer: "02".repeat(32), duration_ms: 60_000 },
        Status { call_id: "03".repeat(16) },
    })
}

fn servers_request_samples() -> Vec<ServersRequest> {
    requests!(ServersRequest in servers {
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
    requests!(TransferRequest in transfer {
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
