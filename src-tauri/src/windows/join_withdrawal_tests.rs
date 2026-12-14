//! Only the withdrawn community's own window ends its withdrawal on close
//! (defect 160); and that window, like the buddy list, is handed the
//! withdrawal in its standing snapshot while it is held.

use rekindle_types::join_refusal::JoinRefusal;
use rekindle_types::key_format;
use rekindle_types::subscription_events::{MembershipEvent, SubscriptionEvent};

use super::window_closed;
use crate::test_support::TestHost;
use crate::window_labels as labels;

const COMMUNITY: &str = "VLD0:ggggggggggggggggggggggggggggggggggggggggggg";

fn withdrawn() -> SubscriptionEvent {
    SubscriptionEvent::Membership(MembershipEvent::JoinWithdrawn {
        community: COMMUNITY.into(),
        name: "Lan Night".into(),
        reason: JoinRefusal::InviteUsedUp,
        reason_text: JoinRefusal::InviteUsedUp.withdrawn_text(),
        op: "11".repeat(32),
        posting_disabled_reason: "Posting is disabled because the join was refused.".into(),
        held: None,
    })
}

fn own_label() -> String {
    labels::community_label(Some(&key_format::record_key(COMMUNITY).unwrap()))
}

/// The withdrawal as the Host holds it (`host::join_withdrawal`).
fn hold(t: &TestHost) {
    t.host
        .publish_state(&format!("join-withdrawn:{COMMUNITY}"), withdrawn());
}

#[tokio::test]
async fn the_buddy_list_and_the_community_window_are_handed_the_held_withdrawal() {
    let t = TestHost::start().await;
    hold(&t);
    let payload = serde_json::to_value(withdrawn()).unwrap();
    for label in [labels::BUDDY_LIST.to_owned(), own_label()] {
        let standing = crate::event_snapshot::standing_for(&t.host, &label);
        assert!(
            standing.iter().any(|e| e.standing && e.payload == payload),
            "{label} is handed the withdrawal"
        );
    }
    t.shutdown().await;
}

#[tokio::test]
async fn only_the_community_own_window_ends_its_withdrawal() {
    let t = TestHost::start().await;
    hold(&t);
    for other in [
        labels::BUDDY_LIST.to_owned(),
        labels::community_label(None),
        labels::community_label(Some(
            &key_format::record_key("VLD0:hhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhhh").unwrap(),
        )),
    ] {
        window_closed(&t.host, &other);
        assert_eq!(
            t.host.withdrawn_communities(),
            vec![COMMUNITY.to_owned()],
            "{other} closing keeps it"
        );
    }
    window_closed(&t.host, &own_label());
    assert!(
        t.host.withdrawn_communities().is_empty(),
        "its own window's close ends it"
    );
    t.shutdown().await;
}
