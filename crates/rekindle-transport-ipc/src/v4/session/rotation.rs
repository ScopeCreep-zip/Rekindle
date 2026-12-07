//! A session's key generations: the key agreement of a rotation.
//!
//! A rotation is an ephemeral X25519 exchange inside the session. The
//! initiator sends its public key (ROTATE_INIT), the responder answers
//! with its own (ROTATE_COMMIT), and both derive the next epoch's secret
//! from the agreed value and the current epoch's secret
//! (`EpochSecret::rotated`). Deriving the next keys therefore takes the
//! current secret and one of the two ephemeral private keys, which exist
//! only for the exchange: an attacker holding a past epoch's keys and a
//! record of the traffic does not hold the next epoch's.

use aws_lc_rs::agreement::{agree_ephemeral, EphemeralPrivateKey, UnparsedPublicKey, X25519};

use crate::v4::audit::chain::{AuditKey, Rekey};
use crate::v4::codec::channel::rotate::RotationShare;
use crate::v4::crypto::keys::{DerivedKeys, DirectionKeys, EpochSecret};

#[derive(Debug)]
pub enum RotationError {
    /// A rotation this side initiated still awaits its COMMIT.
    RotationInProgress,
    /// A COMMIT names no rotation this side initiated.
    RotationIdMismatch,
    /// A share names a generation other than the one after the current.
    GenerationMismatch { expected: u64, received: u64 },
    /// The rotation's ephemeral key could not be generated.
    Keygen,
    /// The peer's public key is not one X25519 agrees with.
    PeerKeyInvalid,
    /// The session is not established (it is closing), so no rotation
    /// starts.
    SessionNotEstablished,
    /// The peer did not answer our ROTATE_INIT with its ROTATE_COMMIT in
    /// time; the session ends.
    CommitTimeout,
}

impl std::fmt::Display for RotationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::RotationInProgress => f.write_str("a key rotation is already in progress"),
            Self::RotationIdMismatch => f.write_str("the commit names no rotation in progress"),
            Self::GenerationMismatch { expected, received } => {
                write!(f, "the share names key generation {received}, not {expected}")
            }
            Self::Keygen => f.write_str("the rotation's ephemeral key could not be generated"),
            Self::PeerKeyInvalid => f.write_str("the peer's rotation key is invalid"),
            Self::SessionNotEstablished => f.write_str("the session is not established"),
            Self::CommitTimeout => f.write_str("the peer did not commit the rotation in time"),
        }
    }
}

impl std::error::Error for RotationError {}

/// A rotation this side initiated, awaiting the peer's share.
struct Pending {
    share: RotationShare,
    private: EphemeralPrivateKey,
}

/// The key generation a completed rotation produced.
pub struct Generation {
    pub keys: DerivedKeys,
    rotation_id: uuid::Uuid,
    /// Which generation this is: one for the first rotation's.
    number: u64,
}

impl Generation {
    /// What re-anchors the audit chain of the direction `keys` are of.
    #[must_use]
    pub fn rekey(&self, keys: &DirectionKeys) -> Rekey {
        Rekey { audit_key: AuditKey::new(&keys.audit), rotation_id: self.rotation_id, generation: self.number }
    }
}

/// A session's current key generation, and the rotation to the next.
pub struct RotationCoordinator {
    secret: EpochSecret,
    generation: u64,
    pending: Option<Pending>,
}

fn ephemeral() -> Result<(EphemeralPrivateKey, [u8; 32]), RotationError> {
    let private = EphemeralPrivateKey::generate(&X25519, &aws_lc_rs::rand::SystemRandom::new()).map_err(|_| RotationError::Keygen)?;
    let public = private.compute_public_key().map_err(|_| RotationError::Keygen)?;
    let public = <[u8; 32]>::try_from(public.as_ref()).map_err(|_| RotationError::Keygen)?;
    Ok((private, public))
}

impl RotationCoordinator {
    /// A session at its first generation, whose keys derive from `secret`.
    #[must_use]
    pub fn new(secret: EpochSecret) -> Self {
        Self { secret, generation: 0, pending: None }
    }

    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Whether a rotation this side initiated awaits its COMMIT.
    #[must_use]
    pub fn is_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// Initiate a rotation: this side's share, for ROTATE_INIT.
    ///
    /// # Errors
    ///
    /// `RotationInProgress`; `Keygen`.
    pub fn initiate(&mut self) -> Result<RotationShare, RotationError> {
        if self.pending.is_some() {
            return Err(RotationError::RotationInProgress);
        }
        let (private, public) = ephemeral()?;
        let share = RotationShare { rotation_id: uuid::Uuid::now_v7(), generation: self.generation + 1, public };
        self.pending = Some(Pending { share, private });
        Ok(share)
    }

    /// Withdraw the rotation this side initiated: the generation is
    /// unchanged.
    pub fn withdraw(&mut self) {
        self.pending = None;
    }

    /// Responder: take the initiator's share; this side's share, for
    /// ROTATE_COMMIT, and the generation both now hold.
    ///
    /// # Errors
    ///
    /// `GenerationMismatch`, `Keygen`, `PeerKeyInvalid`; the generation is
    /// unchanged.
    pub fn respond(&mut self, init: &RotationShare) -> Result<(RotationShare, Generation), RotationError> {
        self.expect_next(init)?;
        let (private, public) = ephemeral()?;
        let commit = RotationShare { rotation_id: init.rotation_id, generation: init.generation, public };
        let generation = self.advance(private, init, &commit, &init.public)?;
        Ok((commit, generation))
    }

