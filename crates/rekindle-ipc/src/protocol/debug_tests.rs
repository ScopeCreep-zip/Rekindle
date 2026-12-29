use super::*;
use crate::protocol::{factor, identity, quick_wipe, FactorRequest, IdentityRequest};
use crate::protocol::{QuickWipeRequest, REDACTED};
use rekindle_types::unlock::UnlockProof;

#[test]
fn no_passphrase_or_archive_reaches_debug_output() {
    let secret = rekindle_test_fixtures::PASSPHRASE_SPOKEN;
    for request in [
        IpcRequest::from(identity::Unlock {
            identity: "pk".into(),
            proof: UnlockProof::Passphrase(secret.into()),
        }),
        identity::Create {
            display_name: Some(secret.into()),
            passphrase: secret.into(),
        }
        .into(),
        identity::Export {
            passphrase: secret.into(),
        }
        .into(),
        identity::Import {
            archive: secret.into(),
            passphrase: secret.into(),
        }
        .into(),
        identity::Rotate {
            passphrase: secret.into(),
        }
        .into(),
        quick_wipe::Arm {
            duress_passphrase: secret.into(),
            shortcut: None,
        }
        .into(),
    ] {
        let shown = format!("{request:?}");
        assert!(!shown.contains(secret), "{shown}");
        assert!(shown.contains(REDACTED), "{shown}");
    }
}

/// Compiles only for a passphrase that is wiped when it drops.
fn wiped_on_drop<T: zeroize::ZeroizeOnDrop>(_: &T) {}

/// Roadmap 1.7: every request that carries a passphrase holds it in a
/// type that zeroizes on drop, so the Host's unlock path leaves no copy
/// of it in freed memory once the request is handled.
#[test]
fn every_passphrase_field_is_wiped_on_drop() {
    let check: fn(&IpcRequest) = |request| match request {
        IpcRequest::Identity(IdentityRequest::Unlock(identity::Unlock {
            proof: UnlockProof::SshKey { signature, .. },
            ..
        }))
        | IpcRequest::Factor(FactorRequest::SshKeyEnrol(factor::SshKeyEnrol {
            signature, ..
        })) => {
            wiped_on_drop(signature);
        }
        IpcRequest::Identity(
            IdentityRequest::Unlock(identity::Unlock {
                proof: UnlockProof::Passphrase(passphrase),
                ..
            })
            | IdentityRequest::Create(identity::Create { passphrase, .. })
            | IdentityRequest::Export(identity::Export { passphrase })
            | IdentityRequest::Import(identity::Import { passphrase, .. })
            | IdentityRequest::Rotate(identity::Rotate { passphrase }),
        )
        | IpcRequest::QuickWipe(QuickWipeRequest::Arm(quick_wipe::Arm {
            duress_passphrase: passphrase,
            ..
        })) => wiped_on_drop(passphrase),
        _ => {}
    };
    check(
        &identity::Rotate {
            passphrase: "p".into(),
        }
        .into(),
    );
}
