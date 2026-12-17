//! Acknowledgement egress for published group rings.
//!
//! A presented ring's acknowledgement is a reliable provisional response
//! (RFC 3262 §3): durable Signaling work, sent as an `app_call` and resent
//! on its backoff until the caller's receipt, the ring's deadline, or the
//! ring ends. Every attempt is authorized again and dispatched only while
//! its permit stands.

use std::sync::{atomic::AtomicBool, Arc};
use std::time::Duration;

use rekindle_calls::group_ring::canonical_roster;
use rekindle_codec::capnp_codec::direct::{DirectBody, RingAck, RingBinding};
use rekindle_outbox::AttemptOutcome;
use rekindle_records::port::PortError;
use rekindle_transport::operations::{
    direct::rings,
    dm::ring,
    friend::{FriendHost, ParticipantGate},
};

use super::admission::held;
use super::lifecycle::Side;
use super::storage;
use crate::host::adapters::friends::HostFriends;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AckState {
    /// Shown, but its presentation is not committed yet.
    Unmarked,
    /// Presented; the acknowledgement is queued or being resent.
    Pending,
    /// The caller's node received it.
    Sent,
}

/// Why an attempt was not authorized.
enum Refusal {
    /// Not now; a later attempt may send.
    Hold,
    /// The ring this acknowledgement answers is over for us.
    Ended(&'static str),
}

type Permitted<'a> =
    std::pin::Pin<Box<dyn std::future::Future<Output = Result<bool, PortError>> + Send + 'a>>;

/// Queue (or bring forward) the acknowledgement of a presented ring.
pub(super) fn schedule(host: &HostFriends, binding: RingBinding) {
    let owned = host.clone();
    host.scope()
        .spawn_or_drop("group ring acknowledgement", async move {
            if storage::queue_ack(&owned, &binding).await.is_err() {
                tracing::debug!(operation = "ring ack", outcome = "not queued");
                return;
            }
            owned.ctx().outbox.wake_signaling();
        });
}

/// One attempt of the queued acknowledgement for `binding`.
pub(crate) async fn attempt(host: &HostFriends, binding: &RingBinding) -> AttemptOutcome {
    let (outcome, label) = try_send(host, binding).await;
    tracing::debug!(operation = "ring ack", outcome = label);
    outcome
}

async fn try_send(host: &HostFriends, binding: &RingBinding) -> (AttemptOutcome, &'static str) {
    let ended = |label: &'static str| (AttemptOutcome::Superseded(label.into()), label);
    if binding.expires_at_ms <= host.clock().now_ms_i64() {
        return ended("deadline");
    }
    let (permit, db) = match authorize(host, binding).await {
        Ok(granted) => granted,
        Err(Refusal::Hold) => return (AttemptOutcome::Deferred, "held"),
        Err(Refusal::Ended(label)) => return ended(label),
    };
    let peer = &binding.initiator;
    let Some(route) = ring::general_route(host, peer).await else {
        return (AttemptOutcome::Deferred, "deferred no route");
    };
    let body = DirectBody::RingAck(RingAck {
        offer_seq: binding.seq,
        binding: binding.clone(),
    });
    let Some(bytes) = ring::seal(host, peer, &body).await else {
        return (AttemptOutcome::Deferred, "deferred no session");
    };
    #[cfg(feature = "netsim-entry")]
    {
        let hold = host.ctx().group_rings.ack_permits.sealed.lock().take();
        if let Some((sealed, resume)) = hold {
            let _ = sealed.send(bytes.clone());
            let _ = resume.await;
        }
    }
    let remaining = binding
        .expires_at_ms
        .saturating_sub(host.clock().now_ms_i64());
    let permitted = || -> Permitted<'_> {
        Box::pin(std::future::ready(Ok(binding.expires_at_ms
            > host.clock().now_ms_i64()
            && db.session_dispatch_allowed(&permit))))
    };
    let Ok(sent) = tokio::time::timeout(
        Duration::from_millis(remaining.try_into().unwrap_or_default()),
        route.call_if(host, bytes, &permitted),
    )
    .await
    else {
        return ended("deadline");
    };
    match sent {
        "received" => {
            settle(host, binding, db.complete_session_dispatch(&permit)).await;
            (AttemptOutcome::Receipted, "received")
        }
        "withheld" if binding.expires_at_ms <= host.clock().now_ms_i64() => ended("deadline"),
        "withheld" => (AttemptOutcome::Deferred, "revoked"),
        _ => (AttemptOutcome::Unanswered, "unanswered"),
    }
}

