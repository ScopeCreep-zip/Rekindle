//! Identity and quick-wipe requests: an identity is named by its public
//! key, a new one has a valid name and a passphrase that is not empty, an
//! archive fits the bus's frame, and a panic shortcut is shaped as its
//! column allows. A passphrase is otherwise opaque: any bytes may be one.

use rekindle_ipc::protocol::{
    identity, quick_wipe, IdentityRequest, IpcResponse, QuickWipeRequest,
};
use rekindle_types::unlock::UnlockProof;

use super::{public_key, reject, ssh_signature, Checked, MAX_ARCHIVE_LEN};

pub(super) fn check(request: &IdentityRequest) -> Checked {
    match request {
        IdentityRequest::Create(identity::Create {
            display_name,
            passphrase,
        }) => new_identity(display_name.as_deref(), passphrase),
        IdentityRequest::Unlock(identity::Unlock { identity, proof }) => {
            public_key(identity, "identity")?;
            match proof {
                UnlockProof::Passphrase(_) => Ok(()),
                UnlockProof::SshKey { id: _, signature } => ssh_signature(signature),
            }
        }
        IdentityRequest::Delete(identity::Delete { identity }) => public_key(identity, "identity"),
        IdentityRequest::Import(identity::Import {
            archive,
            passphrase: _,
        }) => identity_archive(archive),
        IdentityRequest::List(identity::List)
        | IdentityRequest::Lock(identity::Lock)
        | IdentityRequest::Logout(identity::Logout)
        | IdentityRequest::Show(identity::Show)
        | IdentityRequest::Export(identity::Export { passphrase: _ })
        | IdentityRequest::Rotate(identity::Rotate { passphrase: _ }) => Ok(()),
    }
}

pub(super) fn quick_wipe(request: &QuickWipeRequest) -> Checked {
    match request {
        QuickWipeRequest::Arm(quick_wipe::Arm {
            duress_passphrase,
            shortcut,
        }) => arm(duress_passphrase, shortcut.as_deref()),
        QuickWipeRequest::Disarm(quick_wipe::Disarm)
        | QuickWipeRequest::Trigger(quick_wipe::Trigger) => Ok(()),
    }
}

/// A new identity: a name, when given, is a valid display name (a blank one
/// is refused, not taken for none); the passphrase is not empty.
fn new_identity(display_name: Option<&str>, passphrase: &str) -> Checked {
    if let Some(name) = display_name {
        rekindle_types::presence::limits::display_name(name)
            .map_err(|e| reject("display name", &e))?;
    }
    if passphrase.is_empty() {
        return Err(IpcResponse::error(400, "invalid passphrase: empty"));
    }
    Ok(())
}

/// An arming: a duress passphrase, and a panic shortcut shaped as
/// `app_settings.panic_shortcut`'s CHECK allows (`Modifier+Key`, letters,
/// digits and `+`, 3 to 64 characters).
fn arm(duress_passphrase: &str, shortcut: Option<&str>) -> Checked {
    if duress_passphrase.is_empty() {
        return Err(IpcResponse::error(400, "invalid duress passphrase: empty"));
    }
    if let Some(s) = shortcut {
        let shaped = (3..=64).contains(&s.len())
            && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '+')
            && s.split('+').count() >= 2
            && s.split('+').all(|part| !part.is_empty());
        if !shaped {
            return Err(IpcResponse::error(
                400,
                "invalid panic shortcut: Modifier+Key, letters and digits",
            ));
        }
    }
    Ok(())
}

/// An identity archive (base64) within the bus's frame.
fn identity_archive(archive: &str) -> Checked {
    if archive.is_empty() || archive.len() > MAX_ARCHIVE_LEN {
        return Err(IpcResponse::error(
            400,
            format!("invalid archive: 1 to {MAX_ARCHIVE_LEN} base64 characters"),
        ));
    }
    Ok(())
}
