//! Sending one 1:1 frame: the cached route, an inline route refresh from
//! the peer's profile and a status probe (§13.5). Nothing here queues: a
//! send that must arrive is an outbox row (plan E2.5, D22: `dm::outbox`,
//! `dm::handshake`), and a send that finds no route fails visibly. Every send goes through the node's ports; the
//! bytes are [`frame::wire`]. The Strand Relay fallback (§13.3) returns at
//! E5.5, whose pool entries name the relay's identity: a relay frame is
//! addressed and signed to it, and a bare route blob names no one.
//!
//! A `friend_handshake` row keeps its frame as [`Framed`]: a ratchet or
//! PreKeyInit frame's wire bytes exactly as encrypted and recorded (sent
//! again byte-identical: the ratchet state was committed before the first
//! attempt, and the receiver drops a used `(dh, n)`), and a sealed frame's
//! body and nonce, re-sealed with a fresh `sent_at` per attempt (the replay
//! guard drops a copy that already arrived).

use rekindle_codec::capnp_codec::direct::{
    Carrier, ContentHint, DirectBody, DmFrame, DmTypeId, FrameBody,
};
use serde::{Deserialize, Serialize};

use super::frame::{self, Nonce};
use super::route;
use crate::broadcast::node::TransportNode;
use crate::liveness::resolve::Resolve;
use crate::operations::direct::frame::Opened;
use crate::operations::friend::{FriendError, FriendHost};

/// A frame as a `friend_handshake` row stores it (JSON).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Framed {
    /// A ratchet or PreKeyInit frame's datagram, sent again as it is.
    Wire {
        #[serde(with = "rekindle_types::base64_bytes")]
        datagram: Vec<u8>,
    },
    /// A sealed kind's body, re-sealed per attempt under its nonce.
    Sealed {
        type_id: u16,
        #[serde(with = "rekindle_types::base64_bytes")]
        body: Vec<u8>,
        nonce: Nonce,
    },
    /// A first contact waiting for the peer's prekey record (live finding
    /// L-FR3): the PreKeyInit is opened at an attempt from the bundle read
    /// then, and committed as its own receipted row.
    FirstContact { first_type_id: u16 },
    /// An invite's redemption (plan E2.5, D17): the sealed `FriendRequest`
    /// frame, written into the invite's request inbox as its one-time
    /// writer (`friend::inbox`). The writer's secret is stored in the row
    /// only because the row is in the identity's SQLCipher database (ruling
    /// R2) and is deleted when the row settles.
    Inbox {
        record_key: String,
        writer: String,
        #[serde(with = "rekindle_types::base64_bytes")]
        frame: Vec<u8>,
    },
    /// A first contact to a requester who named a reply inbox (plan RV2):
    /// the PreKeyInit's datagram, sent by `app_call` and written into the
    /// inbox as its one-time `writer`, the same bytes both ways; the row
    /// settles on the first to land (`first_contact_durable`). The writer is
    /// in the row as [`Self::Inbox`]'s is (ruling R2).
    FirstContactDurable {
        #[serde(with = "rekindle_types::base64_bytes")]
        datagram: Vec<u8>,
        record_key: String,
        writer: String,
    },
    /// A group member's first contact to a member who is not our friend
    /// (plan decision 67 item 3): the PreKeyInit's datagram, sent by
    /// `app_call` and written to our row of the group's rendezvous record,
    /// the same bytes both ways (`group_first_contact`). Our row's writer
    /// stays in `group_dm_rendezvous`, never in the outbox row.
    GroupFirstContact {
        #[serde(with = "rekindle_types::base64_bytes")]
        datagram: Vec<u8>,
        group_id: String,
    },
    /// A group control frame to a member whose session cannot be opened
    /// yet (their prekey record not readable; plan E2.6, finding GA1): its
    /// body, framed at an attempt once the session opens and committed
    /// then as its own row (`handshake::enqueue_when_ready`).
    Pending {
        type_id: u16,
        #[serde(with = "rekindle_types::base64_bytes")]
        body: Vec<u8>,
    },
    /// A DM receipt's body, framed when the outbox attempts it.
    Receipt {
        type_id: u16,
        #[serde(with = "rekindle_types::base64_bytes")]
        body: Vec<u8>,
    },
    /// A local departure's body and the recipient's signed profile,
    /// retained after we discard the roster.
    Departure {
        type_id: u16,
        #[serde(with = "rekindle_types::base64_bytes")]
        body: Vec<u8>,
        profile_record_key: String,
        retried: bool,
    },
    /// The same departure after framing. Retries reuse the ciphertext
    /// and resolve the route from the saved profile.
    DepartureWire {
        #[serde(with = "rekindle_types::base64_bytes")]
        datagram: Vec<u8>,
        #[serde(with = "rekindle_types::base64_bytes")]
        body: Vec<u8>,
        profile_record_key: String,
        retried: bool,
    },
}