/// The caller's node received the acknowledgement: it is sent, unless its
/// permit was revoked meanwhile (the caller's next offer copy asks again).
async fn settle(host: &HostFriends, binding: &RingBinding, completed: bool) {
    let mut calls = host.ctx().group_rings.calls.lock().await;
    if let Some(call) = calls.get_mut(&binding.call_id) {
        if let Side::Incoming {
            binding: current,
            ack,
        } = &mut call.side
        {
            if *current == *binding && *ack == AckState::Pending && completed {
                *ack = AckState::Sent;
            }
        }
    }
}

async fn authorize(
    host: &HostFriends,
    binding: &RingBinding,
) -> Result<(Arc<AtomicBool>, rekindle_db::Db), Refusal> {
    let ctx = host.ctx();
    let peer = &binding.initiator;
    let _membership = ctx.friend_stores.group_membership_gate.lock().await;
    let mut calls = ctx.group_rings.calls.lock().await;
    let Some(call) = calls.get_mut(&binding.call_id) else {
        return refused("no call", Refusal::Ended("cancelled"));
    };
    let Side::Incoming {
        binding: current,
        ack,
    } = &mut call.side
    else {
        return refused("not incoming", Refusal::Ended("cancelled"));
    };
    let state = if current != binding {
        Some("binding replaced")
    } else if *ack == AckState::Sent {
        Some("already received")
    } else if call.expired {
        Some("expired")
    } else if call.active {
        Some("active")
    } else {
        None
    };
    if let Some(outcome) = state {
        return refused(outcome, Refusal::Ended("cancelled"));
    }
    let _peer = ParticipantGate::lock(host, peer).await;
    if host.invisible() {
        return refused("invisible", Refusal::Hold);
    }
    let check = if !rings::admitted(host, peer).await {
        Some("not admitted")
    } else if !held(host, binding.group_id)
        .await
        .is_ok_and(|roster| canonical_roster(&roster) == call.roster)
    {
        Some("roster changed")
    } else if ctx.call_mutes.is_muted(peer, host.clock().now_ms()) {
        Some("muted")
    } else {
        None
    };
    if let Some(outcome) = check {
        return refused(outcome, Refusal::Ended("revoked"));
    }
    if *ack == AckState::Unmarked {
        if storage::present(host, binding).await.is_err() {
            return refused("present failed", Refusal::Hold);
        }
        *ack = AckState::Pending;
    }
    let Ok(db) = host.db() else {
        return refused("locked", Refusal::Hold);
    };
    let permit = ctx.group_rings.ack_permits.issue(binding, &call.roster);
    db.bind_session_dispatch(peer, &permit);
    Ok((permit, db))
}

fn refused<T>(outcome: &'static str, refusal: Refusal) -> Result<T, Refusal> {
    tracing::debug!(operation = "ring ack", outcome);
    Err(refusal)
}

/// We left Invisible: every presented ring's acknowledgement goes now.
pub(crate) async fn flush(host: &HostFriends) {
    let calls = host.ctx().group_rings.calls.lock().await;
    for call in calls.values() {
        if let Side::Incoming {
            binding,
            ack: AckState::Unmarked | AckState::Pending,
        } = &call.side
        {
            schedule(host, binding.clone());
        }
    }
}
