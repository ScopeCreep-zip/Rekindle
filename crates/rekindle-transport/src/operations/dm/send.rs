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
use rekindle_utils::log_scrub::tag;
use serde::{Deserialize, Serialize};

use super::frame::{self, Nonce};
use super::route;
use crate::broadcast::node::TransportNode;
use crate::liveness::resolve::Resolve;
use crate::operations::friend::{FriendError, FriendHost};

mod call;

pub use call::send_to_peer_call;
pub(super) use call::{answer_of, call_datagram_answer, call_datagram_with_profile, CallAnswer};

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
        /// The departed group's creator, kept while the row is queued: only
        /// a roster that creator signs ends the row (review of #124,
        /// finding 4).
        creator: String,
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
        creator: String,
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

/// Which routes a send may go on (defect 171). An outbox row loses
/// nothing by waiting, so it never goes on a blob whose import Veilid
/// evicted until an answer over it re-admits it; a receipt or a one-shot
/// send keeps going on such a blob once a read has named it again, as
/// before (lead ruling C: receipts on an evicted blob are the receipt
/// lane's, defect 169).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Admit {
    /// An outbox row: a re-admitted route only.
    Answered,
    /// A receipt or a one-shot send: an evicted blob a read named, too.
    Named,
}

impl Admit {
    fn cached_route(
        self,
        node: &TransportNode,
        to: &str,
    ) -> Option<(Vec<u8>, rekindle_records::port::PeerTarget)> {
        match self {
            Self::Answered => route::answered_route(node, to),
            Self::Named => route::cached_route(node, to),
        }
    }
}

/// `datagram` over the peer's freshly fetched route; the blob it went
/// into is put in `sent_into` (review of cut 1, 1b: never the cache
/// sampled again after the send).
async fn refresh_and_send(
    host: &dyn FriendHost,
    to: &str,
    datagram: &[u8],
    admit: Admit,
    sent_into: &parking_lot::Mutex<Option<Vec<u8>>>,
) -> bool {
    let Some(blob) = route::fetch_from_profile(host, to).await else {
        return false;
    };
    let Ok(node) = host.node() else {
        return false;
    };
    if admit == Admit::Answered && route::awaits_answer(host, &node, to, &blob) {
        return false;
    }
    let Some(target) = route::import(&node, to, &blob) else {
        return false;
    };
    let sent = node
        .sender()
        .send_direct(&target, datagram.to_vec())
        .await
        .is_ok();
    if sent {
        *sent_into.lock() = Some(blob);
    }
    sent
}

/// The peer's route re-resolved once for every send that needs it now
/// (live finding CR2): one send leads (profile read, import, send); a
/// durable kind waits up to 10 s for it and sends over the route it
/// cached; DM video and typing fail fast meanwhile, and a failed lead
/// backs the peer off for 5 s (`Liveness::resolve`). The blob the
/// datagram went into, when it left this device.
async fn resolve_and_send(
    host: &dyn FriendHost,
    node: &TransportNode,
    to: &str,
    datagram: &[u8],
    kind: DmTypeId,
    admit: Admit,
) -> Option<Vec<u8>> {
    let wait = !matches!(kind, DmTypeId::DmVideoFragment | DmTypeId::Typing);
    let sent_into = parking_lot::Mutex::new(None);
    let resolved = node
        .liveness()
        .resolve(to, wait, || {
            refresh_and_send(host, to, datagram, admit, &sent_into)
        })
        .await;
    match resolved {
        Resolve::Led(true) => sent_into.into_inner(),
        Resolve::Led(false) | Resolve::NotResolved => None,
        Resolve::Landed => {
            let (blob, target) = admit.cached_route(node, to)?;
            node.sender()
                .send_direct(&target, datagram.to_vec())
                .await
                .is_ok()
                .then_some(blob)
        }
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
/// the peer's profile (live finding CR1: the cache's 900 s backstop age, a
/// dead-route report or an unusable send empties it, and only a
/// re-resolve fills it again), with a status probe when none was cached
/// and the kind is not ephemeral. Whether it left this device.
///
/// # Errors
/// The frame is over Veilid's message cap, or the node is not up.
pub(crate) async fn route_send(
    host: &dyn FriendHost,
    to: &str,
    frame: &DmFrame,
) -> Result<bool, FriendError> {
    Ok(
        route_send_datagram_into(host, to, &frame::wire(frame)?, frame.type_id, Admit::Named)
            .await?
            .is_some(),
    )
}

/// An outbox row's send of a datagram already wired (a `friend_handshake`
/// row's, a stream hint): as [`route_send`], but never on an evicted route
/// before an answer re-admits it ([`Admit::Answered`]).
///
/// # Errors
/// The node is not up.
pub(super) async fn route_send_datagram(
    host: &dyn FriendHost,
    to: &str,
    datagram: &[u8],
    kind: DmTypeId,
) -> Result<bool, FriendError> {
    Ok(
        route_send_datagram_into(host, to, datagram, kind, Admit::Answered)
            .await?
            .is_some(),
    )
}

/// [`route_send_datagram`], answering the route blob the datagram went
/// into: the cached one, or the one the inline refresh cached.
async fn route_send_datagram_into(
    host: &dyn FriendHost,
    to: &str,
    datagram: &[u8],
    kind: DmTypeId,
    admit: Admit,
) -> Result<Option<Vec<u8>>, FriendError> {
    let datagram = datagram.to_vec();
    let node = host.node()?;
    // A read already named the evicted blob: the row waits for the probe's
    // answer rather than reading the same blob again.
    if admit == Admit::Answered {
        let named = node.peers().read().named_evicted(to);
        if let Some(blob) = named {
            route::awaits_answer(host, &node, to, &blob);
            return Ok(None);
        }
    }
    let failure = match admit.cached_route(&node, to) {
        Some((blob, target)) => match node.sender().send_direct(&target, datagram.clone()).await {
            Ok(()) => {
                tracing::debug!(peer_tag = %tag(to), ?kind, "frame sent via veilid");
                return Ok(Some(blob));
            }
            Err(e) => {
                // Only the peer's unusable route goes (plan audit G10), so
                // the next attempt fetches a fresh one; a send that failed
                // for any other reason, our own safety route's included
                // (plan VU5), keeps it.
                // Only the blob that failed: one cached meanwhile stays
                // (live finding CR2).
                if matches!(e, crate::error::TransportError::RouteUnusable { .. }) {
                    route::invalidate_blob(&node, to, &blob);
                }
                Some(e.kind())
            }
        },
        None => None,
    };
    if let Some(blob) = resolve_and_send(host, &node, to, &datagram, kind, admit).await {
        tracing::debug!(peer_tag = %tag(to), ?kind, "frame sent via veilid (after inline route refresh)");
        return Ok(Some(blob));
    }
    // The status probe asks friends for a route for the next send; an
    // ephemeral frame has no next send to wait for.
    if failure.is_none() && !kind.is_ephemeral() {
        probe_in_background(host, to);
    }
    tracing::debug!(peer_tag = %tag(to), failure = ?failure, "no usable route for peer");
    Ok(None)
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

/// Attempt a queued receipt (`DmAck` or `ReadUpTo`): the route blob it
/// went into, `None` when no route took it.
///
/// # Errors
/// The frame could not be built or is over the cap.
pub(crate) async fn send_once(
    host: &dyn FriendHost,
    to: &str,
    body: &DirectBody,
) -> Result<Option<Vec<u8>>, FriendError> {
    let (frame, _) = framed(host, to, body).await?;
    route_send_datagram_into(host, to, &frame::wire(&frame)?, frame.type_id, Admit::Named).await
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
