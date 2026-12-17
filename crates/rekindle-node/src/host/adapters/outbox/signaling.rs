//! Typed payloads of the durable group ring outbox.

use std::time::Duration;

use rekindle_codec::capnp_codec::direct::{DirectBody, DmTypeId, GroupId, RingAck, RingBinding};
use rekindle_db::repo::outbox::{self, signaling, NewRow};
use rekindle_db::rusqlite::{self, Transaction};
use rekindle_outbox::{
    pack_signaling, unpack_signaling, AttemptOutcome, OutboxRow, StreamKind, SIGNALING_T1,
};
use rekindle_records::port::PortError;
use rekindle_transport::operations::direct::rings;
use rekindle_transport::operations::dm::ring;
use rekindle_transport::operations::friend::FriendHost;

use super::StreamSender;
use crate::host::adapters::friends::HostFriends;

impl super::OutboxSlot {
    pub(in crate::host::adapters) fn wake_signaling(&self) {
        if let Some(outbox) = self.current.read().as_ref() {
            outbox.wake();
        }
    }

    /// The peer's backing-off `dm` rows are due now: a route for them was
    /// installed or re-admitted (defect 171). `friend_handshake` rows keep
    /// their own pacing: their order carries group admissions.
    pub(in crate::host::adapters) async fn bring_dm_forward(&self, peer: &str) -> usize {
        let outbox = self.current.read().clone();
        let Some(outbox) = outbox else {
            return 0;
        };
        match outbox.bring_forward(StreamKind::Dm, peer).await {
            Ok(moved) => moved,
            Err(error) => {
                tracing::debug!(operation = "dm route", %error, "rows not brought forward");
                0
            }
        }
    }
}

pub(super) struct SignalingSender(pub(super) HostFriends);

pub(in crate::host::adapters) struct Work {
    stream: String,
    id: String,
    encoded: Vec<u8>,
    deadline: i64,
}

#[derive(Clone, Copy)]
pub(in crate::host::adapters) struct ControlScope {
    pub group: GroupId,
    pub roster: [u8; 32],
}

#[derive(Clone, Copy)]
struct ControlHeader {
    scope: ControlScope,
    deadline: i64,
}

impl Work {
    pub(in crate::host::adapters) fn new(body: &DirectBody) -> Option<Self> {
        let (binding, terminal) = match body {
            DirectBody::RingOffer(offer) => (&offer.binding, false),
            DirectBody::RingCancel(cancel) => (&cancel.binding, true),
            _ => return None,
        };
        let stream =
            StreamKind::Signaling.stream(&format!("{}:{}", binding.call_id, binding.recipient));
        Self::encode(
            body,
            stream,
            job_id(binding, terminal),
            binding.expires_at_ms,
            None,
        )
    }

    /// A presented ring's acknowledgement to its caller, resent until the
    /// caller's receipt or the ring's deadline. Its stream ends with the
    /// caller, as every signaling stream ends with the peer it addresses.
    pub(in crate::host::adapters) fn ack(binding: &RingBinding) -> Option<Self> {
        let body = DirectBody::RingAck(RingAck {
            offer_seq: binding.seq,
            binding: binding.clone(),
        });
        let stream =
            StreamKind::Signaling.stream(&format!("{}:ack:{}", binding.call_id, binding.initiator));
        Self::encode(&body, stream, ack_id(binding), binding.expires_at_ms, None)
    }

    pub(in crate::host::adapters) fn id(&self) -> &str {
        &self.id
    }

    pub(in crate::host::adapters) fn control(
        body: &DirectBody,
        peer: &str,
        owner: &str,
        deadline: i64,
        scope: ControlScope,
    ) -> Option<Self> {
        let (call, subject, seq) = control_key(body, owner)?;
        let stream = StreamKind::Signaling.stream(&format!("{call}:{subject}:{peer}"));
        let id = control_id(call, subject, peer, seq);
        Self::encode(body, stream, id, deadline, Some(scope))
    }

    fn encode(
        body: &DirectBody,
        stream: String,
        id: String,
        deadline: i64,
        scope: Option<ControlScope>,
    ) -> Option<Self> {
        let mut encoded = body.type_id().as_u16().to_be_bytes().to_vec();
        if let Some(scope) = scope {
            encoded.extend(deadline.to_be_bytes());
            encoded.extend(scope.group);
            encoded.extend(scope.roster);
        }
        encoded.extend(body.encode().ok()?);
        Some(Self {
            stream,
            id,
            encoded: pack_signaling(SIGNALING_T1, &encoded),
            deadline,
        })
    }

    pub(in crate::host::adapters) fn row<'a>(&'a self, owner: &'a str, now: i64) -> NewRow<'a> {
        NewRow {
            owner_key: owner,
            stream: &self.stream,
            client_id: &self.id,
            kind: StreamKind::Signaling.as_str(),
            payload: &self.encoded,
            next_at: now,
            deadline: self.deadline,
            depends_on: None,
        }
    }
}

