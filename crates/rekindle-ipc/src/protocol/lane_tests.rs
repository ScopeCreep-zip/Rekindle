use super::super::{friend, host, identity, node, quick_wipe, skin};
use super::*;
use rekindle_types::passphrase::Passphrase;
use rekindle_types::unlock::UnlockProof;

fn unlock() -> IpcRequest {
    identity::Unlock {
        identity: "pk".into(),
        proof: UnlockProof::Passphrase(Passphrase::default()),
    }
    .into()
}

#[test]
fn identity_and_key_changes_are_exclusive() {
    for request in [
        IpcRequest::from(identity::Lock),
        unlock(),
        identity::Logout.into(),
        node::Shutdown.into(),
        identity::Rotate {
            passphrase: Passphrase::default(),
        }
        .into(),
        identity::Import {
            archive: String::new(),
            passphrase: Passphrase::default(),
        }
        .into(),
        node::Wipe.into(),
        quick_wipe::Trigger.into(),
    ] {
        assert_eq!(request.lane(), Lane::Exclusive, "{}", request.name());
    }
    assert_eq!(IpcRequest::from(node::Status).lane(), Lane::Query);
    assert_eq!(IpcRequest::from(identity::List).lane(), Lane::Query);
    assert_eq!(
        IpcRequest::from(super::super::dm::Typing {
            peer_key: String::new(),
            typing: true
        })
        .lane(),
        Lane::Write
    );
}

/// Plan SK2-T1: the login window reports a device skin it could not
/// apply before any identity is unlocked, and no agent reports one.
#[test]
fn a_skin_apply_failure_is_open_and_the_users_own() {
    let failed = IpcRequest::from(skin::ApplyFailed {
        window: "login".into(),
        skin: Some("builtin:xfire-classic".into()),
        cause: rekindle_types::dto::skin_library::SkinApplyFailure::SheetError {
            detail: String::new(),
        },
    });
    assert_eq!(failed.name(), "SkinApplyFailed");
    assert_eq!(failed.lane(), Lane::Write);
    assert_eq!(failed.required_clearance(), SecurityLevel::Open);
    assert_eq!(failed.agent_capability(), None);
}

#[test]
fn locked_state_requests_are_open_and_key_moves_are_admin() {
    assert_eq!(
        IpcRequest::from(node::Status).required_clearance(),
        SecurityLevel::Open
    );
    assert_eq!(unlock().required_clearance(), SecurityLevel::Open);
    assert_eq!(
        IpcRequest::from(identity::Export {
            passphrase: Passphrase::default(),
        })
        .required_clearance(),
        SecurityLevel::Admin
    );
    assert_eq!(
        IpcRequest::from(host::PolicyReload).required_clearance(),
        SecurityLevel::Admin
    );
    assert_eq!(
        IpcRequest::from(friend::List).required_clearance(),
        SecurityLevel::Authenticated
    );
}

#[test]
fn name_omits_fields() {
    assert_eq!(unlock().name(), "Unlock");
    assert_eq!(IpcRequest::from(node::Wipe).name(), "NodeWipe");
}
