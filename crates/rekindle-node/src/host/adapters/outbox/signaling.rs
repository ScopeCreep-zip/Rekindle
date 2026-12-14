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
        let mut encoded = body.type_id().as_u16().to_be_bytes().to_vec();
        encoded.extend(body.encode().ok()?);
        Some(Self {
            stream,
            id: job_id(binding, terminal),
            encoded: pack_signaling(SIGNALING_T1, &encoded),
            deadline: binding.expires_at_ms,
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
    let (_, body) = unpack_signaling(body)?;
    let (tag, bytes) = body.split_first_chunk::<2>()?;
    let kind = DmTypeId::from_u16(u16::from_be_bytes(*tag))?;
    matches!(kind, DmTypeId::RingOffer | DmTypeId::RingCancel)
        .then(|| DirectBody::decode(kind, bytes).ok())
        .flatten()
}

#[async_trait::async_trait]
impl StreamSender for SignalingSender {
    async fn send(&self, row: &OutboxRow) -> AttemptOutcome {
        if decode(&row.payload).is_none() {
            return AttemptOutcome::Superseded("invalid group ring".into());
        }
        AttemptOutcome::Calling(row.payload.clone())
    }

    async fn call(&self, _stream: &str, payload: Vec<u8>) -> AttemptOutcome {
        let host = &self.0;
        let Some(body) = decode(&payload) else {
            return AttemptOutcome::Superseded("invalid group ring".into());
        };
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
