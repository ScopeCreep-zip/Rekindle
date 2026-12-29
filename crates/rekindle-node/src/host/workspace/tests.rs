use rekindle_ipc::protocol::{IpcRequest, WorkspaceRequest};
use rekindle_ipc::{Caller, HostApi as _};
use rekindle_workspace::session::{Refusal, Revision};
use rekindle_workspace::target::{TabKey, Target};

use super::*;
use crate::host::test_fixtures::{create_ann, offline_host};
use crate::host::Host;

fn name(text: &str) -> SessionName {
    SessionName::try_from(text.to_owned()).unwrap()
}

fn community(letter: char) -> Community {
    let key = std::iter::repeat_n(letter, 43).collect::<String>();
    Community::try_from(format!("VLD0:{key}")).unwrap()
}

fn open_threads() -> Change {
    Change::Session(Op::OpenPane {
        target: Target::Threads,
        kept: true,
    })
}

async fn ask(host: &Host, request: WorkspaceRequest) -> serde_json::Value {
    match host
        .call(Caller::shell(), IpcRequest::Workspace(request))
        .await
    {
        IpcResponse::Ok { data, .. } => data,
        other => panic!("refused: {other:?}"),
    }
}

async fn unlock(host: &Host, identity: &str) {
    let unlock = IpcRequest::from(rekindle_ipc::protocol::identity::Unlock {
        identity: identity.to_owned(),
        proof: rekindle_types::unlock::UnlockProof::Passphrase(
            rekindle_test_fixtures::PASSPHRASE.into(),
        ),
    });
    let answer = host.call(Caller::shell(), unlock).await;
    assert!(matches!(answer, IpcResponse::Ok { .. }), "{answer:?}");
}

#[tokio::test]
async fn a_change_just_before_a_lock_is_there_after_the_unlock() {
    let dir = tempfile::tempdir().unwrap();
    let host = offline_host(&dir).await;
    let ann = create_ann(&host).await.public_key;
    let first: Vec<SessionEntry> =
        serde_json::from_value(ask(&host, WorkspaceRequest::WorkspaceList).await).unwrap();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].name, name(FIRST_SESSION));

    let session = first[0].id.clone();
    let change = WorkspaceRequest::WorkspaceChange {
        session: session.clone(),
        change: open_threads(),
    };
    let changed: ChangeAnswer = serde_json::from_value(ask(&host, change).await).unwrap();
    assert_eq!(changed.workspace.session().revision(), Revision(1));

    let out = host
        .call(
            Caller::shell(),
            IpcRequest::from(rekindle_ipc::protocol::identity::Lock),
        )
        .await;
    assert!(matches!(out, IpcResponse::Ok { .. }), "{out:?}");
    assert!(
        host.ctx.sessions().is_empty(),
        "a locked Host shows nothing"
    );

    unlock(&host, &ann).await;
    assert_eq!(host.ctx.workspace(&session).unwrap(), changed.workspace);
    host.shutdown().await.unwrap();
}

#[tokio::test]
async fn changes_from_two_terminals_get_one_order() {
    let dir = tempfile::tempdir().unwrap();
    let host = offline_host(&dir).await;
    create_ann(&host).await;
    let id = host.ctx.sessions()[0].id.clone();
    for terminal in [1, 2, 1] {
        let changed = host
            .ctx
            .change_session(&id, open_threads(), ConnId::Bus(terminal));
        assert_eq!(changed.unwrap().opened.len(), 1);
    }
    let workspace = host.ctx.workspace(&id).unwrap();
    assert_eq!(workspace.session().revision(), Revision(3));
    assert_eq!(workspace.session().panes(&TabKey::Home).unwrap().len(), 3);

    let refused = host
        .ctx
        .change_session(&id, Change::Session(Op::Reopen), ConnId::Bus(1));
    assert_eq!(
        refused,
        Err(SessionError::Refused(Refusal::NothingClosed.into()))
    );
    assert_eq!(host.ctx.workspace(&id).unwrap(), workspace);
    host.shutdown().await.unwrap();
}

#[tokio::test]
async fn deleting_the_last_session_leaves_one_to_attach_to() {
    let dir = tempfile::tempdir().unwrap();
    let host = offline_host(&dir).await;
    create_ann(&host).await;
    let id = host.ctx.sessions()[0].id.clone();
    host.ctx.delete_session(&id).unwrap();
    assert_eq!(host.ctx.workspace(&id), Err(SessionError::Deleted));
    let live = |sessions: Vec<SessionEntry>| sessions.iter().filter(|s| !s.deleted).count();
    assert_eq!(live(host.ctx.sessions()), 1);
    assert_eq!(
        host.ctx.reopen_session(&id),
        Err(SessionError::NameTaken),
        "the new first session has its name"
    );
    let other = host.ctx.sessions()[1].id.clone();
    let rename = Change::Session(Op::Rename(name("other")));
    host.ctx
        .change_session(&other, rename, ConnId::Shell)
        .unwrap();
    host.ctx.reopen_session(&id).unwrap();
    assert_eq!(live(host.ctx.sessions()), 2);
    host.shutdown().await.unwrap();
}

#[tokio::test]
async fn a_community_we_left_is_closed_in_every_session() {
    let dir = tempfile::tempdir().unwrap();
    let host = offline_host(&dir).await;
    create_ann(&host).await;
    let first = host.ctx.sessions()[0].id.clone();
    let second = host.ctx.create_session(name("release")).unwrap().id;
    for id in [&first, &second] {
        for letter in ['a', 'b'] {
            let open = Change::Session(Op::OpenTab(community(letter)));
            host.ctx.change_session(id, open, ConnId::Shell).unwrap();
        }
    }
    let left = SubscriptionEvent::Membership(MembershipEvent::Forgotten {
        community: community('a').as_str().to_owned(),
        posting_disabled_reason: None,
    });
    follow(&host.ctx, &left);
    for id in [&first, &second] {
        let workspace = host.ctx.workspace(id).unwrap();
        let tabs: Vec<_> = workspace.session().tabs().collect();
        assert_eq!(tabs, [TabKey::Home, TabKey::Community(community('b'))]);
    }
    host.shutdown().await.unwrap();
}
