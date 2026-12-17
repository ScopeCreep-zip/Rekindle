//! [`MemberDevices::sole_device`] over the sets a member's devices hold.

use rekindle_types::governance::DeviceEndorsement;

use crate::device_judge::MemberDevices;

const OURS: [u8; 32] = [1; 32];
const OTHER: [u8; 32] = [2; 32];

/// An endorsement of `key` at `incarnation`; the predicate reads only the
/// set's keys, never a signature.
fn endorsement(key: [u8; 32], incarnation: u64) -> DeviceEndorsement {
    DeviceEndorsement {
        device_key: key,
        incarnation,
        extends_set: [0; 32],
        extends_elements: Vec::new(),
        device_record: "VLD0:device".to_owned(),
        device_record_owner: "owner".to_owned(),
        fork_evidence: [0; 32],
        endorsement_sig: vec![0; 64],
    }
}

fn endorsed(keys: &[([u8; 32], u64)]) -> MemberDevices {
    let mut devices = MemberDevices::default();
    for (key, incarnation) in keys {
        devices
            .endorsements
            .insert((*incarnation, *key), endorsement(*key, *incarnation));
    }
    devices
}

#[test]
fn our_one_endorsed_key_is_the_sole_device() {
    assert!(endorsed(&[(OURS, 0)]).sole_device(&OURS));
}

#[test]
fn a_set_with_no_endorsement_is_not_ours_alone() {
    assert!(!MemberDevices::default().sole_device(&OURS));
}

#[test]
fn another_devices_key_makes_us_one_of_several() {
    assert!(!endorsed(&[(OURS, 0), (OTHER, 1)]).sole_device(&OURS));
    assert!(!endorsed(&[(OTHER, 0)]).sole_device(&OURS));
}

#[test]
fn a_re_enrolled_incarnation_is_not_the_sole_device() {
    assert!(!endorsed(&[(OURS, 0), (OURS, 1)]).sole_device(&OURS));
}

#[test]
fn a_retired_forked_or_readmitted_key_is_not_the_sole_device() {
    let mut retired = endorsed(&[(OURS, 0)]);
    retired.retirements.insert((OTHER, 0, 3), 3);
    assert!(!retired.sole_device(&OURS));
    let mut forked = endorsed(&[(OURS, 0)]);
    forked.forks.insert(OURS, 2);
    assert!(!forked.sole_device(&OURS));
    let mut readmitted = endorsed(&[(OURS, 0)]);
    readmitted.readmits.insert((OURS, 1, [9; 32]));
    assert!(!readmitted.sole_device(&OURS));
}
