use super::render;
use rekindle_types::dto::community::DeviceStatus;
use rekindle_types::dto::community_capability::{DeviceReEnrolBlock, DeviceReEnrolControl};
use rekindle_types::subscription_events::{GovernanceEvent, MembershipEvent, SubscriptionEvent};

fn kicked(reason: Option<&str>) -> SubscriptionEvent {
    SubscriptionEvent::Membership(MembershipEvent::Kicked {
        community: "c".repeat(64),
        target_pseudonym: "t".repeat(64),
        removed_by: Some("b".repeat(64)),
        removed_by_name: Some("Ann".into()),
        reason: reason.map(str::to_owned),
        posting_disabled_reason: None,
    })
}

/// A kick shows who removed the member and why, in text and JSONL.
#[test]
fn a_kick_streams_its_remover_and_reason() {
    let event = kicked(Some("spam\u{1b}[2J"));
    let line = render(&event).expect("a kick is a community event");
    assert!(line.ends_with("was kicked by Ann: spam"), "{line}");
    let json = crate::output::format::jsonl_line(&event).expect("serializes");
    let value: serde_json::Value = serde_json::from_str(&json).expect("one JSON object");
    assert_eq!(value["membership"]["kicked"]["reason"], "spam\u{1b}[2J");
    assert!(!json.contains('\n'), "one line per event: {json}");
    let bare = render(&kicked(None)).expect("a kick is a community event");
    assert!(bare.ends_with("was kicked by Ann"), "{bare}");
}

/// Our leave streams a line in text and its camelCase tag in JSONL.
#[test]
fn our_forget_streams_a_line() {
    let event = SubscriptionEvent::Membership(MembershipEvent::Forgotten {
        community: "c".repeat(64),
        posting_disabled_reason: None,
    });
    let line = render(&event).expect("a forget is a community event");
    assert!(line.ends_with(": we no longer belong to it"), "{line}");
    let json = crate::output::format::jsonl_line(&event).expect("serializes");
    let value: serde_json::Value = serde_json::from_str(&json).expect("one JSON object");
    assert_eq!(
        value["membership"]["forgotten"]["community"],
        "c".repeat(64)
    );
}

/// A ban without a remover name falls back to the remover's key.
#[test]
fn a_ban_names_the_remover_key_without_a_card() {
    let event = SubscriptionEvent::Membership(MembershipEvent::Banned {
        community: "c".repeat(64),
        target_pseudonym: "t".repeat(64),
        removed_by: Some("b".repeat(64)),
        removed_by_name: None,
        reason: None,
        posting_disabled_reason: None,
    });
    let line = render(&event).expect("a ban is a community event");
    assert!(line.ends_with("was banned by bbbbbbbb…bbbb"), "{line}");
}

/// A join before the card is read shows the key alone; the card's name
/// follows as its own line (plan E3.2 F9-2).
#[test]
fn a_join_shows_the_key_until_the_card_names_the_member() {
    let joined = SubscriptionEvent::Membership(MembershipEvent::Joined {
        community: "c".repeat(64),
        pseudonym: "p".repeat(64),
        display_name: None,
        role_ids: Vec::new(),
    });
    let line = render(&joined).expect("a join is a community event");
    assert!(line.ends_with(": pppppppp…pppp joined"), "{line}");
    let card = SubscriptionEvent::Membership(MembershipEvent::MemberCardChanged {
        community: "c".repeat(64),
        pseudonym: "p".repeat(64),
        display_name: "Ann".into(),
        custom_status: None,
    });
    let line = render(&card).expect("a card name is a community event");
    assert!(
        line.ends_with(": Ann (pppppppp…pppp) is named on its card"),
        "{line}"
    );
}

/// Events outside a community are not this watch's.
#[test]
fn other_events_are_not_shown() {
    let event = SubscriptionEvent::UnreadChanged(rekindle_types::subscription_events::UnreadIn {
        context: rekindle_types::subscription_events::UnreadContext::FriendRequests,
        unread: rekindle_types::attention::Unread {
            direct: 1,
            ..Default::default()
        },
    });
    assert!(render(&event).is_none());
}

#[test]
fn device_catch_up_shows_the_hosts_posting_reason() {
    let render_catch_up = |status, blocked| {
        let event = SubscriptionEvent::Governance(GovernanceEvent::CatchUp {
            community: "c".repeat(64),
            catching_up: false,
            pending: Vec::new(),
            device_re_enrol: DeviceReEnrolControl::new(status, blocked),
        });
        render(&event).expect("catch-up is a community event")
    };
    assert!(render_catch_up(DeviceStatus::NeedsReenrol, None)
        .ends_with("caught up. Re-enrol this device to post here."));
    assert!(
        render_catch_up(DeviceStatus::NeedsReenrol, Some(DeviceReEnrolBlock::Held))
            .ends_with("caught up. You can post here once the waiting re-enrolment catches up.")
    );
    assert!(render_catch_up(DeviceStatus::Enrolled, None).ends_with(": caught up"));
}