/// The D24 content hint of a kind: a text message may be resent from the
/// send log (E2.5), typing is implicit (its loss shows nothing), and the
/// rest are the default.
#[must_use]
pub fn hint_for(type_id: DmTypeId) -> ContentHint {
    match type_id {
        DmTypeId::DmText => ContentHint::Resendable,
        DmTypeId::Typing => ContentHint::Implicit,
        _ => ContentHint::Default,
    }
}

/// `datagram` over the peer's freshly fetched route.
async fn refresh_and_send(
    host: &dyn FriendHost,
    to: &str,
    datagram: &[u8],
    failed: Option<&[u8]>,
) -> bool {
    let Ok(node) = host.node() else {
        return false;
    };
    let blob = match route::cached(&node, to).filter(|blob| failed != Some(blob.as_slice())) {
        Some(current) => current,
        None => match route::fetch_from_profile(host, to).await {
            Some(fresh) if failed != Some(fresh.as_slice()) => fresh,
            _ => return false,
        },
    };
    let Some(target) = route::import(&node, to, &blob) else {
        return false;
    };
    node.sender()
        .send_direct(&target, datagram.to_vec())
        .await
        .is_ok()
}

/// The peer's route re-resolved once for every send that needs it now
/// (live finding CR2): one send leads (profile read, import, send); a
/// durable kind waits up to 10 s for it and sends over the route it
/// cached; DM video and typing fail fast meanwhile, and a failed lead
/// backs the peer off for 5 s (`Liveness::resolve`). Whether it sent.
async fn resolve_and_send(
    host: &dyn FriendHost,
    node: &TransportNode,
    to: &str,
    datagram: &[u8],
    kind: DmTypeId,
    failed: Option<&[u8]>,
) -> bool {
    let wait = !matches!(kind, DmTypeId::DmVideoFragment | DmTypeId::Typing);
    match node
        .liveness()
        .resolve(to, wait, || refresh_and_send(host, to, datagram, failed))
        .await
    {
        Resolve::Led(sent) => sent,
        Resolve::Landed => match route::cached_route(node, to) {
            Some((blob, target)) if failed != Some(blob.as_slice()) => node
                .sender()
                .send_direct(&target, datagram.to_vec())
                .await
                .is_ok(),
            _ => false,
        },
        Resolve::NotResolved => false,
    }
}

/// Ask friends in the background whether any holds a fresh status and
/// route for `to` (architecture §13.5); a late answer refreshes the cache
/// for the next send.
fn probe_in_background(host: &dyn FriendHost, to: &str) {
    let owned = host.owned();
    let target = to.to_string();
    host.scope()
        .spawn_or_drop("relay status probe", async move {
            crate::operations::relay::probe_friends_for_status(owned.as_ref(), &target).await;
        });
}

/// The wired `app_call` reply carrying `body` to `to`, framed as any send
/// of its kind (the verification gate, the kind's carrier and hint).
///
/// # Errors
/// The frame could not be built.
pub async fn reply_frame(
    host: &dyn FriendHost,
    to: &str,
    body: &DirectBody,
) -> Result<Vec<u8>, FriendError> {
    let (frame, _) = framed(host, to, body).await?;
    frame::wire(&frame)
}

/// The frame to `to` for `body`, and how an outbox row keeps it.
pub(crate) async fn framed(
    host: &dyn FriendHost,
    to: &str,
    body: &DirectBody,
) -> Result<(DmFrame, Framed), FriendError> {
    let type_id = body.type_id();
    if !crate::operations::friend::verification::is_protective(type_id) {
        crate::operations::friend::verification::require_acknowledged(host, to).await?;
    }
    if type_id.carrier() == Carrier::Sealed {
        let mut nonce = Nonce::default();
        host.rng().fill(&mut nonce);
        let frame = frame::sealed_frame(host, to, body, nonce)?;
        let queued = Framed::Sealed {
            type_id: type_id.as_u16(),
            body: body.encode()?,
            nonce,
        };
        return Ok((frame, queued));
    }
    let frame = frame::frame(host, to, body, hint_for(type_id)).await?;
    let queued = Framed::Wire {
        datagram: frame::wire(&frame)?,
    };
    Ok((frame, queued))
}

