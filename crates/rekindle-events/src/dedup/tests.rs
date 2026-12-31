//! Tests for [`super::EventDedup`] and [`super::hash_event`].

use super::*;
use rekindle_types::attention::Unread;
use rekindle_types::subscription_events::{
    ConversationRef, FriendEvent, TypingEvent, UnreadContext, UnreadIn, WorkspaceEvent,
};

/// A fixed clock reading: dedup is a pure function of the events and `now`.
const NOW_MS: u64 = 1_700_000_000_000;

#[test]
fn time_buckets_come_from_the_callers_clock() {
    let mut dedup = EventDedup::new(100, 300);
    let event = SubscriptionEvent::Typing(TypingEvent::Started {
        context: ConversationRef::dm("abc123"),
        who: "alice".into(),
        name: "Alice".into(),
    });
    assert!(dedup.check(&event, NOW_MS));
    assert!(!dedup.check(&event, NOW_MS + 1), "same 5 s bucket");
    assert!(dedup.check(&event, NOW_MS + 5_000), "next bucket");
}

#[test]
fn same_event_produces_same_hash() {
    let event = SubscriptionEvent::Friend(FriendEvent::RequestReceived {
        from_key: "abc123".into(),
        display_name: "alice".into(),
        message: "hello".into(),
    });
    let h1 = hash_event(&event, NOW_MS);
    let h2 = hash_event(&event, NOW_MS);
    assert_eq!(h1, h2);
}

#[test]
fn different_events_produce_different_hashes() {
    let e1 = SubscriptionEvent::Friend(FriendEvent::RequestReceived {
        from_key: "abc123".into(),
        display_name: "alice".into(),
        message: "hello".into(),
    });
    let e2 = SubscriptionEvent::Friend(FriendEvent::RequestReceived {
        from_key: "def456".into(),
        display_name: "bob".into(),
        message: "hello".into(),
    });
    assert_ne!(hash_event(&e1, NOW_MS), hash_event(&e2, NOW_MS));
}

#[test]
fn dedup_suppresses_duplicate() {
    let mut dedup = EventDedup::new(100, 300);
    let event = SubscriptionEvent::Friend(FriendEvent::Accepted {
        peer_key: "abc123".into(),
        display_name: None,
    });
    assert!(dedup.check(&event, NOW_MS)); // first: emit
    assert!(!dedup.check(&event, NOW_MS)); // second: suppress
    assert_eq!(dedup.suppressed_count(), 1);
}

#[test]
fn unread_changed_never_deduped() {
    let mut dedup = EventDedup::new(100, 300);
    let event = SubscriptionEvent::UnreadChanged(UnreadIn {
        context: UnreadContext::FriendRequests,
        unread: Unread {
            direct: 3,
            ..Unread::default()
        },
    });
    assert!(dedup.check(&event, NOW_MS));
    assert!(dedup.check(&event, NOW_MS)); // same event, still emitted
    assert_eq!(dedup.suppressed_count(), 0);
}

/// The list can change twice and read the same: a session made and deleted.
#[test]
fn workspace_changes_are_never_merged() {
    let mut dedup = EventDedup::new(100, 300);
    let event = SubscriptionEvent::Workspace(WorkspaceEvent::SessionListStale);
    assert!(dedup.check(&event, NOW_MS));
    assert!(dedup.check(&event, NOW_MS));
}

#[test]
fn successive_inbox_invalidations_each_refresh_the_invite_list() {
    let mut dedup = EventDedup::new(100, 300);
    let event = SubscriptionEvent::Governance(GovernanceEvent::InviteJoinInboxChanged {
        community: "anchor".into(),
        invite_id: "invite".into(),
    });
    assert!(dedup.check(&event, NOW_MS));
    assert!(dedup.check(&event, NOW_MS));
}

/// React, take it back, react again: the last one is what stands, so it is
/// published though it says what the first did. A second ban likewise.
#[test]
fn a_change_undone_and_made_again_is_published_again() {
    let reaction = |added: bool| {
        let (community, channel) = ("anchor".to_owned(), "ch".to_owned());
        let (message_id, emoji) = ("m1".to_owned(), "wave".to_owned());
        let reactor_pseudonym = "pk".to_owned();
        SubscriptionEvent::Social(if added {
            SocialEvent::ReactionAdded {
                community,
                channel,
                message_id,
                emoji,
                reactor_pseudonym,
            }
        } else {
            SocialEvent::ReactionRemoved {
                community,
                channel,
                message_id,
                emoji,
                reactor_pseudonym,
            }
        })
    };
    let bans = SubscriptionEvent::Governance(GovernanceEvent::BansChanged {
        community: "anchor".into(),
    });
    let expressions = SubscriptionEvent::Governance(GovernanceEvent::ExpressionsChanged {
        community: "anchor".into(),
    });
    let mut dedup = EventDedup::new(100, 300);
    for event in [
        reaction(true),
        reaction(false),
        reaction(true),
        bans.clone(),
        bans,
        expressions.clone(),
        expressions,
    ] {
        assert!(dedup.check(&event, NOW_MS), "{event:?}");
    }
}

