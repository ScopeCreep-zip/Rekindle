//! One sample of each request about what is this identity's own: what it has
//! read, follows, typed and has open, and its voice session. As in
//! `super::typed`, a request added without a row here fails.

use rekindle_types::draft::Draft;
use rekindle_types::game_server::JoinSource;
use rekindle_types::image_kind::ImageKind;
use rekindle_types::preferences::MediaDeviceChoice;
use rekindle_types::presence::SessionStatus;
use rekindle_types::read_position::{MessageRef, Seen};
use rekindle_types::subscription_events::ConversationRef;
use rekindle_workspace::layout::{PaneId, Side};
use rekindle_workspace::session::{SessionId, SessionName};
use rekindle_workspace::target::Target;
use rekindle_workspace::workspace::Change as WorkspaceChange;

use crate::protocol::{
    DraftRequest, FollowingRequest, GameRequest, PreferencesRequest, PresenceRequest,
    ProfileRequest, ReadingRequest, VoiceRequest, WorkspaceRequest,
};

use super::history_cursor;
use super::requests::server_address;
use super::typed::one_of_each;

pub(super) fn reading_request_samples() -> Vec<ReadingRequest> {
    use crate::protocol::reading::{MarkRead, MarkUnread, UnreadList};
    let message = || MessageRef {
        author: "author".into(),
        message_id: "message-id".into(),
    };
    let rows: Vec<ReadingRequest> = vec![
        MarkRead {
            conversation: ConversationRef::thread("community", "thread"),
            seen: Seen::Messages(vec![message()]),
        }
        .into(),
        MarkUnread {
            conversation: ConversationRef::dm("peer-key"),
            from: message(),
        }
        .into(),
        UnreadList.into(),
    ];
    one_of_each(rows, ReadingRequest::NAMES, ReadingRequest::name)
}

pub(super) fn following_request_samples() -> Vec<FollowingRequest> {
    use crate::protocol::following::{ThreadFollow, ThreadsFollowed};
    let rows: Vec<FollowingRequest> = vec![
        ThreadFollow {
            community: "community".into(),
            thread_id: "thread-id".into(),
            following: true,
        }
        .into(),
        ThreadsFollowed {
            limit: 3,
            before: Some(history_cursor()),
        }
        .into(),
    ];
    one_of_each(rows, FollowingRequest::NAMES, FollowingRequest::name)
}

pub(super) fn draft_request_samples() -> Vec<DraftRequest> {
    use crate::protocol::drafts::{Get, List, Save};
    let conversation = || ConversationRef::group("group-id");
    let rows: Vec<DraftRequest> = vec![
        List.into(),
        Get {
            conversation: conversation(),
        }
        .into(),
        Save {
            conversation: conversation(),
            from: 3,
            draft: Draft {
                text: "text".into(),
                caret: 2,
                reply_to: Some("option".into()),
            },
        }
        .into(),
    ];
    one_of_each(rows, DraftRequest::NAMES, DraftRequest::name)
}

pub(super) fn workspace_request_samples() -> Vec<WorkspaceRequest> {
    use crate::protocol::workspace::{Change, Create, Delete, Get, List, Reopen};
    let session = || SessionId::try_from("01".repeat(16)).expect("session id sample");
    let name = SessionName::try_from("release".to_owned()).expect("session name sample");
    let rows: Vec<WorkspaceRequest> = vec![
        List.into(),
        Create { name }.into(),
        Get { session: session() }.into(),
        Change {
            session: session(),
            change: WorkspaceChange::OpenBeside {
                target: Target::Threads,
                kept: true,
                beside: PaneId(2),
                side: Side::Right,
            },
        }
        .into(),
        Delete { session: session() }.into(),
        Reopen { session: session() }.into(),
    ];
    one_of_each(rows, WorkspaceRequest::NAMES, WorkspaceRequest::name)
}

