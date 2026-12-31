use std::sync::Arc;

use async_trait::async_trait;
use rekindle_db::repo::messages::own_message;
use rekindle_outbox::{
    AttemptOutcome, Deadline, Entry, Outbox, OutboxDeps as _, OutboxRow, StreamKind,
};
use rekindle_types::message::{ChannelPost, ConversationType, SendState};
use rekindle_types::own_post::{OwnPost, ShownPost};
use rekindle_types::subscription_events::ConversationContext;
use rekindle_utils::{OsRandom, SystemClock};

use super::{DmEcho, HostOutbox, Senders, StreamSender};
use crate::host::time::TimeAuthority;

struct AlwaysSent;

#[async_trait]
impl StreamSender for AlwaysSent {
    async fn send(&self, _: &OutboxRow) -> AttemptOutcome {
        AttemptOutcome::Sent
    }
}

const OWNER: &str = "aa";

/// The time authority of a run over the root in `dir`.
fn time(dir: &std::path::Path) -> Arc<TimeAuthority> {
    let path = dir.join("host-epoch");
    Arc::new(TimeAuthority::of_root(Arc::new(SystemClock), path).unwrap())
}

async fn host(dir: &std::path::Path, senders: Arc<Senders>) -> HostOutbox {
    let db = rekindle_db::open(&dir.join("o.db"), &[7; 32]).unwrap();
    db.call(|c| {
        rekindle_db::repo::identity::insert(c, OWNER, "me", 0, "aaaaaaaaaaaaaaaaaaaaaaaaaa")?;
        for id in ["c1", "c2"] {
            rekindle_db::repo::communities::insert(
                c,
                OWNER,
                &rekindle_db::repo::communities::NewCommunity {
                    id,
                    name: "C",
                    joined_at: 1,
                    my_pseudonym_key: "p",
                    mek_generation: 1,
                    member_registry_key: None,
                    my_subkey_index: None,
                },
            )?;
        }
        Ok(())
    })
    .await
    .unwrap();
    let handle = Arc::new(rekindle_db::DbHandle::default());
    handle.set(db);
    HostOutbox::new(handle, OWNER.into(), time(dir), Arc::new(OsRandom), senders)
}

