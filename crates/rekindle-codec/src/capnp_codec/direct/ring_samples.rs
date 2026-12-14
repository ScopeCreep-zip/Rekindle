use super::{DirectBody, GroupId, RingAck, RingBinding, RingCancel, RingOffer, RingRosterMember};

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
