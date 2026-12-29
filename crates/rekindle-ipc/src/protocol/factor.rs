//! Authentication factors, carried as `IpcRequest::Factor`: what opens an
//! identity besides its passphrase. A client queries an identity's factors
//! before it can prove anything, and enrols, lists and revokes the SSH keys
//! of the unlocked identity.
//!
//! Each request is a type here, with its answer, its name, its lane and who
//! may send it stated once, beside it ([`Request`](super::Request)). What
//! opens the identity is the user's own: no agent queries, enrols or
//! revokes.

use rekindle_types::unlock::{EnrolledSshKey, Factors, SshKeyId};

use super::request::{domain, request};

request! {
    /// `identity`'s factors besides its passphrase, and the challenge an
    /// SSH key signs to open it. Asked before any proof exists: it is what
    /// the proof is made from, so it is answered while locked.
    #[derive(Debug)]
    Query { identity: String },
    "FactorQuery", Query, Open, None => Factors
}

request! {
    /// Enrol an SSH key as a factor of the unlocked identity, by the
    /// signature it gave the identity's challenge. Protected: whoever can
    /// use the key can open the identity from then on.
    SshKeyEnrol { key: EnrolledSshKey, signature: zeroize::Zeroizing<Vec<u8>> },
    "SshKeyEnrol", Write, Admin, None => ()
}

/// Never the signature, which opens the identity as a passphrase does, and
/// never which key.
impl std::fmt::Debug for SshKeyEnrol {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SshKeyEnrol").finish_non_exhaustive()
    }
}

request! {
    /// The SSH keys enrolled as factors of the unlocked identity.
    #[derive(Debug)]
    SshKeyList,
    "SshKeyList", Query, Authenticated, None => Vec<EnrolledSshKey>
}

request! {
    /// Revoke an SSH key. Protected. The identity's keys are replaced, so
    /// no copy of its files from before opens with that key; every other
    /// factor goes on working.
    SshKeyRevoke { id: SshKeyId },
    "SshKeyRevoke", Write, Admin, None => ()
}

/// Never which key.
impl std::fmt::Debug for SshKeyRevoke {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SshKeyRevoke").finish_non_exhaustive()
    }
}

domain! {
    /// A request about an identity's factors. The order is the wire: a
    /// request is added at the end.
    FactorRequest in Factor {
        Query,
        SshKeyEnrol,
        SshKeyList,
        SshKeyRevoke,
    }
}
