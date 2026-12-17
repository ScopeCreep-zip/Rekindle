use rekindle_types::subscription_events::{CallEvent, SubscriptionEvent};

use super::WebviewEvent;

#[test]
fn caller_windows_only() {
    let call_id = "ab".repeat(16);
    let group_id = "ac".repeat(16);
    let labels = [
        ("call-abababababab", true),
        ("chat-gacacacacacacacacacacacacacacacac", true),
        ("call-babababababa", false),
        ("chat-gabababababababababababababababab", false),
        ("chat-aaaaaaaaaaaaaaaa", false),
        ("buddy-list", false),
    ];
    for call in [
        CallEvent::GroupRingConfirmed {
            call_id: call_id.clone(),
            group_id: group_id.clone(),
            leg_ordinal: 0,
        },
        CallEvent::GroupRingWithdrawn {
            call_id: call_id.clone(),
            group_id: group_id.clone(),
            leg_ordinal: 0,
        },
        CallEvent::GroupRingNotReached {
            call_id: call_id.clone(),
            group_id: group_id.clone(),
            leg_ordinal: 1,
        },
    ] {
        let audience = WebviewEvent::Subscription(SubscriptionEvent::Call(call)).audience();
        for (label, allowed) in labels {
            assert_eq!(audience.includes(label), allowed, "{label}");
        }
    }
}
