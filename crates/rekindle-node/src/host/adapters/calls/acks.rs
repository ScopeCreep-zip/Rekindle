//! Acknowledgement egress for published group rings.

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
use crate::host::adapters::friends::HostFriends;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AckState {
    Pending,
    Sending,
    Sent,
}

pub(super) fn schedule(host: &HostFriends, binding: RingBinding) {
    let owned = host.clone();
    host.scope()
        .spawn_or_drop("group ring acknowledgement", async move {
            if !authorize(&owned, &binding, AckState::Pending).await {
                return;
            }
            let remaining = binding
                .expires_at_ms
                .saturating_sub(owned.clock().now_ms_i64());
            let sent = tokio::time::timeout(
                Duration::from_millis(remaining.try_into().unwrap_or_default()),
                send(&owned, &binding),
            )
            .await
            .unwrap_or(false);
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
                        *ack = if sent {
                            AckState::Sent
                        } else {
                            AckState::Pending
                        };
                    }
                }
            }
        });
}

async fn authorize(host: &HostFriends, binding: &RingBinding, expected: AckState) -> bool {
    let ctx = host.ctx();
    let peer = &binding.initiator;
    let _membership = ctx.friend_stores.group_membership_gate.lock().await;
    let mut calls = ctx.group_rings.calls.lock().await;
    let Some(call) = calls.get_mut(&binding.call_id) else {
        return false;
    };
    let Side::Incoming {
        binding: current,
        ack,
    } = &mut call.side
    else {
        return false;
    };
    if current != binding || *ack != expected || call.expired || call.active {
        return false;
    }
    let _peer = ParticipantGate::lock(host, peer).await;
    if host.invisible()
        || !rings::admitted(host, peer).await
        || !held(host, binding.group_id)
            .await
            .is_ok_and(|roster| canonical_roster(&roster) == call.roster)
        || ctx.call_mutes.is_muted(peer, host.clock().now_ms())
        || binding.expires_at_ms <= host.clock().now_ms_i64()
    {
        return false;
    }
    *ack = AckState::Sending;
    true
}

async fn send(host: &HostFriends, binding: &RingBinding) -> bool {
    let peer = &binding.initiator;
    let Some(route) = ring::general_route(host, peer).await else {
        return false;
    };
    let body = DirectBody::RingAck(RingAck {
        offer_seq: binding.seq,
        binding: binding.clone(),
    });
    let Some(bytes) = ring::seal(host, peer, &body).await else {
        return false;
    };
    authorize(host, binding, AckState::Sending).await && route.statement(bytes).await
}

pub(crate) async fn flush(host: &HostFriends) {
    let calls = host.ctx().group_rings.calls.lock().await;
    for call in calls.values() {
        if let Side::Incoming {
            binding,
            ack: AckState::Pending,
        } = &call.side
        {
            schedule(host, binding.clone());
        }
    }
}
