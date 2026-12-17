//! Acknowledgement egress for published group rings.

use std::sync::{atomic::AtomicBool, Arc};
use std::time::Duration;

use rekindle_calls::group_ring::canonical_roster;
use rekindle_codec::capnp_codec::direct::{DirectBody, RingAck, RingBinding};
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
    Unmarked,
    Pending,
    Sending,
    Sent,
}

pub(super) fn schedule(host: &HostFriends, binding: RingBinding) {
    let owned = host.clone();
    host.scope()
        .spawn_or_drop("group ring acknowledgement", async move {
            let Some((permit, db)) = authorize(&owned, &binding).await else {
                return;
            };
            let remaining = binding
                .expires_at_ms
                .saturating_sub(owned.clock().now_ms_i64());
            let outcome = tokio::time::timeout(
                Duration::from_millis(remaining.try_into().unwrap_or_default()),
                send(&owned, &binding, &permit, &db),
            )
            .await
            .unwrap_or("timed out");
            let outcome = if outcome == "withheld" && !db.session_dispatch_allowed(&permit) {
                "permit revoked"
            } else {
                outcome
            };
            tracing::debug!(operation = "ring ack", outcome);
            let sent = outcome == "sent";
            let mut calls = owned.ctx().group_rings.calls.lock().await;
            if let Some(call) = calls.get_mut(&binding.call_id) {
                if let Side::Incoming {
                    binding: current,
                    ack,
                } = &mut call.side
                {
                    if *current == binding
                        && *ack == AckState::Sending
                        && !call.expired
                        && binding.expires_at_ms > owned.clock().now_ms_i64()
                    {
                        *ack = if sent && db.complete_session_dispatch(&permit) {
                            AckState::Sent
                        } else {
                            AckState::Pending
                        };
                    }
                }
            }
        });
}

async fn authorize(
    host: &HostFriends,
    binding: &RingBinding,
) -> Option<(Arc<AtomicBool>, rekindle_db::Db)> {
    let ctx = host.ctx();
    let peer = &binding.initiator;
    let _membership = ctx.friend_stores.group_membership_gate.lock().await;
    let mut calls = ctx.group_rings.calls.lock().await;
    let Some(call) = calls.get_mut(&binding.call_id) else {
        return refused("no call");
    };
    let Side::Incoming {
        binding: current,
        ack,
    } = &mut call.side
    else {
        return refused("not incoming");
    };
    let state = if current != binding {
        Some("binding replaced")
    } else if !matches!(ack, AckState::Unmarked | AckState::Pending) {
        Some("already sending")
    } else if call.expired {
        Some("expired")
    } else if call.active {
        Some("active")
    } else {
        None
    };
    if let Some(outcome) = state {
        return refused(outcome);
    }
    let _peer = ParticipantGate::lock(host, peer).await;
    let check = if host.invisible() {
        Some("invisible")
    } else if !rings::admitted(host, peer).await {
        Some("not admitted")
    } else if !held(host, binding.group_id)
        .await
        .is_ok_and(|roster| canonical_roster(&roster) == call.roster)
    {
        Some("roster changed")
    } else if ctx.call_mutes.is_muted(peer, host.clock().now_ms()) {
        Some("muted")
    } else if binding.expires_at_ms <= host.clock().now_ms_i64() {
        Some("deadline passed")
    } else {
        None
    };
    if let Some(outcome) = check {
        return refused(outcome);
    }
    if *ack == AckState::Unmarked && storage::present(host, binding).await.is_err() {
        return refused("present failed");
    }
    let Ok(db) = host.db() else {
        return refused("locked");
    };
    let permit = ctx.group_rings.ack_permits.issue(binding, &call.roster);
    db.bind_session_dispatch(peer, &permit);
    *ack = AckState::Sending;
    Some((permit, db))
}

async fn send(
    host: &HostFriends,
    binding: &RingBinding,
    permit: &AtomicBool,
    db: &rekindle_db::Db,
) -> &'static str {
    let peer = &binding.initiator;
    let Some(route) = ring::general_route(host, peer).await else {
        return "no route";
    };
    let body = DirectBody::RingAck(RingAck {
        offer_seq: binding.seq,
        binding: binding.clone(),
    });
    let Some(bytes) = ring::seal(host, peer, &body).await else {
        return "seal failed";
    };
    #[cfg(feature = "netsim-entry")]
    {
        let hold = host.ctx().group_rings.ack_permits.sealed.lock().take();
        if let Some((sealed, resume)) = hold {
            let _ = sealed.send(bytes.clone());
            let _ = resume.await;
        }
    }
    match route
        .statement_if(
            bytes,
            Some(&|| {
                Box::pin(std::future::ready(Ok(binding.expires_at_ms
                    > host.clock().now_ms_i64()
                    && db.session_dispatch_allowed(permit))))
            }),
        )
        .await
    {
        Ok(true) => "sent",
        Ok(false) => "withheld",
        Err(_) => "send failed",
    }
}

fn refused<T>(outcome: &'static str) -> Option<T> {
    tracing::debug!(operation = "ring ack", outcome);
    None
}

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
