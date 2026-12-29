//! Golden samples for the group DM view.

use rekindle_types::dto::group_dm::{GroupDmView, GroupDmViewMember};
use serde_json::Value;

use super::{pk, to};

pub(super) fn samples(add: &mut impl FnMut(&str, Value)) {
    let member = |digit, label: &str| GroupDmViewMember {
        key: pk(digit),
        label: label.into(),
    };
    add(
        "groupDm.view.pending",
        to(GroupDmView {
            group_id: "0f".repeat(16),
            name: "raid night".into(),
            members: vec![
                member('b', "bob"),
                member('a', "aaaa aaaa"),
                member('c', "carol"),
            ],
            epoch: 0,
            pending: true,
            origin_peer: None,
            favourite: false,
            rename_refused: Some("accept the invite first".into()),
            invite_refused: Some("accept the invite first".into()),
            call_refused: Some("accept the invite first".into()),
        }),
    );
}
