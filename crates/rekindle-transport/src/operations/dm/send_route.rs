//! Resolve and dispatch a DM datagram while preserving its retry verdict.

use rekindle_codec::capnp_codec::direct::DmTypeId;
use rekindle_records::port::PeerTarget;

use super::route;
use crate::broadcast::node::TransportNode;
use crate::liveness::resolve::Resolve;
use crate::operations::friend::{FriendError, FriendHost};

/// `datagram` over the peer's freshly fetched route.
async fn refresh_and_send(
    host: &dyn FriendHost,
    to: &str,
    datagram: &[u8],
    failed: Option<&[u8]>,
) -> Result<bool, FriendError> {
    let node = host.node()?;
    let blob = match route::cached(&node, to).filter(|blob| failed != Some(blob.as_slice())) {
        Some(current) => current,
        None => match route::fetch_from_profile(host, to).await {
            Some(fresh) if failed != Some(fresh.as_slice()) => fresh,
            _ => return Ok(false),
        },
    };
    let Some(target) = route::import(&node, to, &blob) else {
        return Ok(false);
    };
    dispatch(&node, &target, datagram).await
}

/// The peer's route re-resolved once for every send that needs it now
/// (live finding CR2): one send leads (profile read, import, send); a
/// durable kind waits up to 10 s for it and sends over the route it
/// cached; DM video and typing fail fast meanwhile, and a failed lead
/// backs the peer off for 5 s (`Liveness::resolve`). Whether it sent.
pub(super) async fn resolve_and_send(
    host: &dyn FriendHost,
    node: &TransportNode,
    to: &str,
    datagram: &[u8],
    kind: DmTypeId,
    failed: Option<&[u8]>,
) -> Result<bool, FriendError> {
    let wait = !matches!(kind, DmTypeId::DmVideoFragment | DmTypeId::Typing);
    let mut leader = Ok(false);
    match node
        .liveness()
        .resolve(to, wait, || async {
            leader = refresh_and_send(host, to, datagram, failed).await;
            leader == Ok(true)
        })
        .await
    {
        Resolve::Led(_) => leader,
        Resolve::Landed => match route::cached_route(node, to) {
            Some((blob, target)) if failed != Some(blob.as_slice()) => {
                dispatch(node, &target, datagram).await
            }
            _ => Ok(false),
        },
        Resolve::NotResolved => Ok(false),
    }
}

pub(super) async fn dispatch(
    node: &TransportNode,
    target: &PeerTarget,
    datagram: &[u8],
) -> Result<bool, FriendError> {
    match node.sender().send_direct(target, datagram.to_vec()).await {
        Ok(()) => Ok(true),
        Err(error) if error.retryable_dispatch() => Ok(false),
        Err(crate::TransportError::NotStarted) => {
            Err(FriendError::NotReady("transport not started".into()))
        }
        Err(_) => Err(FriendError::DispatchRejected),
    }
}
