//! Defect 53: a row that ended after its append was handed off (its
//! friendship removed or its group left, so the host failed and deleted
//! it in that change's transaction) is not appended. Its frame would land
//! on a chain the ended conversation's peer still reads, after the user
//! was shown it failed; the appender reads each handed-off row first, as a
//! handed-off call does.

use super::*;

fn appends(o: &Outbox<Fake>) -> usize {
    o.deps().store.lock().appends
}

async fn settle_tasks() {
    for _ in 0..16 {
        tokio::task::yield_now().await;
    }
}

/// The host's own transaction failed and deleted the row (review RV5
/// item 3: `fail_to_peer`), with no call into the engine.
fn ended_by_host(o: &Outbox<Fake>, client_id: &str) {
    o.deps()
        .store
        .lock()
        .rows
        .retain(|row| row.client_id != client_id);
}

/// `kind`'s row `a` is handed off, ends before the appender takes it, and
/// is never appended; the stream is free again.
async fn ended_row_is_not_appended(kind: StreamKind, scope: &str) {
    let o = outbox();
    o.enqueue(entry(kind, scope, "a"), ()).await.unwrap();
    script(&o, [AttemptOutcome::Appending(b"f".to_vec())]);
    o.pump().await.unwrap();
    ended_by_host(&o, "a");
    let stream = kind.stream(scope);
    let body = async {
        settle_tasks().await;
        assert_eq!(appends(&o), 0, "the ended row's frame is not appended");
        assert!(!o.stream_busy(&stream), "nothing waits on the stream");
        assert_eq!(state_of(&o, "a"), None, "and nothing brings it back");
    };
    tokio::select! {
        () = o.append_loop() => unreachable!("the appender runs until its scope ends"),
        () = body => {}
    }
}

#[tokio::test]
async fn a_removed_friends_handed_off_entry_is_not_appended() {
    ended_row_is_not_appended(StreamKind::Dm, "bob").await;
}

#[tokio::test]
async fn a_left_groups_handed_off_entry_is_not_appended() {
    ended_row_is_not_appended(StreamKind::GroupDm, "grp").await;
}

/// Of a run handed off together, the row that ended is left out and the
/// one still unsettled is appended and lands.
#[tokio::test]
async fn the_rest_of_a_run_is_appended() {
    let o = outbox();
    for id in ["a", "b"] {
        o.enqueue(entry(StreamKind::Dm, "bob", id), ())
            .await
            .unwrap();
    }
    let frame = || AttemptOutcome::Appending(b"f".to_vec());
    script(&o, [frame(), frame()]);
    // A pass hands off one entry; the next hands off the one behind it.
    o.pump().await.unwrap();
    o.pump().await.unwrap();
    assert_eq!(
        o.deps().store.lock().attempted,
        ["a", "b"],
        "both handed off"
    );
    assert!(o.stream_busy("dm:bob"), "and waiting on the appender");
    o.deps().store.lock().rows.iter_mut().for_each(|row| {
        if row.client_id == "a" {
            row.state = SendState::Failed;
        }
    });
    let body = async {
        settle_tasks().await;
        assert_eq!(appends(&o), 1, "one append");
        assert_eq!(
            o.deps().store.lock().appended_frames,
            1,
            "of the unsettled row's frame only"
        );
        assert_eq!(state_of(&o, "b"), Some(SendState::Sent));
        assert_eq!(state_of(&o, "a"), Some(SendState::Failed), "left as it was");
        assert!(!o.stream_busy("dm:bob"));
    };
    tokio::select! {
        () = o.append_loop() => unreachable!("the appender runs until its scope ends"),
        () = body => {}
    }
}
