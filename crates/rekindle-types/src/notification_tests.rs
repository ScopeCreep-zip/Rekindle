use super::*;

#[test]
fn attachment_state_round_trip() {
    for raw in 0..=8u8 {
        let state = AttachmentState::from_u8(raw);
        assert_eq!(state as u8, raw);
        // The name it is told by is one Veilid uses, and reads back as it.
        assert_eq!(AttachmentState::from_veilid_string(state.as_str()), state);
        assert_eq!(state.as_str(), state.as_str().to_lowercase());
    }
    assert_eq!(AttachmentState::from_u8(255), AttachmentState::Detached);
}

#[test]
fn attachment_state_from_veilid_string() {
    assert_eq!(
        AttachmentState::from_veilid_string("FullyAttached"),
        AttachmentState::FullyAttached
    );
    assert_eq!(
        AttachmentState::from_veilid_string("garbage"),
        AttachmentState::Detached
    );
}

#[test]
fn is_attached_correct() {
    assert!(!AttachmentState::Detached.is_attached());
    assert!(!AttachmentState::Attaching.is_attached());
    assert!(AttachmentState::AttachedWeak.is_attached());
    assert!(AttachmentState::AttachedGood.is_attached());
    assert!(AttachmentState::FullyAttached.is_attached());
    assert!(!AttachmentState::Detaching.is_attached());
}

#[test]
fn notification_serializes_round_trip() {
    let notif = TransportNotification::DmReceived {
        sender_key: "abc".into(),
        sender_name: "alice".into(),
        timestamp: 42,
    };
    let json = serde_json::to_string(&notif).unwrap();
    let parsed: TransportNotification = serde_json::from_str(&json).unwrap();
    match parsed {
        TransportNotification::DmReceived { timestamp, .. } => {
            assert_eq!(timestamp, 42);
        }
        _ => panic!("wrong variant"),
    }
}
