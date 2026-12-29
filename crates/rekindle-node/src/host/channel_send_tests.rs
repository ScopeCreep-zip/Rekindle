//! The Host's channel send (plan E3.1 E2b), offline: a member without
//! `SEND_MESSAGES` is refused before anything is stored or written, and a
//! send inside the channel's slowmode is refused.

use rekindle_channel::error::ChannelError;
use rekindle_governance::state::GovernanceState;
use rekindle_ipc::protocol::{DraftRequest, IpcRequest, IpcResponse};
use rekindle_ipc::HostApi as _;
use rekindle_types::draft::{Draft, DraftSaved, StoredDraft};
use rekindle_types::hybrid_time::HybridTime;
use rekindle_types::message::SendState;
use rekindle_types::own_post::{OwnPost, ShownPost};
use rekindle_types::subscription_events::ConversationRef;

use super::{create_ann, meta, offline_host, seed_governance, seed_registry_community};
use super::{signed_chain, CREATOR_RECORD};
use crate::host::adapters::channel::{refusal, HostChannel};
use crate::host::Host;

const SEND_CHANNEL: &str = "0123456789abcdef0123456789abcdef";

/// A text channel in Ann's `c1`, with its record key, its slowmode and our
/// last send in it, stored as a join stores them and loaded into the
/// community store by the unlock's restore; the merged governance grants
/// every member what a new community does.
async fn add_channel(
    host: &Host,
    owner: &str,
    slowmode_seconds: Option<u32>,
    last_send_ms: Option<i64>,
) {
    let o = owner.to_string();
    (host.ctx.db.current().unwrap())
        .call(move |conn| {
            rekindle_db::repo::channels::insert(
                conn,
                &o,
                "c1",
                &rekindle_db::repo::channels::StoredChannel {
                    id: SEND_CHANNEL,
                    name: "general",
                    channel_type: "text",
                    category_id: None,
                    topic: "",
                    slowmode_seconds: slowmode_seconds.unwrap_or(0),
                    nsfw: false,
                    mek_generation: 0,
                    parent_voice_channel_id: None,
                },
            )?;
            match last_send_ms {
                Some(at) => {
                    rekindle_db::repo::channels::set_last_send(conn, &o, "c1", SEND_CHANNEL, at)
                }
                None => Ok(()),
            }
        })
        .await
        .unwrap();
    let secret = host.ctx.identity_secret().expect("an unlocked identity");
    crate::host::adapters::governance::loader::restore(&host.ctx, owner, &secret)
        .await
        .unwrap();
    (host.ctx.communities).set_governance_state(
        "c1",
        super::channel_gap_tests::everyone(GovernanceState::default()),
    );
}

fn code(response: &rekindle_ipc::IpcResponse) -> u32 {
    match response {
        rekindle_ipc::IpcResponse::Error { code, .. } => *code,
        other => panic!("not a refusal: {other:?}"),
    }
}

async fn stored_rows(host: &Host, owner: &str) -> usize {
    let owner = owner.to_string();
    let db = host.ctx.db.current().unwrap();
    db.call(move |conn| {
        rekindle_db::repo::messages::channel::page(conn, &owner, SEND_CHANNEL, None, 10)
    })
    .await
    .unwrap()
    .len()
}

#[tokio::test]
async fn a_send_without_send_messages_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let host = offline_host(&dir).await;
    let owner = create_ann(&host).await.public_key;
    seed_registry_community(&host, &owner).await;
    add_channel(&host, &owner, None, None).await;
    // No role grants anything, `@everyone` included.
    (host.ctx.communities).set_governance_state("c1", GovernanceState::default());
    let refused = HostChannel::new(&host.ctx)
        .send("c1", SEND_CHANNEL, "hello", None, None)
        .await
        .unwrap_err();
    assert!(
        matches!(refused, ChannelError::PermissionDenied(_)),
        "{refused:?}"
    );
    assert_eq!(code(&refusal(&refused)), 403);
    assert_eq!(stored_rows(&host, &owner).await, 0, "nothing is stored");
    host.shutdown().await.unwrap();
}

#[tokio::test]
async fn a_send_inside_the_slowmode_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let host = offline_host(&dir).await;
    let owner = create_ann(&host).await.public_key;
    seed_registry_community(&host, &owner).await;
    let now = host.ctx.clock.now_ms_i64();
    add_channel(&host, &owner, Some(30), Some(now - 1_000)).await;
    let channel = HostChannel::new(&host.ctx);
    let refused = rekindle_channel::enforce_slowmode_with_bypass(&channel, "c1", SEND_CHANNEL, now)
        .unwrap_err();
    assert!(refused.to_string().contains("slowmode active"), "{refused}");
    assert_eq!(code(&refusal(&refused)), 429);
    let later = now + 31_000;
    assert!(
        rekindle_channel::enforce_slowmode_with_bypass(&channel, "c1", SEND_CHANNEL, later).is_ok()
    );
    host.shutdown().await.unwrap();
}

/// `request`'s answer, which the Host does not refuse.
async fn ok<T: serde::de::DeserializeOwned>(host: &Host, request: IpcRequest) -> T {
    match host.call(rekindle_ipc::Caller::shell(), request).await {
        IpcResponse::Ok { data, .. } => serde_json::from_value(data).unwrap(),
        other => panic!("refused: {other:?}"),
    }
}