/// Stop, start, stop: the same `paused` state twice is two real
/// changes, so neither is suppressed (plan E7.2 G12).
#[test]
fn transfer_events_never_deduped() {
    use rekindle_types::dto::transfer::TransferState;
    use rekindle_types::subscription_events::TransferEvent;
    let mut dedup = EventDedup::new(100, 300);
    let event = SubscriptionEvent::Transfer(TransferEvent::StateChanged {
        attachment_id: "att".into(),
        state: TransferState::Paused,
    });
    assert!(dedup.check(&event, NOW_MS));
    assert!(dedup.check(&event, NOW_MS));
    assert_eq!(dedup.suppressed_count(), 0);
}

#[test]
fn capacity_eviction() {
    let mut dedup = EventDedup::new(2, 300);
    let e1 = SubscriptionEvent::Friend(FriendEvent::Removed {
        peer_key: "a".into(),
    });
    let e2 = SubscriptionEvent::Friend(FriendEvent::Removed {
        peer_key: "b".into(),
    });
    let e3 = SubscriptionEvent::Friend(FriendEvent::Removed {
        peer_key: "c".into(),
    });

    assert!(dedup.check(&e1, NOW_MS));
    assert!(dedup.check(&e2, NOW_MS));
    assert!(dedup.check(&e3, NOW_MS)); // evicts e1
    assert!(dedup.check(&e1, NOW_MS)); // e1 was evicted, so it's new again
    assert_eq!(dedup.len(), 2);
}

/// Two bio changes from one friend inside one bucket are two events: the
/// new bio's digest is part of the hash, so the second is not suppressed.
#[test]
fn two_bio_changes_in_one_bucket_are_both_kept() {
    let mut dedup = EventDedup::new(100, 300);
    let bio = |digest: &str| {
        SubscriptionEvent::Friend(FriendEvent::BioChanged {
            peer_key: "abc123".into(),
            bio_digest: digest.into(),
        })
    };
    assert!(dedup.check(&bio("d1"), NOW_MS));
    assert!(
        dedup.check(&bio("d2"), NOW_MS + 1),
        "a second change is kept"
    );
    assert!(
        !dedup.check(&bio("d2"), NOW_MS + 2),
        "the same change is not"
    );
}

/// Two messages of one friend are told apart by where they stand, not by the
/// second they came in: the second is shown, and a repeat of it is not.
#[test]
fn two_direct_messages_in_one_millisecond_are_both_kept() {
    use rekindle_types::epoch::{Epoch, StreamPlace};
    use rekindle_types::history_place::HistoryPlace;
    use rekindle_types::hybrid_time::HybridTime;
    use rekindle_types::subscription_events::ChannelMessageEvent;
    let received = |epoch, seq| {
        let in_stream = StreamPlace {
            epoch: Epoch::restored(epoch),
            seq,
        };
        SubscriptionEvent::ChannelMessage(ChannelMessageEvent::DirectMessageReceived {
            peer_key: "pk".into(),
            timestamp: NOW_MS,
            place: HistoryPlace::of(HybridTime::unordered(NOW_MS), "pk", Some(in_stream), 0),
            sender_name: None,
            body: Some("hi".into()),
            decryption_failed: false,
            automod_blurred: false,
            conversation_id: "pk".into(),
            server_message_id: None,
            reply_to_id: None,
            is_own: false,
        })
    };
    let mut dedup = EventDedup::new(100, 300);
    assert!(dedup.check(&received(1, 1), NOW_MS));
    assert!(dedup.check(&received(1, 2), NOW_MS), "the next message");
    assert!(
        dedup.check(&received(2, 1), NOW_MS),
        "the first of a stream begun again"
    );
    assert!(!dedup.check(&received(1, 2), NOW_MS), "a repeat");
}

/// SR2b: successive retries of one group send are distinct changes, not
/// one change repeated, so the dedup window never merges them.
#[test]
fn successive_group_send_retries_are_not_merged() {
    use rekindle_types::message::{DeliveryRetry, SendState};
    use rekindle_types::subscription_events::GroupDmEvent;
    let retry = |attempts| {
        SubscriptionEvent::GroupDm(GroupDmEvent::SendStatus {
            group_id: "g1".into(),
            client_id: "c1".into(),
            state: SendState::Sent,
            retry: Some(DeliveryRetry {
                attempts,
                next_attempt_at: 9_000,
            }),
        })
    };
    let mut dedup = EventDedup::new(100, 300);
    assert!(dedup.check(&retry(1), NOW_MS));
    assert!(
        dedup.check(&retry(2), NOW_MS),
        "the second retry is published"
    );
}
