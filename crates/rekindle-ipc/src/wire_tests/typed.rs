//! One sample of each request of the domains whose requests are types. A
//! domain's own list of names says how many it has, so a request added
//! without a row here fails.

use std::collections::BTreeMap;

use rekindle_types::dto::skin::{
    OriginalLicence, RegionFit, SkinBase, SkinContrast, SkinCredits, TokenValue,
};
use rekindle_types::dto::skin_action::SkinAction;
use rekindle_types::dto::skin_draft::{SkinDraft, SkinDraftRegion};
use rekindle_types::dto::skin_library::SkinApplyFailure;
use rekindle_types::dto::skin_run::SkinSelection;
use rekindle_types::unlock::EnrolledSshKey;

use crate::protocol::{
    DisappearingRequest, DmRequest, FactorRequest, FriendRequest, GroupDmRequest, IdentityRequest,
    LobbyRequest, NodeRequest, OutboxRequest, QuickWipeRequest, SkinRequest,
};

use super::history_cursor;

/// `rows`, once they are one of each name in `names`.
fn one_of_each<D>(rows: Vec<D>, names: &[&str], name: fn(&D) -> &'static str) -> Vec<D> {
    let seen: std::collections::HashSet<_> = rows.iter().map(name).collect();
    assert_eq!(seen.len(), names.len(), "one row for each of {names:?}");
    assert_eq!(rows.len(), names.len(), "no request twice in {names:?}");
    rows
}

pub(super) fn identity_request_samples() -> Vec<IdentityRequest> {
    use crate::protocol::identity::{
        Create, Delete, Export, Import, List, Lock, Logout, Rotate, Show, Unlock,
    };
    let passphrase = || rekindle_test_fixtures::PASSPHRASE_SPOKEN.to_owned().into();
    let rows: Vec<IdentityRequest> = vec![
        Create {
            display_name: Some("option".into()),
            passphrase: passphrase(),
        }
        .into(),
        List.into(),
        Unlock {
            identity: "identity".into(),
            proof: rekindle_types::unlock::UnlockProof::SshKey {
                id: [7; 32],
                signature: vec![0, 1, 255].into(),
            },
        }
        .into(),
        Lock.into(),
        Logout.into(),
        Show.into(),
        Export {
            passphrase: passphrase(),
        }
        .into(),
        Import {
            archive: "archive".into(),
            passphrase: passphrase(),
        }
        .into(),
        Rotate {
            passphrase: passphrase(),
        }
        .into(),
        Delete {
            identity: "identity".into(),
        }
        .into(),
    ];
    one_of_each(rows, IdentityRequest::NAMES, IdentityRequest::name)
}

pub(super) fn node_request_samples() -> Vec<NodeRequest> {
    use crate::protocol::node::{Shutdown, Status, Wipe};
    let rows: Vec<NodeRequest> = vec![Status.into(), Shutdown.into(), Wipe.into()];
    one_of_each(rows, NodeRequest::NAMES, NodeRequest::name)
}

pub(super) fn quick_wipe_request_samples() -> Vec<QuickWipeRequest> {
    use crate::protocol::quick_wipe::{Arm, Disarm, Trigger};
    let rows: Vec<QuickWipeRequest> = vec![
        Arm {
            duress_passphrase: rekindle_test_fixtures::PASSPHRASE_SPOKEN.to_owned().into(),
            shortcut: Some("option".into()),
        }
        .into(),
        Disarm.into(),
        Trigger.into(),
    ];
    one_of_each(rows, QuickWipeRequest::NAMES, QuickWipeRequest::name)
}

pub(super) fn group_dm_request_samples() -> Vec<GroupDmRequest> {
    use crate::protocol::group_dm::{
        Accept, Create, Decline, Invite, Leave, List, Messages, Rename, Send, Typing,
    };
    let group_id = || String::from("group-id");
    let rows: Vec<GroupDmRequest> = vec![
        Create {
            name: "name".into(),
            members: vec!["one".into(), "two".into()],
            origin_peer: Some("option".into()),
        }
        .into(),
        Accept {
            group_id: group_id(),
        }
        .into(),
        Decline {
            group_id: group_id(),
        }
        .into(),
        Leave {
            group_id: group_id(),
        }
        .into(),
        Rename {
            group_id: group_id(),
            name: "name".into(),
        }
        .into(),
        Invite {
            group_id: group_id(),
            members: vec!["one".into(), "two".into()],
        }
        .into(),
        Send {
            group_id: group_id(),
            body: "body".into(),
            reply_to: Some("option".into()),
            draft: Some(4),
        }
        .into(),
        Typing {
            group_id: group_id(),
            typing: true,
        }
        .into(),
        List.into(),
        Messages {
            group_id: group_id(),
            limit: 3,
            before: Some(history_cursor()),
        }
        .into(),
    ];
    one_of_each(rows, GroupDmRequest::NAMES, GroupDmRequest::name)
}

