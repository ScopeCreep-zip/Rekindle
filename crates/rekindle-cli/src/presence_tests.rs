use rekindle_types::subscription_events::{
    GameActivity, PresenceEvent, PresenceSnapshot, SubscriptionEvent,
};

use super::presence_line;

fn away() -> PresenceSnapshot {
    PresenceSnapshot {
        status: Some("away".into()),
        status_message: None,
        game: None,
        idle: None,
    }
}

fn friend(snapshot: PresenceSnapshot) -> SubscriptionEvent {
    SubscriptionEvent::Presence(PresenceEvent::FriendChanged {
        peer_key: "ab".repeat(32),
        snapshot,
    })
}

fn member(community: &str) -> SubscriptionEvent {
    SubscriptionEvent::Presence(PresenceEvent::CommunityMemberChanged {
        community: community.into(),
        pseudonym: "cd".repeat(32),
        snapshot: away(),
    })
}

#[test]
fn a_friends_change_is_a_line_with_only_what_was_seen() {
    let line = presence_line(&friend(away()), None).expect("a line");
    assert!(line.ends_with(": away"), "{line}");
    let playing = PresenceSnapshot {
        status_message: Some("back at 8".into()),
        game: Some(GameActivity::Idle),
        ..away()
    };
    let line = presence_line(&friend(playing), None).expect("a line");
    assert!(
        line.ends_with(": away, back at 8, playing nothing"),
        "{line}"
    );
    let nothing = PresenceSnapshot {
        status: None,
        ..away()
    };
    assert_eq!(presence_line(&friend(nothing), None), None);
}

#[test]
fn members_are_shown_of_the_named_community_alone() {
    assert_eq!(presence_line(&member("one"), None), None);
    assert_eq!(presence_line(&member("one"), Some("two")), None);
    assert!(presence_line(&member("one"), Some("one")).is_some());
}

#[test]
fn our_own_changes_are_not_watched() {
    let ours = SubscriptionEvent::Presence(PresenceEvent::SelfChanged {
        public_key: "ef".repeat(32),
        snapshot: away(),
    });
    assert_eq!(presence_line(&ours, None), None);
}
