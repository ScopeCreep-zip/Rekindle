//! A withdrawn join is held as session state (defect 160): set when the
//! withdrawal drops the community, served in every later standing snapshot
//! with the community's name, and ended by its window's close (the chosen
//! rule) or the session's end. A leave is never held.

use rekindle_types::join_refusal::JoinRefusal;
use rekindle_types::subscription_events::{MembershipEvent, SubscriptionEvent};

use super::mek_transfer_tests::queued_for_a_joiner;
use super::{create_ann, offline_host};
use crate::host::adapters::governance::HoldEnd;
use crate::host::Host;

/// The membership events about `c1` in the session's standing snapshot.
fn standing_about_c1(host: &Host) -> Vec<MembershipEvent> {
    host.standing()
        .into_iter()
        .filter_map(|sequenced| match sequenced.event {
            SubscriptionEvent::Membership(
                m @ (MembershipEvent::JoinWithdrawn { .. } | MembershipEvent::Forgotten { .. }),
            ) => Some(m),
            _ => None,
        })
        .filter(|m| match m {
            MembershipEvent::JoinWithdrawn { community, .. }
            | MembershipEvent::Forgotten { community, .. } => community == "c1",
            _ => false,
        })
        .collect()
}

/// A Host holding `c1` (an inviter with a queued key transfer), with the
/// community's name as the Host holds it.
async fn holding_c1(dir: &tempfile::TempDir) -> (std::sync::Arc<Host>, String) {
    let host = offline_host(dir).await;
    let owner = create_ann(&host).await.public_key;
    queued_for_a_joiner(&host, &owner).await;
    let name = host
        .ctx
        .communities
        .map()
        .read()
        .get("c1")
        .expect("c1 held")
        .name
        .clone();
    (host, name)
}

async fn withdraw_c1(host: &Host) {
    host.governance()
        .forget_left_community(
            "c1",
            HoldEnd::JoinWithdrawn(JoinRefusal::InviteUsedUp, [7; 32]),
        )
        .await
        .expect("withdrawn");
}

/// The withdrawal outlives the store entry it ends: a window that subscribes
/// afterwards is handed exactly one `JoinWithdrawn`, in the Host's words and
/// with the community's name, though the community is gone.
#[tokio::test]
async fn a_withdrawn_join_stays_in_the_standing_snapshot_with_its_name() {
    let dir = tempfile::tempdir().unwrap();
    let (host, name) = holding_c1(&dir).await;
    withdraw_c1(&host).await;
    let held = standing_about_c1(&host);
    assert!(
        matches!(held.as_slice(), [MembershipEvent::JoinWithdrawn { name: n, reason_text, op, .. }]
            if *n == name
                && *reason_text == JoinRefusal::InviteUsedUp.withdrawn_text()
                && *op == hex::encode([7; 32])),
        "one standing JoinWithdrawn with the Host's words and the name: {held:?}"
    );
    assert!(
        host.ctx.communities.map().read().get("c1").is_none(),
        "the entry is gone"
    );
    assert_eq!(host.withdrawn_communities(), vec!["c1".to_owned()]);
    host.shutdown().await.unwrap();
}

/// The chosen end: the community's window closing dismisses the banner, so
/// no later window is handed it. Another community's close leaves it.
#[tokio::test]
async fn the_community_windows_close_ends_the_withdrawal() {
    let dir = tempfile::tempdir().unwrap();
    let (host, _) = holding_c1(&dir).await;
    withdraw_c1(&host).await;
    host.join_withdrawal_dismissed("another");
    assert_eq!(
        standing_about_c1(&host).len(),
        1,
        "another window's close keeps it"
    );
    host.join_withdrawal_dismissed("c1");
    assert!(
        standing_about_c1(&host).is_empty(),
        "its own window's close ends it"
    );
    assert_eq!(host.withdrawn_communities(), Vec::<String>::new());
    host.shutdown().await.unwrap();
}

/// A new session (lock, unlock) begins with no withdrawal held.
#[tokio::test]
async fn a_new_session_holds_no_withdrawal() {
    let dir = tempfile::tempdir().unwrap();
    let (host, _) = holding_c1(&dir).await;
    withdraw_c1(&host).await;
    crate::host::test_fixtures::next_session(&host);
    assert_eq!(standing_about_c1(&host).len(), 0);
    host.shutdown().await.unwrap();
}

/// Our leave is said once, live, and never held: a window opened after it
/// lists nothing about the community.
#[tokio::test]
async fn a_leave_is_not_held() {
    let dir = tempfile::tempdir().unwrap();
    let (host, _) = holding_c1(&dir).await;
    host.governance()
        .forget_left_community("c1", HoldEnd::Left)
        .await
        .expect("left");
    assert!(
        standing_about_c1(&host).is_empty(),
        "{:?}",
        standing_about_c1(&host)
    );
    host.shutdown().await.unwrap();
}

