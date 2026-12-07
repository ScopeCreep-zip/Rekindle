//! TrustState — the four-state machine over a peer's identity trust.
//!
//! Effective state is recomputed mechanically from evidence on every
//! evidence change. No API exists to set state directly. The transition
//! table is exhaustive — any transition not listed is a defect.

/// The state of a peer's identity from our perspective.
///
/// Ordered by severity: `Pinned` < `PinViolation` < `Verified` <
/// `VerificationViolation`. The `PartialOrd` is for the UI severity
/// ordering, not for state transitions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum TrustState {
    /// First contact, or user acknowledged an identity change.
    Pinned,
    /// Identity changed since it was pinned. User must acknowledge.
    PinViolation,
    /// Interactive verification completed. Highest trust.
    Verified,
    /// Identity changed AFTER verification. Serious warning.
    /// The `PreviouslyVerified` latch prevents downgrade to `PinViolation`.
    VerificationViolation,
}

/// Events that trigger trust state transitions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrustEvent {
    /// First observation of a root (or re-observation after acknowledgement).
    RootObserved,
    /// Root changed without a valid rotation proof.
    UnexplainedRootChange,
    /// Valid rotation proof chain observed.
    RotationProofVerified,
    /// Interactive verification succeeded (safety number comparison, QR scan).
    VerificationSucceeded,
    /// User acknowledges a new root after PinViolation.
    UserAcknowledged,
    /// User withdraws verification (re-pins current root without full verify).
    VerificationWithdrawn,
    /// Verified `RevocationCertificate` received.
    RevocationReceived,
    /// Verified `DeathNotice` received.
    DeathReceived,
}

