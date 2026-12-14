//! Typed payloads of the durable group ring outbox.

use std::time::Duration;

use rekindle_codec::capnp_codec::direct::{DirectBody, DmTypeId, RingBinding};
use rekindle_db::repo::outbox::NewRow;
use rekindle_outbox::{
    pack_signaling, unpack_signaling, AttemptOutcome, OutboxRow, StreamKind, SIGNALING_T1,
};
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
}

pub(super) struct SignalingSender(pub(super) HostFriends);

pub(in crate::host::adapters) struct Work {
    stream: String,
    id: String,
    encoded: Vec<u8>,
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
        )
    }

    pub(in crate::host::adapters) fn control(
        body: &DirectBody,
        peer: &str,
        owner: &str,
        deadline: i64,
    ) -> Option<Self> {
        let (call, subject, seq) = match body {
            DirectBody::GroupCallAccept(member)
            | DirectBody::GroupCallParticipantJoined(member) => (
                &member.call_id,
                member.pubkey.as_str(),
                member.transition_seq,
            ),
            DirectBody::GroupCallParticipantLeft(left) => (
                &left.call_id,
                left.participant_pubkey.as_str(),
                left.transition_seq,
            ),
            DirectBody::GroupCallDecline(left) => (&left.call_id, owner, 2),
            _ => return None,
        };
        let stream = StreamKind::Signaling.stream(&format!("{call}:{subject}:{peer}"));
        let id = format!("ring:control:{call}:{subject}:{peer}:{seq}");
        Self::encode(body, stream, id, deadline)
    }

    fn encode(body: &DirectBody, stream: String, id: String, deadline: i64) -> Option<Self> {
        let mut encoded = body.type_id().as_u16().to_be_bytes().to_vec();
        if body.type_id().is_group_call_control() {
            encoded.extend(deadline.to_be_bytes());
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

pub(in crate::host::adapters) fn job_id(binding: &RingBinding, terminal: bool) -> String {
    let op = if terminal { "cancel" } else { "offer" };
    format!("ring:{op}:{}:{}", binding.call_id, binding.recipient)
}

pub(in crate::host::adapters) fn decode(body: &[u8]) -> Option<DirectBody> {
    decode_envelope(body).map(|(body, _)| body)
}

fn decode_envelope(payload: &[u8]) -> Option<(DirectBody, Option<i64>)> {
    let (_, payload) = unpack_signaling(payload)?;
    let (tag, bytes) = payload.split_first_chunk::<2>()?;
    let kind = DmTypeId::from_u16(u16::from_be_bytes(*tag))?;
    let (bytes, deadline) = if kind.is_group_call_control() {
        let (deadline, bytes) = bytes.split_first_chunk::<8>()?;
        (bytes, Some(i64::from_be_bytes(*deadline)))
    } else if matches!(kind, DmTypeId::RingOffer | DmTypeId::RingCancel) {
        (bytes, None)
    } else {
        return None;
    };
    Some((DirectBody::decode(kind, bytes).ok()?, deadline))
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
        if let Some(deadline) = deadline {
            return send_control(host, stream, &body, deadline).await;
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
    deadline: i64,
) -> AttemptOutcome {
    let Some((_, peer)) = stream.rsplit_once(':') else {
        return AttemptOutcome::Superseded("invalid group call notice".into());
    };
    let remaining = deadline.saturating_sub(host.clock().now_ms_i64());
    let Ok(remaining) = u64::try_from(remaining) else {
        return AttemptOutcome::Superseded("group call notice expired".into());
    };
    let outcome = tokio::time::timeout(
        Duration::from_millis(remaining).min(SIGNALING_T1 * 8),
        super::super::calls::statement(host, peer, body),
    )
    .await;
    let category = if outcome == Ok(true) {
        "dispatched"
    } else {
        "deferred"
    };
    trace_attempt(body.type_id(), 0, category, 0);
    AttemptOutcome::Awaiting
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
