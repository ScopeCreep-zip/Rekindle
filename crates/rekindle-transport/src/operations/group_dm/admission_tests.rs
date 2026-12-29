//! The key frame gate's edges (defect 83, review of #124 limit (a) and S2):
//! it defers only a `GroupDmAccept` naming a group we hold at a generation
//! our roster never showed for its sender or for us, its recipient; an
//! ended one, either side, is consumed as stale.

use rekindle_codec::capnp_codec::direct::{
    ContentHint, DirectBody, DmContent, GroupDmAccept, GroupDmLeave,
};

use rekindle_db::ratchet::Verdict;

use super::{admits, HeldAdmission};

const HELD: [u8; 16] = [1; 16];
const OURS: [u8; 16] = [7; 16];
/// Our own admission, as the key frames' recipient.
const MINE: [u8; 16] = [3; 16];

fn plaintext(body: &DirectBody) -> Vec<u8> {
    DmContent {
        content_hint: ContentHint::Default,
        time: rekindle_types::hybrid_time::HybridTime::default(),
        payload: body.encode().unwrap(),
        stream_place: None,
        chain_seq: 0,
    }
    .encode()
    .unwrap()
}

fn key_frame(group_id: [u8; 16], membership_generation: [u8; 16]) -> Vec<u8> {
    key_frame_for(group_id, membership_generation, MINE)
}

fn key_frame_for(
    group_id: [u8; 16],
    membership_generation: [u8; 16],
    recipient_generation: [u8; 16],
) -> Vec<u8> {
    plaintext(&DirectBody::GroupDmAccept(GroupDmAccept {
        group_id,
        epoch: 1,
        sender_key: [2; 32],
        chain_record_key: format!("VLD0:{}", "a".repeat(43)),
        membership_generation,
        recipient_generation,
    }))
}

fn held() -> [HeldAdmission; 1] {
    [HeldAdmission {
        group_id: HELD,
        current: OURS,
        ended: vec![[5; 16]],
        own_current: MINE,
        own_ended: vec![[4; 16]],
    }]
}

#[test]
fn only_a_held_groups_key_frame_at_another_generation_is_deferred() {
    let held = held();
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

/// The recipient's side of the binding (#124): a copy framed for an
/// admission of ours the roster ended is consumed, one for an admission of
/// ours not reached yet waits, and an ended side wins over a waiting one.
#[test]
fn a_key_frame_is_judged_by_our_admission_as_its_recipient_too() {
    let held = held();
    assert_eq!(
        admits(&held, &key_frame_for(HELD, OURS, [4; 16])),
        Verdict::Consume,
        "framed for an admission of ours a re-admission ended"
    );
    assert_eq!(
        admits(&held, &key_frame_for(HELD, OURS, [0; 16])),
        Verdict::Consume,
        "framed for our first admission while the roster shows a later one"
    );
    assert_eq!(
        admits(&held, &key_frame_for(HELD, OURS, [6; 16])),
        Verdict::Defer,
        "framed for an admission of ours whose grow has not reached us"
    );
    assert_eq!(
        admits(&held, &key_frame_for(HELD, [8; 16], [4; 16])),
        Verdict::Consume,
        "their side not reached, ours ended: stale, never deferred"
    );
    assert_eq!(
        admits(&held, &key_frame_for(HELD, [5; 16], [6; 16])),
        Verdict::Consume,
        "their side ended, ours not reached: stale"
    );
}
