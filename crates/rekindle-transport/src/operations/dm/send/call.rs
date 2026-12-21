//! A 1:1 frame by `app_call`: the cached route, then once more over the
//! route the peer's profile publishes when it differs, and how the peer
//! answered (a receipt, a refusal, retry later, or a reply frame).

use rekindle_codec::capnp_codec::direct::{DirectBody, DmFrame};

use super::super::{frame, route};
use super::framed;
use crate::operations::direct::frame::Opened;
use crate::operations::friend::{FriendError, FriendHost};

/// `app_call` `body` to `to` and open the reply: a frame from `to`, or
/// `None` for an empty reply (the call's return is the receipt).
///
/// # Errors
/// No cached route, the call failed, the peer refused it (a NAK), or the
/// reply is not a frame from `to` that opens.
pub async fn send_to_peer_call(
    host: &dyn FriendHost,
    to: &str,
    body: &DirectBody,
) -> Result<Option<Opened>, FriendError> {
    let (frame, _) = framed(host, to, body).await?;
    call_frame(host, to, &frame).await
}

/// `app_call` `frame` to `to` and open the reply ([`send_to_peer_call`]).
async fn call_frame(
    host: &dyn FriendHost,
    to: &str,
    frame: &DmFrame,
) -> Result<Option<Opened>, FriendError> {
    call_datagram(host, to, frame::wire(frame)?).await
}

/// How a peer answered an `app_call` of ours.
pub(in crate::operations::dm) enum CallAnswer {
    /// The empty return: the receipt.
    Receipt,
    /// [`NAK`](crate::operations::direct::NAK): the peer refused the frame.
    Refused,
    /// [`RETRY_LATER`](crate::operations::direct::RETRY_LATER): the peer
    /// could not judge it now (its own fault); attempted again as on a
    /// timeout, with no route refresh (review RV5 M2).
    RetryLater,
    /// A frame in reply.
    Reply(Vec<u8>),
}

/// `app_call` a datagram already wired to `to`; how they answered.
///
/// # Errors
/// No usable route, or the call failed.
pub(in crate::operations::dm) async fn call_datagram_answer(
    host: &dyn FriendHost,
    to: &str,
    datagram: Vec<u8>,
) -> Result<CallAnswer, FriendError> {
    call_datagram_with_profile(host, to, datagram, None).await
}

pub(in crate::operations::dm) async fn call_datagram_with_profile(
    host: &dyn FriendHost,
    to: &str,
    datagram: Vec<u8>,
    profile: Option<&str>,
) -> Result<CallAnswer, FriendError> {
    let node = host.node()?;
    // The blob and its import come from one lookup: a route cached between
    // two lookups would be called first and then, taken for the failed
    // one's replacement, called again at once (review finding 5).
    let reply = match route::cached_route(&node, to) {
        Some((cached, target)) => {
            match node.caller().call_direct(&target, datagram.clone()).await {
                Ok(reply) => reply,
                // The peer may have a new route since we cached theirs (a
                // restart, a silent death): call once more over the one their
                // profile holds, as a send does (`refresh_and_send`), when it
                // differs. Reading it caches it, so the captured route is
                // replaced only by the one they publish; a peer with no profile
                // we can read (a removal ack after the unfriend) keeps the
                // captured one for the next attempt (L-FR2, finding 62).
                Err(e) => call_refreshed(host, to, datagram, Some(&cached), profile)
                    .await
                    .ok_or_else(|| call_failed(&e))??,
            }
        }
        None => call_refreshed(host, to, datagram, None, profile)
            .await
            .ok_or_else(|| FriendError::NotReady("no usable route for the peer".into()))??,
    };
    Ok(answer_of(reply))
}

/// How one `app_call`'s reply answered: the classification alone, with no
/// route refresh and no resend.
pub(in crate::operations::dm) fn answer_of(reply: Vec<u8>) -> CallAnswer {
    if reply.is_empty() {
        CallAnswer::Receipt
    } else if reply == crate::operations::direct::NAK {
        CallAnswer::Refused
    } else if reply == crate::operations::direct::RETRY_LATER {
        CallAnswer::RetryLater
    } else {
        CallAnswer::Reply(reply)
    }
}

/// A failed `app_call`, named by its kind only: the transport error's
/// text carries the route id it was called on (review finding 6).
fn call_failed(error: &crate::error::TransportError) -> FriendError {
    use crate::error::TransportError;
    FriendError::Failed(
        match error {
            TransportError::Timeout { .. } => "app_call timed out",
            TransportError::RouteUnusable { .. } => "app_call: the route is unusable",
            _ => "app_call failed",
        }
        .into(),
    )
}

/// `app_call` `datagram` to `to` over the route their profile holds, when
/// it is not `stale` (the one a call just failed on); `None` when there is
/// no other route to try.
async fn call_refreshed(
    host: &dyn FriendHost,
    to: &str,
    datagram: Vec<u8>,
    stale: Option<&[u8]>,
    profile: Option<&str>,
) -> Option<Result<Vec<u8>, FriendError>> {
    tracing::debug!("app_call route read: started");
    let fetched = match profile {
        Some(profile) => route::fetch_from_profile_key(host, to, profile).await,
        None => route::fetch_from_profile(host, to).await,
    };
    let outcome = match &fetched {
        None => "none",
        Some(blob) if stale == Some(blob.as_slice()) => "unchanged",
        Some(_) => "fresh",
    };
    tracing::debug!(outcome, "app_call route read: ended");
    let blob = fetched?;
    if stale == Some(blob.as_slice()) {
        return None;
    }
    let node = host.node().ok()?;
    let (_, generation) = route::cached_at(&node, to);
    let target = route::import(&node, to, &blob)?;
    let reply = node.caller().call_direct(&target, datagram).await;
    // An answer proves the route delivers: an evicted blob the read named
    // again is re-admitted by it.
    if reply.is_ok() {
        route::answered_over(&node, to, &blob, generation);
    }
    Some(reply.map_err(|e| call_failed(&e)))
}

/// [`call_frame`] of a datagram already wired (a `friend_handshake` row's).
///
/// # Errors
/// As [`send_to_peer_call`].
async fn call_datagram(
    host: &dyn FriendHost,
    to: &str,
    datagram: Vec<u8>,
) -> Result<Option<Opened>, FriendError> {
    let reply = match call_datagram_answer(host, to, datagram).await? {
        CallAnswer::Receipt => return Ok(None),
        CallAnswer::Refused => {
            return Err(FriendError::Failed("the peer refused the app_call".into()));
        }
        CallAnswer::RetryLater => {
            return Err(FriendError::NotReady(
                "the peer asked to retry later".into(),
            ));
        }
        CallAnswer::Reply(reply) => reply,
    };
    let opened = super::super::unwire(&reply)
        .ok_or_else(|| FriendError::Failed("app_call reply is not a 1:1 frame".into()))?;
    let opened = crate::operations::direct::frame::open(host, opened)
        .await
        .map_err(|_| FriendError::Failed("app_call reply does not open".into()))?;
    if opened.sender_hex != to {
        crate::operations::direct::frame::processed(host, &opened);
        return Err(FriendError::Failed(
            "app_call reply from another peer than the one called".into(),
        ));
    }
    crate::operations::direct::frame::processed(host, &opened);
    Ok(Some(opened))
}

#[cfg(test)]
#[path = "call_tests.rs"]
mod tests;
