//! Defect 163's other side: every device of a person appends to the same
//! `M(p)`/4 channel outbox (each holds `K_M(p)`), so only a device that is
//! the only one its person ever endorsed reads that outbox from its own copy.
//! Person `p` posts on device A, restores A's data root on another machine
//! as device B and posts again on A (in a second channel) before B starts,
//! so B's copy of the outbox head is behind. B reads the outbox from the network: its history
//! shows A's later post, and its own first post chains onto it with one head
//! write (no `SeqMoved` round). A, once it has merged B's endorsement, reads
//! B's post the same way.

use std::time::Duration;

use rekindle_governance_runtime::GovernanceRuntimeDeps as _;
use rekindle_ipc::protocol::{
    community::channels, community::messages, ChannelMessageRequest, ChannelRequest,
    CommunityRequest, IpcRequest,
};
use rekindle_types::dht_layout::member_record::OUTBOX;
use rekindle_types::id::PseudonymKey;

use crate::channel_history::messages;
use crate::community::Community;
use crate::devices::{device_status, enrol, unlock};
use crate::harness::eventually;

const LIMIT: Duration = Duration::from_secs(180);
/// Device A, `p`'s first device.
const A: usize = 1;
/// Device B, `p`'s second device (node 2's own identity is never used).
const B: usize = 2;

/// Post `body` from node `i` to the channel named `channel`.
async fn post_in(community: &Community, i: usize, channel: &str, body: &str) {
    community.nodes[i]
        .ok(IpcRequest::Community(CommunityRequest::Messages(
            ChannelMessageRequest::ChannelSend(messages::ChannelSend {
                community: community.anchor.clone(),
                channel: channel.into(),
                body: body.into(),
                reply_to: None,
                draft: None,
            }),
        )))
        .await;
}

/// Whether node `i`'s page of the channel `channel_id` holds `body` within
/// the limit.
async fn holds_in(community: &Community, i: usize, channel_id: &str, body: &str) -> bool {
    eventually(&community.sim, LIMIT, || async {
        community.nodes[i]
            .call(IpcRequest::Community(CommunityRequest::Messages(
                ChannelMessageRequest::ChannelMessages(messages::ChannelMessages {
                    channel: channel_id.to_owned(),
                    limit: 100,
                    before: None,
                }),
            )))
            .await
            .is_ok_and(|page| messages(&page).iter().any(|m| m["body"] == body))
    })
    .await
}

/// Whether the network holds `record`'s outbox head at `seq` or above.
fn appended_through(community: &Community, record: &str, seq: u32) -> bool {
    community
        .sim
        .network_get(record, OUTBOX)
        .is_some_and(|head| head.seq >= seq)
}

