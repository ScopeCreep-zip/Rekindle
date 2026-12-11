//! The key frame gate's edges (defect 83, review of #124 limit (a) and S2):
//! it defers only a `GroupDmAccept` naming a group we hold at a generation
//! our roster never showed for its sender; an ended one is admitted, to be
//! consumed as stale.

use rekindle_codec::capnp_codec::direct::{
    ContentHint, DirectBody, DmContent, GroupDmAccept, GroupDmLeave,
};

use rekindle_db::ratchet::Verdict;

use super::{admits, HeldAdmission};

const HELD: [u8; 16] = [1; 16];
const OURS: [u8; 16] = [7; 16];

fn plaintext(body: &DirectBody) -> Vec<u8> {
    DmContent {
        content_hint: ContentHint::Default,
        sent_at_ms: 0,
        payload: body.encode().unwrap(),
        stream_seq: 0,
        chain_seq: 0,
    }
    .encode()
    .unwrap()
}

fn key_frame(group_id: [u8; 16], membership_generation: [u8; 16]) -> Vec<u8> {
    plaintext(&DirectBody::GroupDmAccept(GroupDmAccept {
        group_id,
        epoch: 1,
        sender_key: [2; 32],
        chain_record_key: format!("VLD0:{}", "a".repeat(43)),
        membership_generation,
    }))
}

#[test]
fn only_a_held_groups_key_frame_at_another_generation_is_deferred() {
    let held = [HeldAdmission {
        group_id: HELD,
        current: OURS,
        ended: vec![[5; 16]],
    }];
    assert_eq!(
        admits(&held, &key_frame(HELD, OURS)),
        Verdict::Admit,
        "the generation we hold"
    );
    assert_eq!(
        admits(&held, &key_frame(HELD, [8; 16])),
        Verdict::Defer,
        "an admission our roster does not show yet"
    );
    assert_eq!(
        admits(&held, &key_frame(HELD, [5; 16])),
        Verdict::Consume,
        "an admission the roster ended: consumed, never opened or deferred"
    );
    assert_eq!(
        admits(&held, &key_frame(HELD, [0; 16])),
        Verdict::Consume,
        "the first admission's, while the roster shows a later one"
    );
    assert_eq!(
        admits(&held, &key_frame([9; 16], [8; 16])),
        Verdict::Admit,
        "a group we do not hold: judged as before (Q1)"
    );
    assert_eq!(
        admits(&[], &key_frame(HELD, [8; 16])),
        Verdict::Admit,
        "we hold no group of theirs"
    );
    let leave = plaintext(&DirectBody::GroupDmLeave(GroupDmLeave {
        group_id: HELD,
        epoch: 1,
        membership_generation: [8; 16],
    }));
    assert_eq!(admits(&held, &leave), Verdict::Admit, "not a key frame");
    assert_eq!(admits(&held, b"not content"), Verdict::Admit, "not content");
}
