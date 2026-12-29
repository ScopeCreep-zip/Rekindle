//! The selection of a direct send, a game invite or an outbox retry (plans
//! E2.3, E2.5): the person it goes to, held on `VerifiedKeyChanged` while
//! the key we verified for them changed and the change is unacknowledged.

use rekindle_idempotency::intent_gate::Selection;
use rekindle_ipc::protocol::{dm as direct, outbox, DmRequest, IpcResponse, OutboxRequest};
use rekindle_transport::operations::dm;
use rekindle_types::intent::{Notifies, Reversibility};

use super::friends::{key_change, person};
use super::unavailable;
use crate::daemon::dispatch::DaemonContext;
use crate::host::adapters::friends::HostFriends;

/// Fill `s` for something sent to the person `peer_key`: they are its
/// subject, they are told, and their unacknowledged key change holds it.
///
/// # Errors
/// The key is not hex, or the friend cannot be read.
pub(super) async fn to_person(
    ctx: &DaemonContext,
    peer_key: &str,
    s: &mut Selection,
) -> Result<(), IpcResponse> {
    s.subject = person(ctx, peer_key).await?;
    s.notifies = Notifies::Subject;
    s.escalations.extend(key_change(ctx, peer_key).await?);
    Ok(())
}

/// Fill `s` for a direct-message request. Only a send is an intent.
///
/// # Errors
/// As [`to_person`].
pub(super) async fn selection(
    ctx: &DaemonContext,
    request: &DmRequest,
    s: &mut Selection,
) -> Result<(), IpcResponse> {
    match request {
        DmRequest::Send(direct::Send { peer_key, .. }) => to_person(ctx, peer_key, s).await,
        DmRequest::Typing(_) | DmRequest::Inbox(_) | DmRequest::History(_) => Ok(()),
    }
}

/// Fill `s` for an outbox request.
///
/// # Errors
/// The send to retry cannot be read, or as [`to_person`].
pub(super) async fn outbox(
    ctx: &DaemonContext,
    request: &OutboxRequest,
    s: &mut Selection,
) -> Result<(), IpcResponse> {
    match request {
        OutboxRequest::Retry(outbox::Retry { client_id }) => {
            // A direct message's peer: the retry is reviewed as its send
            // was, escalated on their unacknowledged key change (R-4).
            let peer = if ctx.require_owner().is_ok() {
                dm::retry_peer(&HostFriends::of(ctx), client_id)
                    .await
                    .map_err(|e| unavailable("the send to retry", e))?
            } else {
                None
            };
            match peer {
                Some(peer) => to_person(ctx, &peer, s).await,
                None => Ok(()),
            }
        }
        OutboxRequest::Discard(_) => {
            s.reversibility = Reversibility::Never;
            Ok(())
        }
    }
}