/// Defect 160, removal before hydration: the refusal is applied before a
/// window reads its community list, so the list holds nothing; the held
/// withdrawal still carries the community as this user held it (its view
/// and member list, read before the refusal was applied), so that window
/// lays it out as it was.
#[tokio::test]
async fn a_withdrawal_before_the_list_read_carries_the_community_as_held() {
    let dir = tempfile::tempdir().unwrap();
    let (host, name) = holding_c1(&dir).await;
    let governance = host.governance();
    let before = (governance.community_views().await)
        .into_iter()
        .find(|view| view.id == "c1")
        .expect("c1 listed before the refusal");
    let members_before = governance.community_members("c1").await.unwrap_or_default();
    let held = governance.withdrawn_view("c1").await.expect("c1 held");
    host.ctx.communities.keep_withdrawn("c1", held);
    withdraw_c1(&host).await;
    assert!(
        !governance
            .community_views()
            .await
            .iter()
            .any(|view| view.id == "c1"),
        "a window reading its list now finds nothing"
    );
    let standing: Vec<_> = host
        .standing()
        .into_iter()
        .filter_map(|sequenced| match sequenced.event {
            SubscriptionEvent::Membership(MembershipEvent::JoinWithdrawn { held, .. }) => held,
            _ => None,
        })
        .collect();
    let [held] = standing.as_slice() else {
        panic!(
            "one held community in the standing withdrawal: {}",
            standing.len()
        );
    };
    assert_eq!(held.view.id, "c1");
    assert_eq!(held.view.name, name);
    let ids = |channels: &[rekindle_types::dto::community::CommunityChannelView]| {
        channels.iter().map(|c| c.id.clone()).collect::<Vec<_>>()
    };
    assert_eq!(
        ids(&held.view.channels),
        ids(&before.channels),
        "its channels as held"
    );
    assert_eq!(
        held.members.len(),
        members_before.len(),
        "its members as held"
    );
    host.shutdown().await.unwrap();
}

/// Defect 160, the early order with selection: the refusal is applied
/// before the window reads anything, then selecting the community reads
/// its members and its first channel's messages. While the withdrawal is
/// held, the Host answers both from the held view: the members as held and
/// an empty page, never a "not found"; once the window closes, the Host
/// holds neither.
#[tokio::test]
async fn a_held_withdrawal_answers_its_windows_reads_from_the_held_view() {
    use crate::daemon::dispatch::community::Communities;
    use rekindle_ipc::protocol::community::lifecycle::CommunityMembers;
    use rekindle_ipc::protocol::community::messages::ChannelMessages;
    use rekindle_ipc::protocol::Handle as _;

    let dir = tempfile::tempdir().unwrap();
    let (host, _) = holding_c1(&dir).await;
    // c1 holds one text channel, as a joined community does.
    let general: crate::host::community::state::ChannelInfo = serde_json::from_value(
        serde_json::json!({ "id": "c0".repeat(16), "name": "general", "channelType": "text" }),
    )
    .expect("a channel");
    (host.ctx.communities.map().write())
        .get_mut("c1")
        .expect("c1 held")
        .channels
        .push(general);
    let governance = host.governance();
    let held = governance.withdrawn_view("c1").await.expect("c1 held");
    let channel = held
        .view
        .channels
        .first()
        .expect("c1 has a channel")
        .id
        .clone();
    let members_held = held.members.len();
    host.ctx.communities.keep_withdrawn("c1", held);
    withdraw_c1(&host).await;

    let community = Communities::of(&host.ctx);
    let of_c1 = || CommunityMembers {
        anchor: "c1".into(),
    };
    let members = community.handle(of_c1()).await.expect("the held members");
    assert_eq!(members.len(), members_held, "the members as held");
    let read = |before| {
        community.handle(ChannelMessages {
            channel: channel.clone(),
            limit: 50,
            before,
        })
    };
    let page = read(None).await.expect("a held channel's page");
    let page = serde_json::to_value(page).unwrap();
    assert_eq!(
        page["messages"],
        serde_json::json!([]),
        "an empty page for a held channel"
    );
    let cursor: rekindle_types::history_place::HistoryCursor =
        serde_json::from_value(serde_json::json!({
            "epoch": page["epoch"],
            "place": {
                "time": { "wallMs": 1, "tick": 0 },
                "author": "a",
                "streamPlace": null,
                "row": 1,
            },
        }))
        .expect("a cursor");
    let older = serde_json::to_value(read(Some(cursor)).await.unwrap()).unwrap();
    assert_eq!(older, page, "an empty older page of the same epoch");

    host.join_withdrawal_dismissed("c1");
    assert!(
        community.handle(of_c1()).await.is_err(),
        "the window closed: the Host holds the community no more"
    );
    host.shutdown().await.unwrap();
}