fn control_key<'a>(body: &'a DirectBody, owner: &'a str) -> Option<(&'a str, &'a str, u64)> {
    Some(match body {
        DirectBody::GroupCallAccept(member) | DirectBody::GroupCallParticipantJoined(member) => {
            (&member.call_id, &member.pubkey, member.transition_seq)
        }
        DirectBody::GroupCallParticipantLeft(left) => {
            (&left.call_id, &left.participant_pubkey, left.transition_seq)
        }
        DirectBody::GroupCallDecline(left) => (&left.call_id, owner, 2),
        _ => return None,
    })
}

fn control_id(call: &str, subject: &str, peer: &str, seq: u64) -> String {
    format!("ring:control:{call}:{subject}:{peer}:{seq}")
}

/// Discard control work for invalidated roster bindings, including rows from a prior unlock.
pub(in crate::host::adapters) fn invalidate_controls(
    tx: &Transaction<'_>,
    owner: &str,
    group: GroupId,
    roster: Option<[u8; 32]>,
) -> rusqlite::Result<()> {
    for row in outbox::prefix_rows(tx, owner, "signaling:")? {
        if decode_envelope(&row.payload).is_some_and(|(_, header)| {
            header.is_some_and(|header| {
                header.scope.group == group && roster != Some(header.scope.roster)
            })
        }) {
            signaling::discard_in(tx, owner, &row.client_id)?;
        }
    }
    Ok(())
}

pub(in crate::host::adapters) fn job_id(binding: &RingBinding, terminal: bool) -> String {
    let op = if terminal { "cancel" } else { "offer" };
    format!("ring:{op}:{}:{}", binding.call_id, binding.recipient)
}

/// The acknowledgement work of a presented ring ([`Work::ack`]).
pub(in crate::host::adapters) fn ack_id(binding: &RingBinding) -> String {
    format!("ring:ack:{}:{}", binding.call_id, binding.initiator)
}

pub(in crate::host::adapters) fn decode(body: &[u8]) -> Option<DirectBody> {
    decode_envelope(body).map(|(body, _)| body)
}

fn decode_envelope(payload: &[u8]) -> Option<(DirectBody, Option<ControlHeader>)> {
    let (_, payload) = unpack_signaling(payload)?;
    let (tag, bytes) = payload.split_first_chunk::<2>()?;
    let kind = DmTypeId::from_u16(u16::from_be_bytes(*tag))?;
    let (bytes, header) = if kind.is_group_call_control() {
        let (deadline, bytes) = bytes.split_first_chunk::<8>()?;
        let (group, bytes) = bytes.split_first_chunk::<16>()?;
        let (roster, bytes) = bytes.split_first_chunk::<32>()?;
        (
            bytes,
            Some(ControlHeader {
                deadline: i64::from_be_bytes(*deadline),
                scope: ControlScope {
                    group: *group,
                    roster: *roster,
                },
            }),
        )
    } else if matches!(
        kind,
        DmTypeId::RingOffer | DmTypeId::RingCancel | DmTypeId::RingAck
    ) {
        (bytes, None)
    } else {
        return None;
    };
    Some((DirectBody::decode(kind, bytes).ok()?, header))
}

#[async_trait::async_trait]
impl StreamSender for SignalingSender {
    async fn send(&self, row: &OutboxRow) -> AttemptOutcome {
        if decode(&row.payload).is_none() {
            return AttemptOutcome::Superseded("invalid group ring".into());
        }
        AttemptOutcome::Calling(row.payload.clone())
    }

    async fn call(&self, stream: &str, payload: Vec<u8>) -> AttemptOutcome {
        let host = &self.0;
        let Some((body, deadline)) = decode_envelope(&payload) else {
            return AttemptOutcome::Superseded("invalid group ring".into());
        };
        if let Some(header) = deadline {
            return send_control(host, stream, &body, header, payload).await;
        }
        if let DirectBody::RingAck(ack) = &body {
            return super::super::calls::ack_attempt(host, &ack.binding).await;
        }
        let binding = match &body {
            DirectBody::RingOffer(offer) => &offer.binding,
            DirectBody::RingCancel(cancel) => &cancel.binding,
            _ => return AttemptOutcome::Superseded("invalid group ring".into()),
        };
        if binding.expires_at_ms <= host.clock().now_ms_i64() {
            return AttemptOutcome::Superseded("group ring expired".into());
        }
        let peer = &binding.recipient;
        if !rings::admitted(host, peer).await {
            return AttemptOutcome::Superseded("group ring withdrawn".into());
        }
        let Some(route) = ring::general_route(host, peer).await else {
            return AttemptOutcome::Deferred;
        };
        if !super::super::calls::send_allowed(host, &body).await {
            return AttemptOutcome::Superseded("group ring withdrawn".into());
        }
        let Some(datagram) = ring::seal(host, peer, &body).await else {
            return AttemptOutcome::Deferred;
        };
        if !super::super::calls::send_allowed(host, &body).await {
            return AttemptOutcome::Superseded("group ring withdrawn".into());
        }
        let began = host.clock().now_ms();
        let remaining = binding
            .expires_at_ms
            .saturating_sub(host.clock().now_ms_i64());
        let Ok(remaining) = u64::try_from(remaining) else {
            return AttemptOutcome::Superseded("group ring expired".into());
        };
        let outcome =
            tokio::time::timeout(Duration::from_millis(remaining), route.call(host, datagram))
                .await
                .unwrap_or("expired");
        trace_attempt(
            body.type_id(),
            binding.seq.saturating_sub(1),
            outcome,
            host.clock().now_ms().saturating_sub(began),
        );
        AttemptOutcome::Awaiting
    }
}