/// Compute the next state given current state, the latch, and an event.
///
/// Returns `(new_state, new_latch)`. The latch is `true` if it was
/// already set OR if this transition sets it. Only a withdrawal of
/// verification clears it.
///
/// Each outcome is one arm, and the events and states that lead to it
/// are that arm's patterns: two arms never state the same outcome.
pub fn transition(
    current: TrustState,
    previously_verified: bool,
    event: TrustEvent,
) -> (TrustState, bool) {
    match (current, event) {
        // Pinned, the latch as it was: first contact, and a violation of
        // either kind the user acknowledges without verifying again.
        (_, TrustEvent::RootObserved)
        | (TrustState::PinViolation | TrustState::VerificationViolation, TrustEvent::UserAcknowledged) => {
            (TrustState::Pinned, previously_verified)
        }

        // A violation, at the level the latch says: a root changed with
        // no rotation proof, a revocation, or a death. A death is
        // terminal; `TrustState` models no dead state because the caller
        // removes the record, and the violation is its signal to.
        (
            _,
            TrustEvent::UnexplainedRootChange | TrustEvent::RevocationReceived | TrustEvent::DeathReceived,
        ) => {
            if previously_verified {
                (TrustState::VerificationViolation, true)
            } else {
                (TrustState::PinViolation, false)
            }
        }

        // Verified: the latch is SET.
        (_, TrustEvent::VerificationSucceeded) => (TrustState::Verified, true),

        // Pinned, the latch CLEARED. Per matrix-rust-sdk:
        // withdraw_verification() calls pin() first, then clears the
        // latch. The user is saying "I no longer hold this peer to the
        // verified standard." Future violations are pin-level.
        (TrustState::VerificationViolation | TrustState::Verified, TrustEvent::VerificationWithdrawn) => {
            (TrustState::Pinned, false)
        }

        // Nothing changes: a valid rotation (the head advances and the
        // grace window opens, in the record; Pinned remains Pinned,
        // Verified remains Verified), and an acknowledgement or a
        // withdrawal in a state that has nothing to acknowledge or
        // withdraw.
        (
            state,
            TrustEvent::RotationProofVerified | TrustEvent::UserAcknowledged | TrustEvent::VerificationWithdrawn,
        ) => (state, previously_verified),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_contact_pinned() {
        let (state, latch) = transition(TrustState::Pinned, false, TrustEvent::RootObserved);
        assert_eq!(state, TrustState::Pinned);
        assert!(!latch);
    }

    #[test]
    fn unexplained_change_without_latch_is_pin_violation() {
        let (state, latch) = transition(TrustState::Pinned, false, TrustEvent::UnexplainedRootChange);
        assert_eq!(state, TrustState::PinViolation);
        assert!(!latch);
    }

    #[test]
    fn unexplained_change_with_latch_is_verification_violation() {
        let (state, latch) = transition(TrustState::Pinned, true, TrustEvent::UnexplainedRootChange);
        assert_eq!(state, TrustState::VerificationViolation);
        assert!(latch);
    }

    #[test]
    fn verification_sets_latch() {
        let (state, latch) = transition(TrustState::Pinned, false, TrustEvent::VerificationSucceeded);
        assert_eq!(state, TrustState::Verified);
        assert!(latch, "latch must be set on verification");
    }

    #[test]
    fn rotation_preserves_state() {
        let (state, _) = transition(TrustState::Verified, true, TrustEvent::RotationProofVerified);
        assert_eq!(state, TrustState::Verified);

        let (state, _) = transition(TrustState::Pinned, false, TrustEvent::RotationProofVerified);
        assert_eq!(state, TrustState::Pinned);
    }

    #[test]
    fn acknowledge_pin_violation() {
        let (state, _) = transition(TrustState::PinViolation, false, TrustEvent::UserAcknowledged);
        assert_eq!(state, TrustState::Pinned);
    }

    #[test]
    fn withdraw_verification_clears_latch() {
        // Per matrix-rust-sdk: withdraw_verification() clears the latch.
        // The user is saying "I no longer hold this peer to the verified standard."
        // Future unexplained changes produce PinViolation, not VerificationViolation.
        let (state, latch) = transition(TrustState::Verified, true, TrustEvent::VerificationWithdrawn);
        assert_eq!(state, TrustState::Pinned);
        assert!(!latch, "latch must be cleared on withdrawal");
    }

    #[test]
    fn withdraw_from_violation_clears_latch() {
        let (state, latch) = transition(TrustState::VerificationViolation, true, TrustEvent::VerificationWithdrawn);
        assert_eq!(state, TrustState::Pinned);
        assert!(!latch, "latch must be cleared on withdrawal from violation");
    }

    #[test]
    fn latch_never_clears_through_rotation() {
        let (_, latch) = transition(TrustState::Verified, true, TrustEvent::RotationProofVerified);
        assert!(latch);
        let (_, latch) = transition(TrustState::Pinned, true, TrustEvent::RotationProofVerified);
        assert!(latch);
    }

    #[test]
    fn latch_never_clears_through_acknowledgement() {
        let (_, latch) = transition(TrustState::PinViolation, true, TrustEvent::UserAcknowledged);
        assert!(latch);
    }

    #[test]
    fn revocation_with_latch_is_verification_violation() {
        let (state, latch) = transition(TrustState::Verified, true, TrustEvent::RevocationReceived);
        assert_eq!(state, TrustState::VerificationViolation);
        assert!(latch);
    }

    #[test]
    fn revocation_without_latch_is_pin_violation() {
        let (state, latch) = transition(TrustState::Pinned, false, TrustEvent::RevocationReceived);
        assert_eq!(state, TrustState::PinViolation);
        assert!(!latch);
    }

    #[test]
    fn death_with_latch_is_verification_violation() {
        let (state, latch) = transition(TrustState::Verified, true, TrustEvent::DeathReceived);
        assert_eq!(state, TrustState::VerificationViolation);
        assert!(latch);
    }

    #[test]
    fn full_lifecycle_latch_persistence() {
        // Originate → verify → rotate → rotate → unexplained change → acknowledge
        // Latch must persist through all transitions.
        let (state, latch) = transition(TrustState::Pinned, false, TrustEvent::RootObserved);
        assert_eq!(state, TrustState::Pinned);
        assert!(!latch);

        let (state, latch) = transition(state, latch, TrustEvent::VerificationSucceeded);
        assert_eq!(state, TrustState::Verified);
        assert!(latch);

        let (state, latch) = transition(state, latch, TrustEvent::RotationProofVerified);
        assert_eq!(state, TrustState::Verified);
        assert!(latch);

        let (state, latch) = transition(state, latch, TrustEvent::RotationProofVerified);
        assert_eq!(state, TrustState::Verified);
        assert!(latch);

        let (state, latch) = transition(state, latch, TrustEvent::UnexplainedRootChange);
        assert_eq!(state, TrustState::VerificationViolation);
        assert!(latch);

        let (state, latch) = transition(state, latch, TrustEvent::UserAcknowledged);
        assert_eq!(state, TrustState::Pinned);
        assert!(latch, "latch must survive acknowledge after violation");
    }
}
