//! Plan E3.2 join step 5: a refused join answers the Host call with the
//! inviter's typed reason, never a bare 500.

use rekindle_types::join_refusal::JoinRefusal;

use super::not_joined;
use crate::host::adapters::governance::JoinFailure;

/// A used-up single-use invite is 409 `INVITE_USED_UP` with its message
/// and remediation; an untyped failure stays a 500.
#[test]
fn a_refused_join_returns_its_typed_reason() {
    let refused = not_joined(JoinFailure::Refused(JoinRefusal::InviteUsedUp));
    assert_eq!(refused.code, 409);
    assert_eq!(refused.message, "This invite has already been used.");
    assert_eq!(
        refused.remediation.as_deref(),
        Some(JoinRefusal::InviteUsedUp.remediation())
    );
    assert_eq!(not_joined(JoinFailure::Failed("x".into())).code, 500);
}