/// We created `c1`: its certificate, its first op and what they merge to.
async fn found_community(host: &Host, owner: &str) {
    let secret = host.ctx.identity_secret().expect("an unlocked identity");
    let me = rekindle_secrets::derive::derive_community_pseudonym(&secret, "c1");
    let ops = signed_chain("c1", &me, CREATOR_RECORD, vec![meta("C")]);
    let cert = seed_governance(host, owner, "c1", &me, &ops).await;
    let held = rekindle_governance_runtime::op_log::verify_held("c1", &ops);
    let state = rekindle_governance::merge::merge(&cert, &held.ops);
    let store = &host.ctx.communities;
    store.map().write().get_mut("c1").unwrap().genesis_cert = Some(cert);
    store.set_governance_state("c1", state);
}

/// A reply typed as the channel's draft is queued against its parent, and its
/// draft is empty; the same request again sends nothing.
#[tokio::test]
async fn a_reply_typed_as_a_draft_is_sent_once() {
    use rekindle_channel::deps::ChannelMessagingDeps as _;
    let dir = tempfile::tempdir().unwrap();
    let host = offline_host(&dir).await;
    let owner = create_ann(&host).await.public_key;
    seed_registry_community(&host, &owner).await;
    add_channel(&host, &owner, None, None).await;
    found_community(&host, &owner).await;
    let channel = HostChannel::new(&host.ctx);
    let parent = channel
        .send("c1", SEND_CHANNEL, "first", None, None)
        .await
        .unwrap()
        .message_id;

    let conversation = ConversationRef::channel("c1", SEND_CHANNEL);
    let save = DraftRequest::DraftSave {
        conversation: conversation.clone(),
        from: 0,
        draft: Draft {
            text: "second".into(),
            caret: 6,
            reply_to: Some(parent.clone()),
        },
    };
    let DraftSaved::At(revision) = ok(&host, IpcRequest::Draft(save)).await else {
        panic!("nothing else typed there");
    };
    let send = || {
        let answered = Some(parent.clone());
        channel.send("c1", SEND_CHANNEL, "second", answered, Some(revision))
    };
    let reply = send().await.unwrap().message_id;
    let repeated = send().await.unwrap_err();
    assert_eq!(code(&refusal(&repeated)), rekindle_types::draft::STALE);
    assert_eq!(stored_rows(&host, &owner).await, 2);

    let get = DraftRequest::DraftGet { conversation };
    let left: StoredDraft = ok(&host, IpcRequest::Draft(get)).await;
    assert_eq!((left.draft.is_empty(), left.revision), (true, revision + 1));
    let stored = channel
        .find_channel_message_by_id(SEND_CHANNEL, &reply)
        .await;
    assert_eq!(stored.and_then(|row| row.reply_to), Some(parent));
    host.shutdown().await.unwrap();
}

async fn post_state(host: &Host, owner: &str, id: &'static str) -> Option<SendState> {
    let owner = owner.to_string();
    (host.ctx.db.current().unwrap())
        .call(move |c| rekindle_db::repo::messages::send_state(c, &owner, id))
        .await
        .unwrap()
}

/// Plan E3.2 S7l (F9-1): a key's install releases the posts waiting for it
/// one release at a time. While another release holds the lock, the post
/// stays waiting; once it is free, the post leaves `awaiting_key` for its
/// stream (offline, the sender defers it; never left waiting).
#[tokio::test]
async fn a_release_of_waiting_posts_waits_for_the_one_running() {
    let dir = tempfile::tempdir().unwrap();
    let host = offline_host(&dir).await;
    let owner = create_ann(&host).await.public_key;
    seed_registry_community(&host, &owner).await;
    add_channel(&host, &owner, None, None).await;
    let posts = host.channel_posts().expect("the unlocked outbox");
    let own = OwnPost {
        post: rekindle_types::message::ChannelPost {
            governance_cut: Vec::new(),
            community: "c1".into(),
            channel: SEND_CHANNEL.into(),
            message: "m1".into(),
            time: HybridTime::unordered(1),
            entry: rekindle_types::message::PostEntry::Message,
        },
        shown: Some(ShownPost {
            sender: owner.clone(),
            body: "post".into(),
            ..ShownPost::default()
        }),
        waits_until: Some(i64::MAX / 2),
    };
    let place = posts.commit(vec![own], None).await.unwrap()[0];
    let o = owner.clone();
    let rows = (host.ctx.db.current().unwrap())
        .call(move |c| rekindle_db::repo::messages::channel::page(c, &o, SEND_CHANNEL, None, 10))
        .await
        .unwrap();
    assert_eq!(
        rows[0].place().stream_place,
        Some(place),
        "its echo is told the place its history gives"
    );
    let running = host.ctx.outbox.channel_release_lock();
    let guard = running.lock().await;
    let gov = crate::daemon::dispatch::adapter(&host.ctx);
    let channel_scope = rekindle_types::channel_keys::KeyScope::Channel(
        rekindle_types::id::ChannelId::from_hex(SEND_CHANNEL).unwrap(),
    );
    for scope in [
        rekindle_types::channel_keys::KeyScope::Community,
        channel_scope,
    ] {
        gov.install_transferred_mek(
            "c1",
            scope,
            &rekindle_transport::crypto::mek::Mek::from_bytes([7; 32], 1),
        );
    }
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert_eq!(
        post_state(&host, &owner, "m1").await,
        Some(SendState::AwaitingKey),
        "no release runs beside the one holding the lock"
    );
    drop(guard);
    let mut left = false;
    for _ in 0..100 {
        if post_state(&host, &owner, "m1").await != Some(SendState::AwaitingKey) {
            left = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(left, "released once the running release ends");
    host.shutdown().await.unwrap();
}
