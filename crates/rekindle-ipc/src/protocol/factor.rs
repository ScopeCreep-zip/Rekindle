//! Authentication factors, carried as `IpcRequest::Factor`: what opens an
//! identity besides its passphrase, an SSH key or the platform's keyring. A
//! client queries an identity's factors before it can prove anything, and
//! enrols, lists and revokes those of the unlocked identity.
//!
//! Each request is a type here, with its answer, its name, its lane and who
//! may send it stated once, beside it ([`Request`](super::Request)). What
//! opens the identity is the user's own: no agent queries, enrols or
//! revokes.

use rekindle_types::unlock::{EnrolledFactor, FactorId, Factors};

use super::request::{domain, redacted, request};

request! {
    /// `identity`'s factors besides its passphrase, and the challenge an
    /// SSH key signs to open it. Asked before any proof exists: it is what
    /// the proof is made from, so it is answered while locked.
    #[derive(Debug)]
    Query { identity: String },
    "FactorQuery", Query, Open, None => Factors
}

request! {
    /// Enrol a factor of the unlocked identity by its secret: the signature
    /// an SSH key gave the identity's challenge, or what the keyring keeps.
    /// Protected: whoever can use the factor can open the identity from then
    /// on.
    Enrol { factor: EnrolledFactor, secret: zeroize::Zeroizing<Vec<u8>> },
    "FactorEnrol", Write, Admin, None => ()
}

request! {
    /// The factors enrolled for the unlocked identity.
    #[derive(Debug)]
    List,
    "FactorList", Query, Authenticated, None => Vec<EnrolledFactor>
}

request! {
    /// Revoke a factor. Protected. The identity's keys are replaced, so no
    /// copy of its files from before opens with that factor; every other one
    /// goes on working.
    Revoke { factor: FactorId },
    "FactorRevoke", Write, Admin, None => ()
}

// Never the secret, which opens the identity as a passphrase does, and never
// which factor.
redacted!(Enrol { ; }, Revoke { ; });

domain! {
    /// A request about an identity's factors. The order is the wire: a
    /// request is added at the end.
    FactorRequest in Factor {
        Query,
        Enrol,
        List,
        Revoke,
    }
}