pub(super) fn lobby_request_samples() -> Vec<LobbyRequest> {
    use crate::protocol::lobby::{Close, Get, Host, Join, Launch, Leave};
    let group_id = || String::from("group-id");
    let lobby_id = || String::from("lobby-id");
    let server = rekindle_types::game_server::ServerAddress::parse("127.0.0.1:27015")
        .expect("server address sample");
    let rows: Vec<LobbyRequest> = vec![
        Host {
            group_id: group_id(),
        }
        .into(),
        Join {
            group_id: group_id(),
            lobby_id: lobby_id(),
        }
        .into(),
        Leave {
            group_id: group_id(),
            lobby_id: lobby_id(),
        }
        .into(),
        Close {
            group_id: group_id(),
            lobby_id: lobby_id(),
        }
        .into(),
        Launch {
            group_id: group_id(),
            lobby_id: lobby_id(),
            server: Some(server),
        }
        .into(),
        Get {
            group_id: group_id(),
        }
        .into(),
    ];
    one_of_each(rows, LobbyRequest::NAMES, LobbyRequest::name)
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

pub(super) fn dm_request_samples() -> Vec<DmRequest> {
    use crate::protocol::dm::{History, Inbox, Send, Typing};
    let peer = || String::from("peer-key");
    let rows: Vec<DmRequest> = vec![
        Send {
            peer_key: peer(),
            body: "body".into(),
            reply_to: Some("option".into()),
            draft: Some(4),
        }
        .into(),
        Typing {
            peer_key: peer(),
            typing: true,
        }
        .into(),
        Inbox {
            peer_key: Some(peer()),
            limit: 3,
        }
        .into(),
        History {
            peer_key: peer(),
            limit: 3,
            before: Some(history_cursor()),
        }
        .into(),
    ];
    one_of_each(rows, DmRequest::NAMES, DmRequest::name)
}

pub(super) fn outbox_request_samples() -> Vec<OutboxRequest> {
    use crate::protocol::outbox::{Discard, Retry};
    let id = || String::from("client-id");
    let rows: Vec<OutboxRequest> = vec![
        Retry { client_id: id() }.into(),
        Discard { client_id: id() }.into(),
    ];
    one_of_each(rows, OutboxRequest::NAMES, OutboxRequest::name)
}

pub(super) fn disappearing_request_samples() -> Vec<DisappearingRequest> {
    use crate::protocol::disappearing::{Get, Set};
    let conversation = || String::from("conversation");
    let rows: Vec<DisappearingRequest> = vec![
        Set {
            conversation: conversation(),
            seconds: 3,
        }
        .into(),
        Get {
            conversation: conversation(),
        }
        .into(),
    ];
    one_of_each(rows, DisappearingRequest::NAMES, DisappearingRequest::name)
}

pub(super) fn friend_request_samples() -> Vec<FriendRequest> {
    use crate::protocol::friend::{
        Accept, AddFromCode, AddFromInvite, Block, BlockedList, CancelRequest, ClearVerification,
        Code, GroupCreate, GroupDelete, GroupMove, GroupRename, InviteCancel, InviteCreate,
        InviteList, List, MarkVerified, Reinitiate, Reject, Remove, Requests, ResetAccept,
        ResetDecline, ResetStart, RetryHandshake, RotationAccept, RotationDecline, SafetyNumber,
        SetNickname, TokenRotate, Unblock,
    };
    let key = || String::from("public-key");
    let rows: Vec<FriendRequest> = vec![
        AddFromCode {
            code: "code".into(),
            message: "message".into(),
        }
        .into(),
        Accept { public_key: key() }.into(),
        Reject { public_key: key() }.into(),
        Remove { public_key: key() }.into(),
        List.into(),
        Requests.into(),
        CancelRequest { public_key: key() }.into(),
        RetryHandshake { public_key: key() }.into(),
        AddFromInvite {
            invite: "invite".into(),
        }
        .into(),
        InviteCreate.into(),
        InviteList.into(),
        InviteCancel {
            invite_id: "invite-id".into(),
        }
        .into(),
        Code.into(),
        TokenRotate.into(),
        Block { public_key: key() }.into(),
        Unblock { public_key: key() }.into(),
        BlockedList.into(),
        SetNickname {
            public_key: key(),
            nickname: Some("option".into()),
        }
        .into(),
        GroupCreate {
            name: "name".into(),
        }
        .into(),
        GroupRename {
            group_id: -5,
            name: "name".into(),
        }
        .into(),
        GroupMove {
            public_key: key(),
            group_id: Some(-5),
        }
        .into(),
        GroupDelete { group_id: -5 }.into(),
        ResetStart { public_key: key() }.into(),
        Reinitiate { public_key: key() }.into(),
        ResetAccept { public_key: key() }.into(),
        ResetDecline { public_key: key() }.into(),
        RotationAccept {
            public_key: key(),
            new_key: "new-key".into(),
        }
        .into(),
        RotationDecline {
            public_key: key(),
            new_key: "new-key".into(),
        }
        .into(),
        SafetyNumber {
            peer: "peer".into(),
        }
        .into(),
        MarkVerified {
            peer: "peer".into(),
        }
        .into(),
        ClearVerification {
            peer: "peer".into(),
        }
        .into(),
    ];
    one_of_each(rows, FriendRequest::NAMES, FriendRequest::name)
}

pub(super) fn skin_request_samples() -> Vec<SkinRequest> {
    use crate::protocol::skin::{
        ApplyFailed, DraftCheck, DraftStart, ExportDraft, ExportSchema, File, Frames, Get, Import,
        Keep, List, Remove, RunAction, Select, SelectionSet, SetLogin, ValidateDraft,
    };
    let id = || String::from("id");
    let rows: Vec<SkinRequest> = vec![
        List.into(),
        Import {
            bytes: vec![0, 1, 255],
        }
        .into(),
        Remove { id: id() }.into(),
        Select { id: id() }.into(),
        SetLogin { id: id() }.into(),
        Keep {
            id: id(),
            keep: true,
        }
        .into(),
        Get {
            id: Some("option".into()),
        }
        .into(),
        File {
            path: "path".into(),
        }
        .into(),
        Frames.into(),
        ValidateDraft {
            draft: skin_draft(),
        }
        .into(),
        DraftStart {
            id: Some("option".into()),
        }
        .into(),
        ExportDraft {
            draft: skin_draft(),
            path: "path".into(),
        }
        .into(),
        DraftCheck {
            draft: skin_draft(),
        }
        .into(),
        ExportSchema {
            path: "path".into(),
        }
        .into(),
        RunAction::press("window".into(), "node".into(), SkinAction::DragWindow).into(),
        SelectionSet {
            window: "window".into(),
            selection: Some(SkinSelection::Friend {
                public_key: "friend".into(),
            }),
        }
        .into(),
        ApplyFailed {
            window: "window".into(),
            skin: Some("option".into()),
            cause: SkinApplyFailure::load_timeout(),
        }
        .into(),
    ];
    one_of_each(rows, SkinRequest::NAMES, SkinRequest::name)
}

pub(super) fn factor_request_samples() -> Vec<FactorRequest> {
    use crate::protocol::factor::{Query, SshKeyEnrol, SshKeyList, SshKeyRevoke};
    let key = EnrolledSshKey {
        id: [7; 32],
        public_key: "ssh-ed25519 key".into(),
    };
    let rows: Vec<FactorRequest> = vec![
        Query {
            identity: "identity".into(),
        }
        .into(),
        SshKeyEnrol {
            key,
            signature: vec![0, 1, 255].into(),
        }
        .into(),
        SshKeyList.into(),
        SshKeyRevoke { id: [7; 32] }.into(),
    ];
    one_of_each(rows, FactorRequest::NAMES, FactorRequest::name)
}
