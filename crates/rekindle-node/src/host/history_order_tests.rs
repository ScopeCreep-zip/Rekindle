//! A conversation's order (D23): by the time each message was written, on the
//! node's one clock, with each sender's own stream kept whatever order the
//! entries arrive in and whatever time they claim.

use rekindle_codec::capnp_codec::direct::{ContentHint, DmContent};
use rekindle_db::repo::messages::DmRow;
use rekindle_db::repo::unprocessed::UnprocessedKey;
use rekindle_transport::operations::direct::replay_unprocessed;
use rekindle_transport::operations::dm;
use rekindle_types::hybrid_time::HybridTime;

use super::direct_tests::{ann, befriend, dm_with, text};
use crate::host::adapters::friends::HostFriends;
use crate::host::Host;

/// Bob's stream entry `seq`, dated `time`, decrypted and applied.
async fn arrives(host: &Host, owner: [u8; 32], bob: [u8; 32], seq: u8, time: HybridTime) {
    let content = DmContent {
        stream_place: Some(super::test_fixtures::in_stream(u64::from(seq))),
        chain_seq: 0,
        content_hint: ContentHint::Default,
        time,
        payload: text(seq).encode().unwrap(),
    }
    .encode()
    .unwrap();
    let key = UnprocessedKey {
        peer_identity: bob,
        header_dh: [7; 32],
        header_n: u32::from(seq),
    };
    let type_id = text(seq).type_id().as_u16();
    let now = host.ctx.clock.now_ms_i64();
    host.ctx
        .db
        .current()
        .unwrap()
        .call(move |conn| {
            rekindle_db::repo::unprocessed::insert(conn, &owner, &key, type_id, &content, now)
        })
        .await
        .unwrap();
    replay_unprocessed(&HostFriends::of(&host.ctx)).await;
}

/// Our conversation with Bob, oldest first.
async fn rows(host: &Host, owner: [u8; 32], bob: [u8; 32]) -> Vec<DmRow> {
    let (o, with) = (hex::encode(owner), dm_with(bob));
    host.ctx
        .db
        .current()
        .unwrap()
        .call(move |conn| rekindle_db::repo::messages::direct_history(conn, &o, &with, 50, None))
        .await
        .unwrap()
}

fn bodies(rows: &[DmRow]) -> Vec<&str> {
    rows.iter().map(|row| row.body.as_str()).collect()
}

const fn at(wall_ms: u64) -> HybridTime {
    HybridTime::unordered(wall_ms)
}

#[tokio::test]
async fn a_senders_entries_applied_out_of_order_read_back_in_stream_order() {
    let dir = tempfile::tempdir().unwrap();
    let (host, owner) = ann(&dir).await;
    let bob = rekindle_crypto::Identity::generate().public_key_bytes();
    befriend(&host, owner, bob).await;
    let t = host.ctx.clock.now_ms();
    // Entries 2, 3 and 4 were written in one millisecond, 5 later; they
    // arrive (and are applied) 4, 2, 5, 3, 1.
    for (seq, ms) in [(4, t), (2, t), (5, t + 10), (3, t), (1, t - 10)] {
        arrives(&host, owner, bob, seq, at(ms)).await;
    }
    assert_eq!(
        bodies(&rows(&host, owner, bob).await),
        ["hello 1", "hello 2", "hello 3", "hello 4", "hello 5"]
    );
}

/// A sender's claimed time cannot reorder their own messages: seq 2
/// claiming a time before seq 1 is stored at seq 1's, and seq 3 claiming a
/// time a year ahead is stored where it arrived. The year does not move our
/// clock either: what we write next is dated now.
#[tokio::test]
async fn a_false_claimed_time_reorders_nothing_and_does_not_move_our_clock() {
    let dir = tempfile::tempdir().unwrap();
    let (host, owner) = ann(&dir).await;
    let bob = rekindle_crypto::Identity::generate().public_key_bytes();
    befriend(&host, owner, bob).await;
    let t = host.ctx.clock.now_ms();
    let far = t + 365 * 24 * 60 * 60 * 1000;
    for (seq, ms) in [(1, t), (2, t - 60_000), (3, far), (4, t + 1)] {
        arrives(&host, owner, bob, seq, at(ms)).await;
    }
    let friends = HostFriends::of(&host.ctx);
    let text = dm::NewText {
        body: "ours",
        ..dm::NewText::default()
    };
    dm::send_dm(&friends, &hex::encode(bob), text, false)
        .await
        .unwrap();
    let done = host.ctx.clock.now_ms();

    let rows = rows(&host, owner, bob).await;
    assert_eq!(
        bodies(&rows),
        ["hello 1", "hello 2", "hello 3", "hello 4", "ours"]
    );
    assert_eq!(rows[0].time, at(t));
    assert_eq!(rows[1].time, at(t), "seq 2 never before seq 1");
    assert!(rows[2].time.wall_ms <= done, "seq 3 where it arrived");
    assert!(rows[4].time.wall_ms <= done, "ours is dated now");
}

/// Bob's clock is a minute ahead of ours. Our answer to his message still
/// comes after it, for us and, by the time it carries, for him.
#[tokio::test]
async fn an_answer_from_a_slower_clock_comes_after_what_it_answers() {
    let dir = tempfile::tempdir().unwrap();
    let (host, owner) = ann(&dir).await;
    let bob = rekindle_crypto::Identity::generate().public_key_bytes();
    befriend(&host, owner, bob).await;
    let asked = at(host.ctx.clock.now_ms() + 60_000);
    arrives(&host, owner, bob, 1, asked).await;
    let friends = HostFriends::of(&host.ctx);
    let text = dm::NewText {
        body: "answer",
        ..dm::NewText::default()
    };
    let answer = dm::send_dm(&friends, &hex::encode(bob), text, false)
        .await
        .unwrap();

    let rows = rows(&host, owner, bob).await;
    assert_eq!(bodies(&rows), ["hello 1", "answer"]);
    assert!(
        rows[1].time > asked,
        "after the question: {:?}",
        rows[1].time
    );

    // What the frame carries is what we stored.
    let (o, id) = (hex::encode(owner), answer.message_id.unwrap());
    let db = host.ctx.db.current().unwrap();
    let queued = db
        .call(move |conn| rekindle_db::repo::outbox::get(conn, &o, &id))
        .await
        .unwrap()
        .expect("queued");
    assert_eq!(queued.written, Some(rows[1].time));
}
