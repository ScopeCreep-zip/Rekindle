//! Plan E3.1 E3: threads, reactions and polls through the Host on two
//! members — each write is read back by the other member, and a member
//! without the permission is refused.

use std::time::Duration;

use rekindle_ipc::protocol::{community::rich, RichRequest};
use rekindle_ipc::protocol::{CommunityRequest, IpcRequest};
use rekindle_types::read_position::MessageRef;
use rekindle_types::subscription_events::{SocialEvent, SubscriptionEvent};

use crate::community::Community;
use crate::harness::{eventually, Events, SimNode};

const LIMIT: Duration = Duration::from_secs(180);

fn message_id(posted: &serde_json::Value) -> String {
    posted["messageId"]
        .as_str()
        .expect("a message id")
        .to_owned()
}

async fn ask(community: &Community, i: usize, request: CommunityRequest) -> serde_json::Value {
    community.nodes[i].ok(IpcRequest::Community(request)).await
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn thread_reply_both_ways() {
    let community = Community::of(2, 231).await;
    tokio::time::sleep(Duration::from_secs(60)).await;
    let key = community.anchor.clone();
    let channel = community.general_id(0).await;
    let starter = community
        .post(0, "start a thread")
        .await
        .expect("ann posts");
    let thread = ask(
        &community,
        0,
        CommunityRequest::Rich(RichRequest::ThreadCreate(rich::ThreadCreate {
            community: key.clone(),
            channel_id: channel.clone(),
            name: None,
            starter: MessageRef {
                author: community.pseudonym(0).await,
                message_id: message_id(&starter),
            },
            forum_tag: None,
            auto_archive_seconds: None,
        })),
    )
    .await;
    let thread = thread.as_str().expect("a thread id").to_owned();

    let listed = eventually(&community.sim, LIMIT, || async {
        community.nodes[1]
            .call(IpcRequest::Community(CommunityRequest::Rich(
                RichRequest::ThreadListActive(rich::ThreadListActive {
                    community: key.clone(),
                    channel_id: channel.clone(),
                }),
            )))
            .await
            .is_ok_and(|list| {
                list[0]["id"] == thread.as_str() && list[0]["name"] == "start a thread"
            })
    })
    .await;
    assert!(
        listed,
        "bea lists ann's thread, which has no title, by how its first message begins"
    );

    let archive = community.nodes[1]
        .call(IpcRequest::Community(CommunityRequest::Rich(
            RichRequest::ThreadArchive(rich::ThreadArchive {
                community: key.clone(),
                thread_id: thread.clone(),
            }),
        )))
        .await;
    assert!(
        archive.is_err_and(|refused| refused.code == 403),
        "a member who does not manage threads cannot archive one"
    );

    let active_for_bea = || async {
        community.nodes[1]
            .call(IpcRequest::Community(CommunityRequest::Rich(
                RichRequest::ThreadListActive(rich::ThreadListActive {
                    community: key.clone(),
                    channel_id: channel.clone(),
                }),
            )))
            .await
            .is_ok_and(|v| v.to_string().contains(&thread))
    };
    let ann_events = community.nodes[0].events().await;
    let bea_archive_events = community.nodes[1].events().await;
    ask(
        &community,
        0,
        CommunityRequest::Rich(RichRequest::ThreadArchive(rich::ThreadArchive {
            community: key.clone(),
            thread_id: thread.clone(),
        })),
    )
    .await;
    let archived = eventually(&community.sim, LIMIT, || async { !active_for_bea().await }).await;
    assert!(archived, "bea sees ann's archive");
    // An archive is a governance entry: ann's own frontends learn of it
    // from her own merge (the mesh never echoes her frame), bea's from
    // hers (plan E7.13 walk 18 (a)).
    for (events, who) in [(&ann_events, "ann"), (&bea_archive_events, "bea")] {
        let seen = eventually(&community.sim, LIMIT, || async {
            saw_archive(events, &thread, true)
        })
        .await;
        assert!(seen, "{who}'s frontends get the archive");
    }
    ask(
        &community,
        0,
        CommunityRequest::Rich(RichRequest::ThreadUnarchive(rich::ThreadUnarchive {
            community: key.clone(),
            thread_id: thread.clone(),
        })),
    )
    .await;
    let reopened = eventually(&community.sim, LIMIT, active_for_bea).await;
    assert!(
        reopened,
        "bea sees the thread open again after ann's unarchive"
    );
    for (events, who) in [(&ann_events, "ann"), (&bea_archive_events, "bea")] {
        let seen = eventually(&community.sim, LIMIT, || async {
            saw_archive(events, &thread, false)
        })
        .await;
        assert!(seen, "{who}'s frontends get the reopening");
    }

    let bea_events = community.nodes[1].events().await;
    ask(
        &community,
        1,
        CommunityRequest::Rich(RichRequest::ThreadSend(rich::ThreadSend {
            community: key.clone(),
            thread_id: thread.clone(),
            body: "count me in".into(),
            also_to_channel: true,
            draft: None,
        })),
    )
    .await;
    // Slack's "also send to channel": ann finds the reply in the channel too,
    // under bea, naming the thread it is from.
    let copied = eventually(&community.sim, LIMIT, || async {
        community.history(0, 100).await.is_ok_and(|page| {
            page.iter().any(|m| {
                m["body"] == "count me in" && m["broadcastOf"]["threadId"] == thread.as_str()
            })
        })
    })
    .await;
    assert!(
        copied,
        "ann reads bea's reply in the channel, from its thread"
    );
    let replied = eventually(&community.sim, LIMIT, || async {
        community.nodes[0]
            .call(IpcRequest::Community(CommunityRequest::Rich(
                RichRequest::ThreadMessages(rich::ThreadMessages {
                    community: key.clone(),
                    thread_id: thread.clone(),
                    limit: 50,
                    before: None,
                }),
            )))
            .await
            .is_ok_and(|v| v.to_string().contains("count me in"))
    })
    .await;
    assert!(replied, "ann reads bea's reply in the thread");
    // A distinct receiver (finding SEC4): ann's Host materialises bea's
    // notice only from bea's verified outbox entry, under bea as author.
    let bea = community.pseudonym(1).await;
    let ann_saw = eventually(&community.sim, LIMIT, || async {
        saw_reply_from(&ann_events, &thread, &bea, "count me in")
    })
    .await;
    assert!(
        ann_saw,
        "ann's frontends get bea's reply under bea, body and all"
    );
    // The mesh never echoes a frame to its sender (plan E7.13 M76): bea's
    // own frontends get her reply from her Host, body and all.
    assert!(
        saw_own_reply(&bea_events, &thread, "count me in"),
        "bea's Host publishes her own reply to her frontends"
    );

    // Architecture §4.6: a new message unarchives a manually archived
    // thread. Ordered causally (rule E1): bea's earlier reply names no
    // archive, so ann's second archive stands; bea's reply after seeing it
    // names it and revives the thread on every reader.
    ask(
        &community,
        0,
        CommunityRequest::Rich(RichRequest::ThreadArchive(rich::ThreadArchive {
            community: key.clone(),
            thread_id: thread.clone(),
        })),
    )
    .await;
    let archived = eventually(&community.sim, LIMIT, || async { !active_for_bea().await }).await;
    assert!(archived, "an earlier reply does not revive a later archive");
    ask(
        &community,
        1,
        CommunityRequest::Rich(RichRequest::ThreadSend(rich::ThreadSend {
            community: key.clone(),
            thread_id: thread.clone(),
            body: "reopening".into(),
            also_to_channel: false,
            draft: None,
        })),
    )
    .await;
    let revived = eventually(&community.sim, LIMIT, || async {
        community.nodes[0]
            .call(IpcRequest::Community(CommunityRequest::Rich(
                RichRequest::ThreadListActive(rich::ThreadListActive {
                    community: key.clone(),
                    channel_id: channel.clone(),
                }),
            )))
            .await
            .is_ok_and(|v| v.to_string().contains(&thread))
    })
    .await;
    assert!(revived, "ann sees bea's reply revive the archived thread");
    assert!(active_for_bea().await, "bea sees her reply revive it");
}

fn saw_poll_change(events: &Events, channel: &str, poll: &str) -> bool {
    events.any(|e| {
        matches!(
            e,
            SubscriptionEvent::Social(SocialEvent::PollChanged { channel: c, poll_id, .. })
                if c == channel && poll_id == poll
        )
    })
}

fn saw_archive(events: &Events, thread: &str, to: bool) -> bool {
    SimNode::saw(events, |event| {
        matches!(
            event,
            SubscriptionEvent::Social(SocialEvent::ThreadArchiveChanged { thread_id, archived, .. })
                if thread_id == thread && *archived == to
        )
    })
}

fn saw_reply_from(events: &Events, thread: &str, author: &str, text: &str) -> bool {
    SimNode::saw(events, |event| {
        matches!(
            event,
            SubscriptionEvent::Social(SocialEvent::ThreadMessagePosted {
                thread_id,
                sender_pseudonym,
                body,
                ..
            }) if thread_id == thread && sender_pseudonym.eq_ignore_ascii_case(author) && body == text
        )
    })
}

fn saw_own_reply(events: &Events, thread: &str, text: &str) -> bool {
    SimNode::saw(events, |event| {
        matches!(
            event,
            SubscriptionEvent::Social(SocialEvent::ThreadMessagePosted { thread_id, body, .. })
                if thread_id == thread && body == text
        )
    })
}

/// How many times a reaction on `post` was said to be added, and removed.
fn own_reactions(events: &Events, post: &str) -> (usize, usize) {
    let added = events.matching(|e| {
        matches!(e, SubscriptionEvent::Social(SocialEvent::ReactionAdded { message_id, .. })
            if message_id == post)
    });
    let removed = events.matching(|e| {
        matches!(e, SubscriptionEvent::Social(SocialEvent::ReactionRemoved { message_id, .. })
            if message_id == post)
    });
    (added, removed)
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn reaction_converges() {
    let community = Community::of(2, 232).await;
    tokio::time::sleep(Duration::from_secs(60)).await;
    let key = community.anchor.clone();
    let posted = community.post(0, "react to me").await.expect("ann posts");
    assert!(
        community.history_holds(1, "react to me", LIMIT).await,
        "bea reads ann's post"
    );
    let bea_events = community.nodes[1].events().await;
    let (channel, post) = (community.general_id(1).await, message_id(&posted));
    let add = || {
        CommunityRequest::Rich(RichRequest::ReactionAdd(rich::ReactionAdd {
            community: key.clone(),
            channel_id: channel.clone(),
            message_id: post.clone(),
            emoji: "tada".into(),
        }))
    };
    ask(&community, 1, add()).await;
    // The mesh never echoes a frame to its sender: bea's own frontends hear
    // of each change she makes from her Host, the repeated one too.
    let told = |counts| {
        let told = own_reactions(&bea_events, &post);
        std::future::ready(told == counts)
    };
    assert!(
        eventually(&community.sim, LIMIT, || told((1, 0))).await,
        "bea's frontends were told of one add: {:?}",
        own_reactions(&bea_events, &post)
    );
    let remove = CommunityRequest::Rich(RichRequest::ReactionRemove(rich::ReactionRemove {
        community: key.clone(),
        channel_id: channel.clone(),
        message_id: post.clone(),
        emoji: "tada".into(),
    }));
    ask(&community, 1, remove).await;
    ask(&community, 1, add()).await;
    assert!(
        eventually(&community.sim, LIMIT, || told((2, 1))).await,
        "bea's frontends were told of two adds and a remove: {:?}",
        own_reactions(&bea_events, &post)
    );
    let reacted = eventually(&community.sim, LIMIT, || async {
        community.history(0, 100).await.is_ok_and(|page| {
            page.iter()
                .any(|m| m["body"] == "react to me" && m["reactions"].to_string().contains("tada"))
        })
    })
    .await;
    assert!(reacted, "ann sees bea's reaction on her post");
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn poll_vote_converges() {
    let community = Community::of(2, 233).await;
    tokio::time::sleep(Duration::from_secs(60)).await;
    let key = community.anchor.clone();
    let channel = community.general_id(0).await;
    let posted = community.post(0, "lunch?").await.expect("ann posts");
    let (ann_events, bea_events) = (
        community.nodes[0].events().await,
        community.nodes[1].events().await,
    );
    let poll = ask(
        &community,
        0,
        CommunityRequest::Rich(RichRequest::PollCreate(rich::PollCreate {
            community: key.clone(),
            channel_id: channel.clone(),
            message_id: message_id(&posted),
            question: "where".into(),
            answers: vec!["tacos".into(), "pho".into()],
            multi_select: false,
            duration_seconds: None,
        })),
    )
    .await;
    let poll = poll.as_str().expect("a poll id").to_owned();
    // A poll has no row and no gossip: each member's frontends learn of it
    // from the Host, ann when her queued create lands, bea when she reads
    // it from ann's outbox (walk 23 M53).
    for (events, who) in [(&ann_events, "ann"), (&bea_events, "bea")] {
        assert!(
            eventually(&community.sim, LIMIT, || async {
                saw_poll_change(events, &channel, &poll)
            })
            .await,
            "{who}'s frontends are told of the poll"
        );
    }

    let voted = eventually(&community.sim, LIMIT, || async {
        community.nodes[1]
            .call(IpcRequest::Community(CommunityRequest::Rich(
                RichRequest::PollVote(rich::PollVote {
                    community: key.clone(),
                    channel_id: channel.clone(),
                    poll_id: poll.clone(),
                    selected_answers: vec![1],
                }),
            )))
            .await
            .is_ok()
    })
    .await;
    assert!(voted, "bea votes once she reads the poll");

    let close = community.nodes[1]
        .call(IpcRequest::Community(CommunityRequest::Rich(
            RichRequest::PollClose(rich::PollClose {
                community: key.clone(),
                channel_id: channel.clone(),
                poll_id: poll.clone(),
            }),
        )))
        .await;
    assert!(
        close.is_err_and(|refused| refused.code == 403),
        "only the author or a moderator closes a poll"
    );

    let counted = eventually(&community.sim, LIMIT, || async {
        community.nodes[0]
            .call(IpcRequest::Community(CommunityRequest::Rich(
                RichRequest::PollResults(rich::PollResults {
                    community: key.clone(),
                    channel_id: channel.clone(),
                    poll_id: poll.clone(),
                }),
            )))
            .await
            .is_ok_and(|v| v == serde_json::json!([0, 1]))
    })
    .await;
    assert!(counted, "ann counts bea's vote");
}