    /// Initiator: take the responder's share; the generation both now
    /// hold.
    ///
    /// # Errors
    ///
    /// `RotationIdMismatch` for a share of no rotation of ours (ours stays
    /// pending); `GenerationMismatch`, `PeerKeyInvalid`.
    pub fn complete(&mut self, commit: &RotationShare) -> Result<Generation, RotationError> {
        let pending = self.pending.take_if(|pending| pending.share.rotation_id == commit.rotation_id)
            .ok_or(RotationError::RotationIdMismatch)?;
        self.expect_next(commit)?;
        self.advance(pending.private, &pending.share, commit, &commit.public)
    }

    fn expect_next(&self, share: &RotationShare) -> Result<(), RotationError> {
        let expected = self.generation + 1;
        if share.generation == expected {
            Ok(())
        } else {
            Err(RotationError::GenerationMismatch { expected, received: share.generation })
        }
    }

    /// Agree with the peer's key and move to the next generation, bound to
    /// both shares.
    fn advance(
        &mut self,
        private: EphemeralPrivateKey,
        init: &RotationShare,
        commit: &RotationShare,
        peer_public: &[u8; 32],
    ) -> Result<Generation, RotationError> {
        let mut context = [0u8; 16 + 8 + 32 + 32];
        context[..16].copy_from_slice(init.rotation_id.as_bytes());
        context[16..24].copy_from_slice(&init.generation.to_be_bytes());
        context[24..56].copy_from_slice(&init.public);
        context[56..].copy_from_slice(&commit.public);

        let next = agree_ephemeral(
            private,
            UnparsedPublicKey::new(&X25519, peer_public),
            RotationError::PeerKeyInvalid,
            |agreed| Ok(self.secret.rotated(agreed, &context)),
        )?;
        self.secret = next;
        self.generation = init.generation;
        tracing::debug!(generation = self.generation, rotation_id = %init.rotation_id, "key generation advanced");
        Ok(Generation { keys: DerivedKeys::derive(&self.secret), rotation_id: init.rotation_id, number: self.generation })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair() -> (RotationCoordinator, RotationCoordinator) {
        (RotationCoordinator::new(EpochSecret::new([7; 32])), RotationCoordinator::new(EpochSecret::new([7; 32])))
    }

    #[test]
    fn both_ends_reach_the_same_next_generation() {
        let (mut initiator, mut responder) = pair();
        let init = initiator.initiate().unwrap();
        let (commit, theirs) = responder.respond(&init).unwrap();
        let ours = initiator.complete(&commit).unwrap();
        assert_eq!(ours.keys.envelope_d2l, theirs.keys.envelope_d2l);
        assert_eq!(ours.keys.audit_l2d, theirs.keys.audit_l2d);
        assert_ne!(ours.keys.envelope_d2l, DerivedKeys::derive(&EpochSecret::new([7; 32])).envelope_d2l);
        assert_eq!((initiator.generation(), responder.generation()), (1, 1));
        assert!(!initiator.is_pending());
    }

    #[test]
    fn the_next_generation_depends_on_the_current_secret() {
        let mut initiator = RotationCoordinator::new(EpochSecret::new([7; 32]));
        let mut responder = RotationCoordinator::new(EpochSecret::new([8; 32]));
        let init = initiator.initiate().unwrap();
        let (commit, theirs) = responder.respond(&init).unwrap();
        let ours = initiator.complete(&commit).unwrap();
        assert_ne!(ours.keys.envelope_d2l, theirs.keys.envelope_d2l);
    }

    #[test]
    fn a_second_rotation_is_refused_while_one_is_pending_and_allowed_after() {
        let (mut initiator, mut responder) = pair();
        let init = initiator.initiate().unwrap();
        assert!(matches!(initiator.initiate(), Err(RotationError::RotationInProgress)));
        let (commit, _) = responder.respond(&init).unwrap();
        initiator.complete(&commit).unwrap();
        assert_eq!(initiator.initiate().unwrap().generation, 2);
    }

    #[test]
    fn a_commit_of_another_rotation_leaves_ours_pending() {
        let (mut initiator, mut responder) = pair();
        let init = initiator.initiate().unwrap();
        let (commit, _) = responder.respond(&init).unwrap();
        let other = RotationShare { rotation_id: uuid::Uuid::from_u128(1), ..commit };
        assert!(matches!(initiator.complete(&other), Err(RotationError::RotationIdMismatch)));
        assert!(initiator.is_pending());
        initiator.complete(&commit).unwrap();
    }

    #[test]
    fn a_share_of_another_generation_is_refused() {
        let (mut initiator, mut responder) = pair();
        let init = initiator.initiate().unwrap();
        let stale = RotationShare { generation: 5, ..init };
        assert!(matches!(responder.respond(&stale), Err(RotationError::GenerationMismatch { expected: 1, received: 5 })));
        assert_eq!(responder.generation(), 0);
    }
}
