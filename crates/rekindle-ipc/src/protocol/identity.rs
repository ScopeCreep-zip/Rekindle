//! The identities on this device, carried as `IpcRequest::Identity`:
//! creating one, listing them, unlocking one and locking it, the unlocked
//! one's public data, moving one out and in as an archive, rotating its key
//! and deleting one.
//!
//! Each request is a type here, with its answer, its name, its lane and who
//! may send it stated once, beside it ([`Request`](super::Request)). An
//! agent may read the unlocked identity's public data and nothing else.

use rekindle_types::dto::identity::{
    IdentityExported, IdentityImported, IdentityRotated, IdentityShown, IdentitySummary,
    IdentityView,
};
use rekindle_types::passphrase::Passphrase;
use rekindle_types::unlock::UnlockProof;

use super::request::{domain, request};
use super::AgentCapability::IdentityRead;
use super::REDACTED;

request! {
    /// Create an identity and unlock it: its vault and database under
    /// `passphrase`, then the unlock, whose own-records stage publishes its
    /// records once the network has a route. Without a name it is `User_`
    /// and its key's first eight characters.
    Create { display_name: Option<String>, passphrase: Passphrase },
    "IdentityCreate", Exclusive, Open, None => IdentityView
}

/// The name is the user's words: whether one was given. Never the
/// passphrase.
impl std::fmt::Debug for Create {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Create")
            .field("named", &self.display_name.is_some())
            .field("passphrase", &REDACTED)
            .finish()
    }
}

request! {
    /// The identities on this device, oldest first. Needs no unlock: the
    /// registry holds no secret.
    #[derive(Debug)]
    List,
    "IdentityList", Query, Open, None => Vec<IdentitySummary>
}

request! {
    /// Unlock `identity` (a public key from [`List`]) by any of its
    /// factors: open its vault and database, resume its session, become
    /// operational. Sent for the identity already unlocked, it checks the
    /// proof and gives this client the unlocking client's clearance.
    Unlock { identity: String, proof: UnlockProof },
    "Unlock", Exclusive, Open, None => IdentityView
}

/// Never the proof.
impl std::fmt::Debug for Unlock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Unlock")
            .field("identity", &self.identity)
            .field("proof", &REDACTED)
            .finish()
    }
}

request! {
    /// Lock the unlocked identity: drop its keys and everything its unlock
    /// made. Locking what is locked succeeds.
    #[derive(Debug)]
    Lock,
    "Lock", Exclusive, Open, None => ()
}

request! {
    /// Log out: announce offline, then lock and deselect the identity.
    #[derive(Debug)]
    Logout,
    "Logout", Exclusive, Open, None => ()
}

request! {
    /// The unlocked identity's public data; `None` while locked.
    #[derive(Debug)]
    Show,
    "IdentityShow", Query, Authenticated, Some(IdentityRead) => Option<IdentityShown>
}

request! {
    /// The unlocked identity as an archive: its registry entry, vault and
    /// header, sealed by the vault's passphrase. A wrong passphrase counts.
    Export { passphrase: Passphrase },
    "IdentityExport", Query, Admin, None => IdentityExported
}

impl std::fmt::Debug for Export {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Export")
            .field("passphrase", &REDACTED)
            .finish()
    }
}

request! {
    /// Install an identity from an exported archive (base64). It is opened
    /// with `passphrase` to verify it, and stays locked.
    Import { archive: String, passphrase: Passphrase },
    "IdentityImport", Exclusive, Open, None => IdentityImported
}

/// The archive is an identity: its length only. Never the passphrase.
impl std::fmt::Debug for Import {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Import")
            .field("archive_len", &self.archive.len())
            .field("passphrase", &REDACTED)
            .finish()
    }
}

request! {
    /// Rotate the unlocked identity's Ed25519 keypair: friends are told,
    /// then the identity is locked and moved to its new key.
    Rotate { passphrase: Passphrase },
    "IdentityRotate", Exclusive, Admin, None => IdentityRotated
}

impl std::fmt::Debug for Rotate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Rotate")
            .field("passphrase", &REDACTED)
            .finish()
    }
}

request! {
    /// Delete `identity`. Protected: the Host's gate asks for its
    /// passphrase.
    #[derive(Debug)]
    Delete { identity: String },
    "IdentityDelete", Exclusive, Open, None => ()
}

domain! {
    /// A request about an identity on this device. The order is the wire: a
    /// request is added at the end.
    IdentityRequest in Identity {
        Create,
        List,
        Unlock,
        Lock,
        Logout,
        Show,
        Export,
        Import,
        Rotate,
        Delete,
    }
}
