//! Carrier classification and authenticated application of group ring work.

use std::sync::Arc;

use rekindle_codec::capnp_codec::direct::{DmFrame, DmTypeId, FrameBody};
use tokio::sync::{Mutex, Semaphore};

use super::{admission, frame, Called, Opened};
use crate::operations::{dm, friend::FriendHost};

/// Whether the Host applied a call signal.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Disposition {
    /// Consumed, including a judged refusal.
    Applied,
    /// Keep durable work for recovery.
    Retry,
    /// The call belongs to the shell's ad hoc call adapter.
    Unowned,
}

pub(crate) struct RingIngressQueue {
    capacity: Arc<Semaphore>,
    order: Mutex<()>,
}

impl Default for RingIngressQueue {
    fn default() -> Self {
        Self {
            capacity: Arc::new(Semaphore::new(32)),
            order: Mutex::new(()),
        }
    }
}

/// Whether an inbound datagram claims a ring transaction.
#[must_use]
pub fn recognized(datagram: &[u8]) -> bool {
    dm::unwire(datagram)
        .and_then(DmFrame::declared_ring_kind)
        .is_some()
}

pub(super) fn answer(host: &dyn FriendHost, datagram: &[u8]) -> Option<Called> {
    let bytes = dm::unwire(datagram)?;
    let kind = DmFrame::declared_ring_kind(bytes)?;
    if matches!(
        kind,
        DmTypeId::RingOffer | DmTypeId::RingCancel | DmTypeId::RingAck
    ) {
        submit(host, bytes, kind);
    }
    Some(Called::Answered(Vec::new()))
}

pub(super) fn submit(host: &dyn FriendHost, bytes: &[u8], kind: DmTypeId) {
    let received_at = host.clock().now_ms_i64();
    let dropped = |outcome: &'static str| {
        tracing::debug!(operation = ?kind, outcome, "group ring ingress dropped");
    };
    let Ok(permit) = Arc::clone(&host.stores().ring_ingress.capacity).try_acquire_owned() else {
        return dropped("ingress full");
    };
    let Ok(frame) = DmFrame::decode(bytes) else {
        return dropped("undecodable");
    };
    let FrameBody::Ratchet(body) = frame.body else {
        return dropped("not a ratchet message");
    };
    if frame.type_id != kind {
        return dropped("kind mismatch");
    }
    let owned = host.owned();
    host.scope()
        .spawn_or_drop("group ring ingress", async move {
            let _permit = permit;
            let host = owned.as_ref();
            let _ordered = host.stores().ring_ingress.order.lock().await;
            let sender = hex::encode(frame.sender);
            if !admission::friend_admitted(host, &sender, kind).await {
                tracing::debug!(operation = ?kind, outcome = "not admitted", "group ring ingress dropped");
                return;
            }
            if let Ok(opened) =
                frame::open_ratchet(host, frame.sender, sender, kind, &body, Some(received_at))
                    .await
            {
                apply(host, &opened, received_at).await;
            }
        });
}

/// Read the accepted-friend and block authority for a ring.
pub async fn admitted(host: &dyn FriendHost, peer: &str) -> bool {
    use crate::operations::friend::{is_blocked, state};
    use rekindle_types::friend::FriendshipState;
    let (Ok(store), Ok(local)) = (host.friend_store(), state::owner(host)) else {
        return false;
    };
    matches!(is_blocked(host, peer).await, Ok(false))
        && matches!(
            store.status_of(&local, peer).await,
            Ok(Some(FriendshipState::Accepted))
        )
}

pub(super) async fn apply(host: &dyn FriendHost, opened: &Opened, received_at: i64) {
    if !admitted(host, &opened.sender_hex).await
        || host.on_group_ring(opened, received_at).await != Disposition::Retry
    {
        frame::processed(host, opened);
    }
}