/// Send `body` to `to` once, as its kind travels: the cached route, then
/// the one their profile publishes, re-resolved inline (every kind: an
/// ephemeral one, typing, a call signal or DM video, is never queued, since
/// minutes late it is worse than none, but a profile read is not minutes).
///
/// # Errors
/// The frame could not be sealed (no session for a ratchet kind), it is
/// over Veilid's message cap (plan C7.25), or no usable route took it
/// (`NotReady`; what must arrive is an outbox row). Typing alone is
/// dropped with no error: its loss shows nothing (D24 `Implicit`).
pub async fn send_to_peer(
    host: &dyn FriendHost,
    to: &str,
    body: &DirectBody,
) -> Result<(), FriendError> {
    let (frame, _) = framed(host, to, body).await?;
    deliver(host, to, &frame).await
}

/// Send a frame built elsewhere (a resend a retry request asked for) to
/// `to` once, like [`send_to_peer`].
///
/// # Errors
/// The frame is over Veilid's message cap, or no usable route took it.
pub async fn send_frame(
    host: &dyn FriendHost,
    to: &str,
    frame: &DmFrame,
) -> Result<(), FriendError> {
    deliver(host, to, frame).await
}

/// One send of `frame`: the cached route, then the route re-resolved from
/// the peer's profile on a cache miss or retryable dispatch failure,
/// with a status probe when none was cached
/// and the kind is not ephemeral. Whether it left this device.
///
/// # Errors
/// The frame is over Veilid's message cap, or the node is not up.
pub(crate) async fn route_send(
    host: &dyn FriendHost,
    to: &str,
    frame: &DmFrame,
) -> Result<bool, FriendError> {
    route_send_datagram(host, to, &frame::wire(frame)?, frame.type_id).await
}

/// [`route_send`] of a datagram already wired (a `friend_handshake` row's).
///
/// # Errors
/// The node is not up.
pub(super) async fn route_send_datagram(
    host: &dyn FriendHost,
    to: &str,
    datagram: &[u8],
    kind: DmTypeId,
) -> Result<bool, FriendError> {
    let datagram = datagram.to_vec();
    let node = host.node()?;
    let (failed_blob, failure) = match route::cached_route(&node, to) {
        Some((blob, target)) => match node.sender().send_direct(&target, datagram.clone()).await {
            Ok(()) => return Ok(true),
            Err(error) if error.retryable_dispatch() => (Some(blob), Some(error)),
            Err(error) => return Err(FriendError::Failed(format!("app_message: {error}"))),
        },
        None => (None, None),
    };
    if resolve_and_send(host, &node, to, &datagram, kind, failed_blob.as_deref()).await {
        tracing::debug!(?kind, "frame sent via Veilid after route refresh");
        return Ok(true);
    }
    // The status probe asks friends for a route for the next send; an
    // ephemeral frame has no next send to wait for.
    if failure.is_none() && !kind.is_ephemeral() {
        probe_in_background(host, to);
    }
    tracing::debug!(to = %to, error = ?failure, "no usable route for peer");
    Ok(false)
}

/// Send a chain hint over the held route. Publication discovery runs
/// beside the stream, so the next hint and the append can proceed.
pub(super) async fn route_send_hint(
    host: &dyn FriendHost,
    to: &str,
    datagram: &[u8],
) -> Result<bool, FriendError> {
    use super::route_health::Refresh;
    let node = host.node()?;
    let reason = match route::cached_route(&node, to) {
        Some((blob, target)) => match node.sender().send_direct(&target, datagram.to_vec()).await {
            Ok(()) => return Ok(true),
            Err(error) if error.retryable_dispatch() => Refresh::Failed(blob),
            Err(error) => return Err(FriendError::Failed(format!("app_message: {error}"))),
        },
        None => Refresh::Missing,
    };
    super::route_health::refresh_in_background(host, to, reason);
    Ok(false)
}