async fn send_control(
    host: &HostFriends,
    stream: &str,
    body: &DirectBody,
    header: ControlHeader,
    payload: Vec<u8>,
) -> AttemptOutcome {
    let remaining = header.deadline.saturating_sub(host.clock().now_ms_i64());
    let Ok(remaining) = u64::try_from(remaining) else {
        return AttemptOutcome::Superseded("group call notice expired".into());
    };
    let outcome = tokio::time::timeout(
        Duration::from_millis(remaining).min(SIGNALING_T1 * 8),
        dispatch_control(host, stream, body, header, payload),
    )
    .await
    .unwrap_or(AttemptOutcome::Deferred);
    let category = match outcome {
        AttemptOutcome::Awaiting => "dispatched",
        AttemptOutcome::Superseded(_) => "withdrawn",
        _ => "deferred",
    };
    trace_attempt(body.type_id(), 0, category, 0);
    outcome
}

async fn dispatch_control(
    host: &HostFriends,
    stream: &str,
    body: &DirectBody,
    header: ControlHeader,
    payload: Vec<u8>,
) -> AttemptOutcome {
    let withdrawn = || AttemptOutcome::Superseded("group call notice withdrawn".into());
    let (Some((_, peer)), Ok(owner), Ok(db)) = (
        stream.rsplit_once(':'),
        host.ctx().require_owner(),
        host.db(),
    ) else {
        return withdrawn();
    };
    let Some((call, subject, seq)) = control_key(body, &owner) else {
        return withdrawn();
    };
    let id = control_id(call, subject, peer, seq);
    if !rings::admitted(host, peer).await {
        return withdrawn();
    }
    let Some(route) = ring::general_route(host, peer).await else {
        return AttemptOutcome::Deferred;
    };
    let Some(bytes) = ring::seal(host, peer, body).await else {
        return AttemptOutcome::Deferred;
    };
    // A participant's own Leave and the initiator's End are terminal notices
    // queued by the transaction that removes the call.
    let relay = matches!(body, DirectBody::GroupCallParticipantJoined(_))
        || (matches!(body, DirectBody::GroupCallParticipantLeft(_)) && subject != owner);
    let (db, owner, id, payload) = (&db, &owner, &id, &payload);
    let result = route
        .statement_if(
            bytes,
            Some(&|| {
                Box::pin(async move {
                    let ctx = host.ctx();
                    let _membership = ctx.friend_stores.group_membership_gate.lock().await;
                    if (relay && !ctx.group_rings.is_live(call).await)
                        || !rings::admitted(host, peer).await
                    {
                        return Ok(false);
                    }
                    let (owner, id, payload, peer) =
                        (owner.clone(), id.clone(), payload.clone(), peer.to_owned());
                    let now = host.clock().now_ms_i64();
                    if header.deadline <= now {
                        return Ok(false);
                    }
                    let scope = header.scope;
                    db.call(move |conn| {
                        let roster = rekindle_db::repo::group_dms::call_roster(
                            conn,
                            &owner,
                            &hex::encode(scope.group),
                            now,
                        )?;
                        let rekindle_types::group_dm::GroupCallRoster::Held(roster) = roster else {
                            return Ok(false);
                        };
                        let canonical = rekindle_calls::group_ring::canonical_roster(&roster);
                        Ok(roster.iter().any(|member| member.identity == peer)
                            && super::super::calls::roster_digest(&canonical) == scope.roster
                            && outbox::get(conn, &owner, &id)?
                                .is_some_and(|row| row.payload == payload))
                    })
                    .await
                    .map_err(|_| PortError::Node("group call notice check unavailable".into()))
                })
            }),
        )
        .await;
    match result {
        Ok(true) => AttemptOutcome::Awaiting,
        Ok(false) => withdrawn(),
        Err(_) => AttemptOutcome::Deferred,
    }
}

fn trace_attempt(operation: DmTypeId, leg_ordinal: u64, outcome: &'static str, elapsed_ms: u64) {
    tracing::debug!(
        ?operation,
        leg_ordinal,
        outcome,
        elapsed_ms,
        "group ring attempt"
    );
}

#[cfg(test)]
#[path = "signaling_tests.rs"]
mod tests;
