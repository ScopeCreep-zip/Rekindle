//! Only what was seen is read, and reading never makes a message unread
//! again. Bea sees the first and the third of Ann's posts in the general
//! channel: the one between stays unread. Marking unread from the first takes
//! back all three. A mark that names no message is a bad request and changes
//! nothing.

use std::time::Duration;

use rekindle_ipc::protocol::{IpcRequest, ReadingRequest};
use rekindle_types::read_position::{MessageRef, Seen};
use rekindle_types::subscription_events::{ConversationRef, UnreadContext, UnreadIn};

use crate::community::Community;

const LIMIT: Duration = Duration::from_secs(180);
const BEA: usize = 1;

/// Ann posts `body`, and Bea reads it; how Bea names it.
async fn delivered(community: &Community, body: &str) -> MessageRef {
    let posted = community.post(0, body).await.expect("ann posts");
    assert!(
        community.reads(BEA, body, LIMIT).await,
        "bea reads {body:?}"
    );
    let id = posted["messageId"].as_str().expect("the post's id");
    MessageRef {
        author: community.pseudonym(0).await,
        message_id: id.to_owned(),
    }
}

fn mark_read(community: &Community, channel: &str, seen: &[&MessageRef]) -> IpcRequest {
    IpcRequest::Reading(ReadingRequest::MarkRead {
        conversation: conversation(community, channel),
        seen: Seen::Messages(seen.iter().copied().cloned().collect()),
    })
}

fn conversation(community: &Community, channel: &str) -> ConversationRef {
    ConversationRef::channel(&community.anchor, channel)
}

/// Bea's unread count on `channel`, as `UnreadList` answers it: a
/// conversation it does not name has nothing unread.
async fn unread(community: &Community, channel: &str) -> u32 {
    let waiting = community.nodes[BEA]
        .ok(IpcRequest::Reading(ReadingRequest::UnreadList))
        .await;
    let waiting: Vec<UnreadIn> = serde_json::from_value(waiting).expect("unread counts");
    let context = UnreadContext::Conversation(conversation(community, channel));
    waiting
        .iter()
        .find(|count| count.context == context)
        .map_or(0, |count| count.unread.messages + count.unread.mentions)
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn only_what_was_seen_is_read() {
    let community = Community::of(2, 233).await;
    tokio::time::sleep(Duration::from_secs(60)).await;
    let channel = community.general_id(BEA).await;
    let bea = &community.nodes[BEA];

    let first = delivered(&community, "one").await;
    let second = delivered(&community, "two").await;
    let third = delivered(&community, "three").await;
    assert_eq!(unread(&community, &channel).await, 3, "nothing is read yet");

    bea.ok(mark_read(&community, &channel, &[&first, &third]))
        .await;
    assert_eq!(unread(&community, &channel).await, 1, "two was jumped over");

    let refused = bea.call(mark_read(&community, &channel, &[])).await;
    assert!(
        matches!(&refused, Err(r) if r.code == 400),
        "a mark naming no message is a bad request: {refused:?}"
    );
    assert_eq!(unread(&community, &channel).await, 1);

    bea.ok(mark_read(&community, &channel, &[&first])).await;
    assert_eq!(unread(&community, &channel).await, 1, "nothing is undone");
    bea.ok(mark_read(&community, &channel, &[&second])).await;
    assert_eq!(unread(&community, &channel).await, 0);

    bea.ok(IpcRequest::Reading(ReadingRequest::MarkUnread {
        conversation: conversation(&community, &channel),
        from: first,
    }))
    .await;
    assert_eq!(unread(&community, &channel).await, 3);
    delivered(&community, "four").await;
    assert_eq!(unread(&community, &channel).await, 4, "a later post counts");
}
