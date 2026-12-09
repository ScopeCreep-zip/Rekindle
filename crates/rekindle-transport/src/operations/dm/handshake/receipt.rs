//! A coalesced DM receipt is a pairwise control row. The outbox retries
//! a failed route attempt and brings it forward with the peer's other
//! waiting rows when a route becomes usable.

use rekindle_codec::capnp_codec::direct::{DirectBody, DmTypeId};
use rekindle_utils::log_scrub::scrub;

use super::super::{ack, receipts};
use super::{client_id, commit, encode, send, Attempt, Framed};
use crate::operations::friend::{FriendError, FriendHost};

pub(in crate::operations::dm) async fn enqueue(host: &dyn FriendHost, to: &str, body: &DirectBody) {
    let kind = body.type_id();
    let id = client_id(host, kind);
    let queued = async {
        let payload = encode(&Framed::Receipt {
            type_id: kind.as_u16(),
            body: body.encode()?,
        })?;
        commit(host, to, id.clone(), payload).await
    };
    if queued.await.is_err() {
        tracing::warn!(peer = %scrub(to), receipt_id = %id, ?kind, "DM receipt could not be queued");
    }
}

pub(super) async fn attempt(
    host: &dyn FriendHost,
    to: &str,
    id: &str,
    type_id: u16,
    body: &[u8],
) -> Attempt {
    let Some(kind @ (DmTypeId::DmAck | DmTypeId::ReadUpTo)) = DmTypeId::from_u16(type_id) else {
        return Attempt::Superseded("invalid DM receipt kind".into());
    };
    let Ok(body) = DirectBody::decode(kind, body) else {
        return Attempt::Superseded("invalid DM receipt payload".into());
    };

    let allowed = match kind {
        DmTypeId::ReadUpTo => receipts::may_send(host, to).await,
        _ => ack::accepted(host, to),
    };
    if !allowed {
        return Attempt::Superseded("DM receipt no longer permitted".into());
    }
    let peer = scrub(to);
    if host.invisible() {
        tracing::info!(%peer, receipt_id = %id, ?kind, "DM receipt held while Invisible");
        return Attempt::Deferred;
    }

    match send::send_once(host, to, &body).await {
        Ok(true) => Attempt::Sent,
        Ok(false) => {
            tracing::info!(%peer, receipt_id = %id, ?kind, "DM receipt deferred: no usable route");
            Attempt::Deferred
        }
        Err(FriendError::Locked | FriendError::NotReady(_) | FriendError::Conflict(_)) => {
            tracing::info!(%peer, receipt_id = %id, ?kind, "DM receipt deferred: session or transport unavailable");
            Attempt::Deferred
        }
        Err(FriendError::DispatchRejected) => {
            tracing::warn!(%peer, ?kind, "DM receipt dispatch rejected");
            Attempt::Superseded("DM receipt dispatch rejected".into())
        }
        Err(FriendError::Invalid(_)) => {
            tracing::warn!(%peer, receipt_id = %id, ?kind, "invalid DM receipt");
            Attempt::Superseded("invalid DM receipt".into())
        }
        Err(_) => {
            tracing::warn!(%peer, receipt_id = %id, ?kind, "DM receipt attempt failed");
            Attempt::Deferred
        }
    }
}
