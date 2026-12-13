//! A queued departure is cancelled only by a roster its group's creator
//! signed (review of #124, finding 4).

use rekindle_codec::capnp_codec::direct::{DirectBody, DmTypeId, GroupDmLeave};

use super::departs_from;
use crate::operations::dm::handshake::client_prefix;
use crate::operations::dm::Framed;

const GROUP: [u8; 16] = [3; 16];

fn leave_row(creator: &str) -> (String, Vec<u8>) {
    let body = DirectBody::GroupDmLeave(GroupDmLeave {
        group_id: GROUP,
        epoch: 1,
        membership_generation: [0; 16],
    })
    .encode()
    .unwrap();
    let payload = serde_json::to_vec(&Framed::Departure {
        type_id: DmTypeId::GroupDmLeave.as_u16(),
        body,
        profile_record_key: "VLD0:profile".into(),
        retried: false,
        creator: creator.to_owned(),
    })
    .unwrap();
    (
        format!("{}row", client_prefix(DmTypeId::GroupDmLeave)),
        payload,
    )
}

#[test]
fn the_left_groups_creator_cancels_the_departure() {
    let (ann, mallory) = ("a".repeat(64), "f".repeat(64));
    let (id, payload) = leave_row(&ann);
    assert!(departs_from(&id, &payload, &GROUP, &ann));
    assert!(
        !departs_from(&id, &payload, &GROUP, &mallory),
        "an invite naming the left group's id, signed by anyone else, is no re-admission"
    );
    assert!(
        !departs_from(&id, &payload, &[4; 16], &ann),
        "another group"
    );
}