#[tokio::test(flavor = "current_thread", start_paused = true)]
async fn a_second_device_reads_and_extends_the_outbox_it_shares() {
    let mut community = Community::create(3, 2163).await;
    community.join(A).await;
    let p = community.pseudonym(A).await;
    let me = PseudonymKey::from_hex_lossy(&p);
    let record = community.nodes[A]
        .host
        .governance()
        .governance_state(&community.anchor)
        .expect("A's merged state")
        .members[&me]
        .member_record
        .clone();
    // A second channel, listed by A before the backup. A's post made after
    // the backup goes there: each device numbers its posts per channel on
    // its own, and a same-channel number collision on the shared record is
    // a separate defect (179), not what this test asserts.
    let den = community.nodes[0]
        .ok(IpcRequest::Community(CommunityRequest::Channels(
            ChannelRequest::ChannelCreate(channels::ChannelCreate {
                community: community.anchor.clone(),
                name: "den".into(),
                kind: "text".into(),
                category: None,
                topic: None,
                slowmode_seconds: 0,
                parent_voice_channel: None,
            }),
        )))
        .await["id"]
        .as_str()
        .expect("a channel id")
        .to_owned();
    assert!(
        eventually(&community.sim, LIMIT, || async {
            community.nodes[A]
                .call(IpcRequest::Community(CommunityRequest::Channels(
                    ChannelRequest::ChannelList(channels::ChannelList {
                        community: community.anchor.clone(),
                    }),
                )))
                .await
                .is_ok_and(|l| (l.as_array().into_iter().flatten()).any(|c| c["id"] == den))
        })
        .await,
        "A lists the second channel"
    );
    community
        .post(A, "before the backup")
        .await
        .expect("A posts");
    assert!(community.history_holds(0, "before the backup", LIMIT).await);

    // B: A's data root and record store restored on node 2 without the
    // device vault; A posts once more before B starts, so B's copy of the
    // outbox head is one post behind the network's.
    community.nodes[B]
        .ok(IpcRequest::from(rekindle_ipc::protocol::identity::Lock))
        .await;
    community.nodes[A]
        .ok(IpcRequest::from(rekindle_ipc::protocol::identity::Lock))
        .await;
    let backup = crate::data_root::snapshot(&community.sim, &community.nodes[A]);
    unlock(&community, A).await;
    let restored_head = community
        .sim
        .network_get(&record, OUTBOX)
        .expect("A's outbox head")
        .seq;
    post_in(&community, A, "den", "after the backup").await;
    assert!(
        eventually(&community.sim, LIMIT, || async {
            appended_through(&community, &record, restored_head + 1)
        })
        .await,
        "A's second post lands before B starts"
    );
    let p_key = community.nodes[A].public_key.clone().expect("p's identity");
    crate::data_root::restore_as_new_device(&community.sim, &community.nodes[B], &backup, &p_key);
    let node = community.nodes.pop().expect("node 2");
    let mut node = node.restart(&community.sim, Duration::from_secs(1)).await;
    node.public_key = Some(p_key);
    community.nodes.push(node);
    unlock(&community, B).await;
    enrol(&community, B).await;
    assert!(device_status(&community, B, "enrolled").await);

    // B is one of p's two devices: it reads the shared outbox from the
    // network and shows the post its restored copy lacked.
    assert!(
        holds_in(&community, B, &den, "after the backup").await,
        "B shows A's post made after the backup"
    );
    assert!(
        community.sim.app_gets_at(B, &record, OUTBOX) > 0,
        "B read p's outbox head from the network"
    );

    // A merges B's endorsement before B posts: A is no longer p's only
    // device.
    assert!(
        eventually(&community.sim, LIMIT, || async {
            community.nodes[A]
                .host
                .governance()
                .governance_state(&community.anchor)
                .and_then(|state| state.devices.member(&me).map(|d| d.endorsements.len()))
                == Some(2)
        })
        .await,
        "A merges B's endorsement"
    );

    // B's first post chains onto A's latest entry with one head write.
    let head = community
        .sim
        .network_get(&record, OUTBOX)
        .expect("p's outbox head")
        .seq;
    let sets = community.sim.app_sets_at(B, &record, OUTBOX);
    community
        .post(B, "from the second device")
        .await
        .expect("B posts");
    assert!(
        eventually(&community.sim, LIMIT, || async {
            appended_through(&community, &record, head + 1)
        })
        .await,
        "B's post lands"
    );
    assert_eq!(
        community.sim.app_sets_at(B, &record, OUTBOX) - sets,
        1,
        "B's post is one head write, chained onto A's entries, never refused as SeqMoved"
    );
    for body in ["before the backup", "from the second device"] {
        assert!(
            community.history_holds(0, body, LIMIT).await,
            "another member reads every post of p's, from both devices"
        );
    }
    assert!(holds_in(&community, 0, &den, "after the backup").await);

    // A reads B's post from the shared outbox on the network.
    assert!(
        community
            .history_holds(A, "from the second device", LIMIT)
            .await,
        "A, having merged B's endorsement, reads B's post"
    );
}
