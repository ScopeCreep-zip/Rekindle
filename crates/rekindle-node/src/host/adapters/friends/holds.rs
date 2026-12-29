//! The holds the Host raises on a friend's behalf: what a peer asked of us
//! that the user must review before it happens (a session reset, a session
//! begun again, a rotated identity), and letting one go when it was answered
//! another way.

use rekindle_ipc::protocol::{friend, FriendRequest, IpcRequest};
use rekindle_transport::operations::friend::{BackendHold, FriendError};
use rekindle_types::intent::IntentKind;

use super::HostFriends;
use crate::daemon::dispatch::DaemonContext;
use crate::host::backend_hold::HoldRefused;

/// Hold `held` for the user's review.
///
/// # Errors
/// The identity is locked, the request could not be selected, or the gate
/// refused it.
pub(super) async fn raise(host: &HostFriends, held: BackendHold) -> Result<(), FriendError> {
    let (action, cancel, kind) = match held {
        BackendHold::SessionReset { peer } => (
            IpcRequest::from(friend::ResetAccept {
                public_key: peer.clone(),
            }),
            Some(IpcRequest::from(friend::ResetDecline { public_key: peer })),
            IntentKind::AcceptSessionReset,
        ),
        // Nothing was asked of the friend: Cancel only drops the hold
        // (ruling Q1).
        BackendHold::SessionReinitiate { peer } => (
            IpcRequest::from(friend::Reinitiate { public_key: peer }),
            None,
            IntentKind::ReinitiateSession,
        ),
        // The review is on the friend as we know them and the new key
        // it names; the commit acts on that key only (owner ruling R1,
        // finding 79 review M2).
        BackendHold::IdentityRotation { peer, new_identity } => {
            tracing::debug!(peer = %peer, new_identity = %new_identity, "identity rotation held");
            (
                IpcRequest::from(friend::RotationAccept {
                    public_key: peer.clone(),
                    new_key: new_identity.clone(),
                }),
                Some(IpcRequest::from(friend::RotationDecline {
                    public_key: peer,
                    new_key: new_identity,
                })),
                IntentKind::AcceptIdentityRotation,
            )
        }
    };
    crate::host::backend_hold::raise(&host.ctx, action, cancel, kind, same)
        .await
        .map(|_| ())
        .map_err(|refused| match refused {
            HoldRefused::Locked => FriendError::Locked,
            HoldRefused::Select(why) => FriendError::Failed(why),
            HoldRefused::Gate(why) => FriendError::Conflict(why),
        })
}

/// Drop the hold on `peer`'s reset request: a direct `SessionResetAccept` or
/// `SessionResetDecline` answered it, so the held review would act on a
/// request that is gone (plan audit D-4).
pub(crate) fn release_reset(ctx: &DaemonContext, peer: &str) {
    let Ok(identity) = ctx.require_owner() else {
        return;
    };
    let action = IpcRequest::from(friend::ResetAccept {
        public_key: peer.to_string(),
    });
    ctx.intents.retain_held(|held_by, held_action| {
        !(held_by.conn.is_none() && held_by.identity == identity && same(held_action, &action))
    });
}

/// Whether `a` and `b` are the same hold: the same kind for the same friend.
fn same(a: &IpcRequest, b: &IpcRequest) -> bool {
    match (a, b) {
        (
            IpcRequest::Friend(FriendRequest::ResetAccept(friend::ResetAccept { public_key: x })),
            IpcRequest::Friend(FriendRequest::ResetAccept(friend::ResetAccept { public_key: y })),
        )
        | (
            IpcRequest::Friend(FriendRequest::RotationAccept(friend::RotationAccept {
                public_key: x,
                ..
            })),
            IpcRequest::Friend(FriendRequest::RotationAccept(friend::RotationAccept {
                public_key: y,
                ..
            })),
        )
        | (
            IpcRequest::Friend(FriendRequest::Reinitiate(friend::Reinitiate { public_key: x })),
            IpcRequest::Friend(FriendRequest::Reinitiate(friend::Reinitiate { public_key: y })),
        ) => x == y,
        _ => false,
    }
}