/// `body` framed as the entry `at` of our outbox stream (and chain) to `to`
/// (plan E2.5): a ratchet message carrying the seqs the peer's `DmAck` names and
/// `sent_at_ms`, when the entry was written (E2.B F3),
/// behind the verification gate like any send of its kind.
///
/// # Errors
/// The kind does not travel on the ratchet, the gate holds it, or there is
/// no session.
pub(crate) async fn stream_frame(
    host: &dyn FriendHost,
    to: &str,
    body: &DirectBody,
    at: frame::Position,
    sent_at_ms: u64,
) -> Result<DmFrame, FriendError> {
    let type_id = body.type_id();
    if type_id.carrier() != Carrier::Ratchet {
        return Err(FriendError::Invalid(format!(
            "{type_id:?} does not travel on the DM stream"
        )));
    }
    if !crate::operations::friend::verification::is_protective(type_id) {
        crate::operations::friend::verification::require_acknowledged(host, to).await?;
    }
    frame::ratchet_frame_at(host, to, body, hint_for(type_id), at, sent_at_ms).await
}

/// Attempt a queued receipt (`DmAck` or `ReadUpTo`): whether it left this device.
///
/// # Errors
/// The frame could not be built or is over the cap.
pub(crate) async fn send_once(
    host: &dyn FriendHost,
    to: &str,
    body: &DirectBody,
) -> Result<bool, FriendError> {
    let (frame, _) = framed(host, to, body).await?;
    route_send(host, to, &frame).await
}