#[tokio::test]
async fn a_row_waits_for_its_sender_and_projects_onto_its_echo() {
    let dir = tempfile::tempdir().unwrap();
    let senders = Arc::new(Senders::default());
    let outbox = Outbox::new(host(dir.path(), senders.clone()).await);
    let mut changes = outbox.deps().subscribe();
    let entry = Entry {
        kind: StreamKind::Dm,
        scope: "bob".into(),
        client_id: "c1".into(),
        payload: b"frame".to_vec(),
        deadline: Deadline::Horizon,
    };
    let echo = DmEcho {
        conversation: ConversationContext::Dm {
            peer_key: "bob".into(),
        },
        sender_key: OWNER.into(),
        body: "hi".into(),
        reply_to: None,
        expire_seconds: 0,
        draft: None,
    };
    outbox.enqueue(entry, Some(echo)).await.unwrap();
    assert_eq!(changes.recv().await.unwrap().state, SendState::Queued);
    // No sender: the row is not attempted and stays queued.
    outbox.pump().await.unwrap();
    let row = outbox.deps().row("c1").await.unwrap().unwrap();
    assert_eq!((row.state, row.attempts), (SendState::Queued, 1));
    senders.install(StreamKind::Dm, Arc::new(AlwaysSent));
    outbox.retry("c1").await.unwrap();
    outbox.pump().await.unwrap();
    assert_eq!(changes.recv().await.unwrap().state, SendState::Sent);
    let db = outbox.deps().db.current().unwrap();
    let echoed = db
        .call(|c| own_message(c, OWNER, ConversationType::Dm, "c1"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(echoed.send_state, SendState::Sent);
    assert_eq!(outbox.unsettled().await.unwrap(), 1);
}

/// Records the client id of every attempt.
#[derive(Default)]
struct Recording(parking_lot::Mutex<Vec<String>>);

#[async_trait]
impl StreamSender for Recording {
    async fn send(&self, row: &OutboxRow) -> AttemptOutcome {
        self.0.lock().push(row.client_id.clone());
        AttemptOutcome::Sent
    }
}

fn restarted(
    dir: &std::path::Path,
    db: Arc<rekindle_db::DbHandle>,
    senders: Arc<Senders>,
) -> Outbox<HostOutbox> {
    Outbox::new(HostOutbox::new(
        db,
        OWNER.into(),
        time(dir),
        Arc::new(OsRandom),
        senders,
    ))
}

/// D22: killed right after Send, the message goes out on the next start
/// under the same client id, from the stored row alone.
#[tokio::test]
async fn a_row_committed_before_a_kill_is_sent_after_the_restart_under_its_client_id() {
    let dir = tempfile::tempdir().unwrap();
    let senders = Arc::new(Senders::default());
    let first = Outbox::new(host(dir.path(), senders.clone()).await);
    let db = Arc::clone(&first.deps().db);
    let entry = Entry {
        kind: StreamKind::Dm,
        scope: "bob".into(),
        client_id: "c-kill".into(),
        payload: b"frame".to_vec(),
        deadline: Deadline::Horizon,
    };
    first.enqueue(entry, None).await.unwrap();
    drop(first);

    let recording = Arc::new(Recording::default());
    senders.install(StreamKind::Dm, recording.clone());
    let second = restarted(dir.path(), db, senders);
    second.pump().await.unwrap();
    assert_eq!(*recording.0.lock(), ["c-kill"]);
    let row = second.deps().row("c-kill").await.unwrap().unwrap();
    assert_eq!(
        row.state,
        SendState::Sent,
        "sent, waiting for the peer's DmAck"
    );
}

/// A re-delivered entry is applied once, across a restart too.
#[tokio::test]
async fn a_redelivered_entry_is_received_once() {
    let dir = tempfile::tempdir().unwrap();
    let senders = Arc::new(Senders::default());
    let first = Outbox::new(host(dir.path(), senders.clone()).await);
    assert!(first.receive("dm:bob", "c9").await.unwrap());
    assert!(!first.receive("dm:bob", "c9").await.unwrap());
    let second = restarted(dir.path(), Arc::clone(&first.deps().db), senders);
    assert!(!second.receive("dm:bob", "c9").await.unwrap());
    assert!(
        second.receive("dm:carol", "c9").await.unwrap(),
        "per stream"
    );
}

/// Commit our post `id` of `community`; it waits for its key until
/// `waits_until` when given (plan E3.2 S7l, F9-1).
async fn commit_post(
    outbox: &Arc<Outbox<HostOutbox>>,
    community: &str,
    id: &str,
    waits_until: Option<i64>,
) -> ChannelPost {
    let post = ChannelPost {
        governance_cut: Vec::new(),
        community: community.into(),
        channel: "ch1".into(),
        message: id.into(),
        time: rekindle_types::hybrid_time::HybridTime::unordered(1),
        entry: rekindle_types::message::PostEntry::Message,
    };
    let own = OwnPost {
        post: post.clone(),
        shown: Some(ShownPost {
            sender: OWNER.into(),
            body: "post".into(),
            ..ShownPost::default()
        }),
        waits_until,
    };
    let posts = super::ChannelPosts(Arc::clone(outbox));
    posts.commit(vec![own], None).await.unwrap();
    post
}

async fn post_state(outbox: &Arc<Outbox<HostOutbox>>, id: &'static str) -> Option<SendState> {
    let db = outbox.deps().db.current().unwrap();
    (db.call(move |c| rekindle_db::repo::messages::send_state(c, OWNER, id))
        .await)
        .unwrap()
}

const LATER: Option<i64> = Some(i64::MAX / 2);

/// A waiting post is not settled with its channel's stream: failing the
/// stream settles only the posts queued on it; the waiting ones are listed
/// first-composed first and released once each.
#[tokio::test]
async fn a_waiting_post_is_not_settled_with_its_channels_stream_and_is_released_once() {
    let dir = tempfile::tempdir().unwrap();
    let outbox = Arc::new(Outbox::new(
        host(dir.path(), Arc::new(Senders::default())).await,
    ));
    let posts = super::ChannelPosts(Arc::clone(&outbox));
    let written = commit_post(&outbox, "c1", "m1", None).await;
    let first = commit_post(&outbox, "c1", "m2", LATER).await;
    let second = commit_post(&outbox, "c1", "m3", LATER).await;
    outbox.pump().await.unwrap();
    assert_eq!(
        (posts.fail_channel("c1", "ch1", "removed").await).unwrap(),
        [written]
    );
    assert_eq!(
        post_state(&outbox, "m2").await,
        Some(SendState::AwaitingKey)
    );
    assert_eq!(
        posts.waiting(Some("c1")).await.unwrap(),
        [first, second.clone()]
    );
    assert_eq!(posts.waiting(Some("c2")).await.unwrap().len(), 0);
    assert!(posts.release("m2").await.unwrap());
    assert!(!posts.release("m2").await.unwrap(), "released once");
    assert_eq!(post_state(&outbox, "m2").await, Some(SendState::Queued));
    assert_eq!(posts.waiting(None).await.unwrap(), [second]);
}

/// Past its deadline a waiting post fails with the reason the user reads.
#[tokio::test]
async fn a_post_waiting_past_its_deadline_fails_because_the_key_did_not_arrive() {
    let dir = tempfile::tempdir().unwrap();
    let outbox = Arc::new(Outbox::new(
        host(dir.path(), Arc::new(Senders::default())).await,
    ));
    let mut changes = outbox.deps().subscribe();
    commit_post(&outbox, "c1", "m1", Some(1)).await;
    outbox.pump().await.unwrap();
    let change = changes.recv().await.unwrap();
    assert_eq!(change.state, SendState::Failed);
    assert_eq!(
        change.wedge_reason.as_deref(),
        Some(rekindle_outbox::KEY_DID_NOT_ARRIVE)
    );
    assert_eq!(post_state(&outbox, "m1").await, Some(SendState::Failed));
    let posts = super::ChannelPosts(Arc::clone(&outbox));
    assert_eq!(
        posts.post("m1").await.unwrap().map(|p| p.community),
        Some("c1".to_owned()),
        "kept for Retry or Delete"
    );
}

/// Our departure from a community discards its waiting posts, and only its.
#[tokio::test]
async fn our_departure_discards_the_community_waiting_posts() {
    let dir = tempfile::tempdir().unwrap();
    let outbox = Arc::new(Outbox::new(
        host(dir.path(), Arc::new(Senders::default())).await,
    ));
    let posts = super::ChannelPosts(Arc::clone(&outbox));
    let left = commit_post(&outbox, "c1", "m1", LATER).await;
    let kept = commit_post(&outbox, "c2", "m2", LATER).await;
    assert_eq!(posts.discard_community("c1").await.unwrap(), [left]);
    assert_eq!(post_state(&outbox, "m1").await, Some(SendState::Failed));
    assert!(!posts.release("m1").await.unwrap(), "never written");
    assert_eq!(posts.waiting(None).await.unwrap(), [kept]);
}

/// A joiner's repeated bootstrap queues its key once (D16): a second
/// commit under the same client id while its row is kept is a no-op,
/// never a UNIQUE error, and the row keeps its first payload.
#[tokio::test]
async fn a_client_id_queued_once_is_not_queued_again() {
    let dir = tempfile::tempdir().unwrap();
    let outbox = Outbox::new(host(dir.path(), Arc::new(Senders::default())).await);
    let entry = || Entry {
        kind: StreamKind::MekTransfer,
        scope: "c:joiner".into(),
        client_id: "MekTransfer:c:joiner:1".into(),
        payload: b"sealed".to_vec(),
        deadline: Deadline::Horizon,
    };
    let once = || outbox.deps().insert_once(outbox.new_row(entry()));
    assert!(once().await.unwrap(), "the first commit stores the row");
    assert!(!once().await.unwrap(), "the repeat is a no-op");
    let row = outbox.deps().row("MekTransfer:c:joiner:1").await.unwrap();
    assert_eq!(row.map(|r| r.payload), Some(b"sealed".to_vec()));
}

/// A media key queued again to the same recipient (a repeated join
/// handshake seals the same key, live finding L-ACK1) is a no-op, never a
/// UNIQUE error, and the row keeps its first payload.
#[tokio::test]
async fn a_media_key_queued_again_is_not_queued_twice() {
    let dir = tempfile::tempdir().unwrap();
    let outbox = Arc::new(Outbox::new(
        host(dir.path(), Arc::new(Senders::default())).await,
    ));
    let keys = super::MediaKeyStreams(Arc::clone(&outbox));
    let client_id = "c:ch/bob/1";
    let first = keys.queue("c:ch", "bob", client_id, b"sealed".to_vec());
    assert!(first.await.unwrap(), "the first queue stores the row");
    let again = keys.queue("c:ch", "bob", client_id, b"resealed".to_vec());
    assert!(!again.await.unwrap(), "the repeat is a no-op");
    let row = outbox.deps().row(client_id).await.unwrap();
    assert_eq!(row.map(|r| r.payload), Some(b"sealed".to_vec()));
}

/// Plan HOL1: a presence key queued while our `FriendAccept` waits for the
/// peer's prekey record waits for that row; when the first contact hands
/// off to its PreKeyInit (committed, and the waiting row settles `sent`),
/// the key waits for the PreKeyInit's receipt, never goes on the hand-off.
#[tokio::test]
async fn a_frame_waiting_for_a_handed_off_first_contact_waits_for_its_prekey_init() {
    use rekindle_transport::operations::dm::handshake;
    let dir = tempfile::tempdir().unwrap();
    let outbox = Outbox::new(host(dir.path(), Arc::new(Senders::default())).await);
    let commit = |id: &'static str| {
        let entry = Entry {
            kind: StreamKind::FriendHandshake,
            scope: "bob".into(),
            client_id: id.into(),
            payload: b"frame".to_vec(),
            deadline: Deadline::Horizon,
        };
        let order = (handshake::waits_for(id), handshake::takes_over(id));
        let outbox = &outbox;
        async move {
            outbox
                .enqueue_waiting(entry, order.0, order.1, None)
                .await
                .unwrap();
        }
    };
    commit("FriendAccept:1").await;
    commit("FriendsKey:1").await;
    let key = || async { outbox.deps().row("FriendsKey:1").await.unwrap().unwrap() };
    assert_eq!(key().await.depends_on.as_deref(), Some("FriendAccept:1"));
    // The hand-off: the PreKeyInit is committed, then the waiting row settles.
    commit("PreKeyInit:1").await;
    outbox
        .deps()
        .settle("FriendAccept:1", SendState::Sent)
        .await
        .unwrap();
    assert_eq!(key().await.depends_on.as_deref(), Some("PreKeyInit:1"));
    assert_eq!(due_ids(&outbox).await, ["PreKeyInit:1"], "the key waits");
    let receipt = outbox
        .deps()
        .settle("PreKeyInit:1", SendState::Delivered)
        .await;
    receipt.unwrap();
    assert_eq!(
        due_ids(&outbox).await,
        ["FriendsKey:1"],
        "the receipt frees it"
    );
}

/// The client ids of the rows due at any time.
async fn due_ids(outbox: &Outbox<HostOutbox>) -> Vec<String> {
    let rows = outbox.deps().due(i64::MAX / 2).await.unwrap();
    rows.into_iter().map(|r| r.client_id).collect()
}
