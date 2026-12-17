use super::{
    CallClosed, DirectBody, GroupCallMember, GroupCallParticipantLeft, GroupId, RingAck,
    RingBinding, RingCancel, RingOffer, RingRosterMember,
};

pub(super) fn ring_samples(group_id: GroupId) -> [DirectBody; 3] {
    let binding = RingBinding {
        group_id,
        call_id: RingBinding::committed_call_id(&[7; 16], 60_000, &group_id, &"ab".repeat(32)),
        initiator: "ab".repeat(32),
        recipient: "cd".repeat(32),
        initiator_generation: [8; 16],
        recipient_generation: [9; 16],
        expires_at_ms: 60_000,
        seq: 1,
        call_nonce: [7; 16],
    };
    [
        DirectBody::RingOffer(RingOffer {
            binding: binding.clone(),
            kind: 0,
            invitees: vec![binding.recipient.clone()],
            roster: vec![
                RingRosterMember {
                    identity: binding.initiator.clone(),
                    membership_generation: binding.initiator_generation,
                },
                RingRosterMember {
                    identity: binding.recipient.clone(),
                    membership_generation: binding.recipient_generation,
                },
            ],
        }),
        DirectBody::RingAck(RingAck {
            binding: binding.clone(),
            offer_seq: binding.seq,
        }),
        DirectBody::RingCancel(RingCancel {
            binding,
            terminal_seq: 2,
        }),
    ]
}

pub(super) fn control_samples() -> [DirectBody; 4] {
    [
        DirectBody::GroupCallAccept(GroupCallMember {
            joined_at_ms: 123_000,
            transition_seq: 1,
            call_id: "0b".repeat(16),
            pubkey: "cd".repeat(32),
        }),
        DirectBody::GroupCallDecline(CallClosed {
            call_id: "0b".repeat(16),
            reason: "no".into(),
        }),
        DirectBody::GroupCallParticipantJoined(GroupCallMember {
            joined_at_ms: 0,
            transition_seq: 1,
            call_id: "0b".repeat(16),
            pubkey: "ef".repeat(32),
        }),
        DirectBody::GroupCallParticipantLeft(GroupCallParticipantLeft {
            transition_seq: 2,
            call_id: "0b".repeat(16),
            participant_pubkey: "ef".repeat(32),
            reason: "left".into(),
        }),
    ]
}