/// One send of `frame`; one that no route took is a visible failure (a
/// call that cannot be placed says so, never a silent ring-out), except
/// typing, whose loss shows nothing.
async fn deliver(host: &dyn FriendHost, to: &str, frame: &DmFrame) -> Result<(), FriendError> {
    if route_send(host, to, frame).await? || hint_for(frame.type_id) == ContentHint::Implicit {
        return Ok(());
    }
    Err(FriendError::NotReady(format!(
        "no usable route to {to} for {:?}",
        frame.type_id
    )))
}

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
pub(super) enum CallAnswer {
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
pub(super) async fn call_datagram_answer(
    host: &dyn FriendHost,
    to: &str,
    datagram: Vec<u8>,
) -> Result<CallAnswer, FriendError> {
    call_datagram_with_profile(host, to, datagram, None).await
}

pub(super) async fn call_datagram_with_profile(
    host: &dyn FriendHost,
    to: &str,
    datagram: Vec<u8>,
    profile: Option<&str>,
) -> Result<CallAnswer, FriendError> {
    let node = host.node()?;
    let cached = route::cached(&node, to);
    let reply = match route::cached_target(&node, to) {
        Some(target) => match node.caller().call_direct(&target, datagram.clone()).await {
            Ok(reply) => reply,
            // The peer may have a new route since we cached theirs (a
            // restart, a silent death): call once more over the one their
            // profile holds, as a send does (`refresh_and_send`), when it
            // differs. Reading it caches it, so the captured route is
            // replaced only by the one they publish; a peer with no profile
            // we can read (a removal ack after the unfriend) keeps the
            // captured one for the next attempt (L-FR2, finding 62).
            Err(e) if e.retryable_dispatch() => {
                call_refreshed(host, to, datagram, cached.as_deref(), profile)
                    .await
                    .ok_or_else(|| FriendError::Failed(format!("app_call: {e}")))??
            }
            Err(e) => return Err(FriendError::Failed(format!("app_call: {e}"))),
        },
        None => call_refreshed(host, to, datagram, None, profile)
            .await
            .ok_or_else(|| FriendError::NotReady(format!("no usable route for peer {to}")))??,
    };
    Ok(if reply.is_empty() {
        CallAnswer::Receipt
    } else if reply == crate::operations::direct::NAK {
        CallAnswer::Refused
    } else if reply == crate::operations::direct::RETRY_LATER {
        CallAnswer::RetryLater
    } else {
        CallAnswer::Reply(reply)
    })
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
    let node = host.node().ok()?;
    let current = || route::cached(&node, to).filter(|blob| stale != Some(blob.as_slice()));
    let blob = if let Some(blob) = current() {
        blob
    } else {
        let resolved = node
            .liveness()
            .resolve(to, true, || async {
                let read = match profile {
                    Some(profile) => route::fetch_from_profile_key(host, to, profile).await,
                    None => route::fetch_from_profile(host, to).await,
                };
                read.is_some_and(|blob| stale != Some(blob.as_slice()))
            })
            .await;
        match resolved {
            Resolve::Led(true) | Resolve::Landed => current()?,
            Resolve::Led(false) | Resolve::NotResolved => return None,
        }
    };
    let target = route::import(&node, to, &blob)?;
    Some(
        node.caller()
            .call_direct(&target, datagram)
            .await
            .map_err(|e| FriendError::Failed(format!("app_call: {e}"))),
    )
}

/// [`call_frame`] of a datagram already wired (a `friend_handshake` row's).
///
/// # Errors
/// As [`send_to_peer_call`].
pub(super) async fn call_datagram(
    host: &dyn FriendHost,
    to: &str,
    datagram: Vec<u8>,
) -> Result<Option<Opened>, FriendError> {
    let reply = match call_datagram_answer(host, to, datagram).await? {
        CallAnswer::Receipt => return Ok(None),
        CallAnswer::Refused => {
            return Err(FriendError::Failed(format!("{to} refused the app_call")));
        }
        CallAnswer::RetryLater => {
            return Err(FriendError::NotReady(format!("{to} asked to retry later")));
        }
        CallAnswer::Reply(reply) => reply,
    };
    let opened = super::unwire(&reply)
        .ok_or_else(|| FriendError::Failed("app_call reply is not a 1:1 frame".into()))?;
    let opened = crate::operations::direct::frame::open(host, opened)
        .await
        .map_err(|_| FriendError::Failed("app_call reply does not open".into()))?;
    if opened.sender_hex != to {
        crate::operations::direct::frame::processed(host, &opened);
        return Err(FriendError::Failed(format!(
            "app_call reply from {} for a call to {to}",
            opened.sender_hex
        )));
    }
    crate::operations::direct::frame::processed(host, &opened);
    Ok(Some(opened))
}

/// The datagram one attempt of a stored frame sends, and its kind: a
/// PreKeyInit's is its first payload's (`FriendAccept`,
/// `SessionResetAccept`), the frame's own for the rest.
///
/// # Errors
/// The stored frame does not decode, or the sealed kind does not re-seal.
impl Framed {
    /// Whether this row is our friend request (plan RV2): a redemption's
    /// inbox write or a request sealed for `app_call`, which goes only once
    /// the reply inbox it carries is on the network
    /// (`friend::inbox::reply_slot`).
    pub(super) fn is_request(&self) -> bool {
        match self {
            Self::Inbox { .. } => true,
            Self::Sealed { type_id, .. } => *type_id == DmTypeId::FriendRequest.as_u16(),
            _ => false,
        }
    }
}

pub(super) fn datagram_of(
    host: &dyn FriendHost,
    to: &str,
    framed: &Framed,
) -> Result<(Vec<u8>, DmTypeId), FriendError> {
    match framed {
        Framed::Wire { datagram }
        | Framed::FirstContactDurable { datagram, .. }
        | Framed::GroupFirstContact { datagram, .. }
        | Framed::DepartureWire { datagram, .. } => {
            let frame = super::unwire(datagram)
                .and_then(|bytes| DmFrame::decode(bytes).ok())
                .ok_or_else(|| FriendError::Invalid("stored frame does not decode".into()))?;
            let kind = match &frame.body {
                FrameBody::PreKeyInit(init) => init.first_type_id,
                FrameBody::Ratchet(_) | FrameBody::Sealed(_) => frame.type_id,
            };
            Ok((datagram.clone(), kind))
        }
        Framed::Sealed {
            type_id,
            body,
            nonce,
        } => {
            let type_id = DmTypeId::from_u16(*type_id)
                .ok_or_else(|| FriendError::Invalid(format!("typeId {type_id:#06x}")))?;
            let body = DirectBody::decode(type_id, body)
                .map_err(|e| FriendError::Invalid(format!("queued body: {e}")))?;
            let datagram = frame::wire(&frame::sealed_frame(host, to, &body, *nonce)?)?;
            Ok((datagram, type_id))
        }
        Framed::Inbox { .. }
        | Framed::FirstContact { .. }
        | Framed::Pending { .. }
        | Framed::Receipt { .. }
        | Framed::Departure { .. } => Err(FriendError::Invalid(
            "an inbox write or a frame waiting for its session is not sent over a route".into(),
        )),
    }
}

#[cfg(test)]
#[path = "send_tests.rs"]
mod tests;