pub(super) fn presence_request_samples() -> Vec<PresenceRequest> {
    use crate::protocol::presence::{GameClear, GameSet, Get, Set, SetMessage};
    let rows: Vec<PresenceRequest> = vec![
        Set {
            status: SessionStatus::Away,
        }
        .into(),
        SetMessage {
            message: "message".into(),
        }
        .into(),
        Get.into(),
        GameSet {
            game_name: "game-name".into(),
            game_id: Some(3),
            elapsed_seconds: 3,
            server_address: Some("option".into()),
        }
        .into(),
        GameClear.into(),
    ];
    one_of_each(rows, PresenceRequest::NAMES, PresenceRequest::name)
}

pub(super) fn profile_request_samples() -> Vec<ProfileRequest> {
    use crate::protocol::profile::{
        AvatarGet, BioGet, FriendBioGet, SetAvatar, SetBio, SetNickname,
    };
    let public_key = || String::from("public-key");
    let rows: Vec<ProfileRequest> = vec![
        SetNickname {
            display_name: "display-name".into(),
        }
        .into(),
        BioGet.into(),
        FriendBioGet {
            public_key: public_key(),
        }
        .into(),
        SetBio { bio: "bio".into() }.into(),
        SetAvatar {
            image: vec![0, 1, 255],
            kind: ImageKind::Png,
        }
        .into(),
        AvatarGet {
            public_key: public_key(),
        }
        .into(),
    ];
    one_of_each(rows, ProfileRequest::NAMES, ProfileRequest::name)
}

pub(super) fn preferences_request_samples() -> Vec<PreferencesRequest> {
    use crate::protocol::preferences::{
        MediaDevicesGet, SetAutoAway, SetGameDetection, SetKeepActivityLog, SetMediaDevice,
        SetReadReceiptsEnabled, SetShareCurrentGame, SetShareGameTotals,
    };
    let rows: Vec<PreferencesRequest> = vec![
        SetReadReceiptsEnabled { enabled: true }.into(),
        SetShareGameTotals { enabled: true }.into(),
        SetGameDetection { enabled: true }.into(),
        SetAutoAway { minutes: 3 }.into(),
        SetShareCurrentGame { enabled: true }.into(),
        SetKeepActivityLog { enabled: true }.into(),
        MediaDevicesGet.into(),
        SetMediaDevice {
            choice: MediaDeviceChoice::Input {
                id: Some("mic".into()),
            },
        }
        .into(),
    ];
    one_of_each(rows, PreferencesRequest::NAMES, PreferencesRequest::name)
}

pub(super) fn game_request_samples() -> Vec<GameRequest> {
    use crate::protocol::game::{
        FriendTotalsGet, HiddenGet, Hide, InstalledGet, InviteSend, Launch, TotalsGet, Unhide,
    };
    let rows: Vec<GameRequest> = vec![
        TotalsGet.into(),
        FriendTotalsGet {
            public_key: "public-key".into(),
        }
        .into(),
        HiddenGet.into(),
        Hide { game_id: 3 }.into(),
        Unhide { game_id: 3 }.into(),
        InstalledGet.into(),
        Launch {
            game_id: 3,
            server: Some(server_address()),
            source: JoinSource::Favourite,
        }
        .into(),
        InviteSend {
            public_key: "public-key".into(),
            game_id: 3,
            server: server_address(),
        }
        .into(),
    ];
    one_of_each(rows, GameRequest::NAMES, GameRequest::name)
}

pub(super) fn voice_request_samples() -> Vec<VoiceRequest> {
    use crate::protocol::voice::{Join, Leave, SetDeafened, SetMuted, Status};
    let rows: Vec<VoiceRequest> = vec![
        Join {
            community: "community".into(),
            channel: "channel".into(),
            muted: true,
            deafened: true,
        }
        .into(),
        Leave.into(),
        Status.into(),
        SetMuted { muted: true }.into(),
        SetDeafened { deafened: true }.into(),
    ];
    one_of_each(rows, VoiceRequest::NAMES, VoiceRequest::name)
}
