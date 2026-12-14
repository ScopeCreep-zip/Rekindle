//! Shared Host actions for verified group calls.

use std::collections::{HashMap, HashSet};

use rekindle_calls::{
    group_ring::{canonical_roster, check_selection, RingStart},
    CallError,
};
use rekindle_codec::capnp_codec::direct::{
    CallClosed, DirectBody, GroupCallMember, GroupCallParticipantLeft, GroupId, RingBinding,
};
use rekindle_outbox::SIGNALING_T1;
use rekindle_transport::operations::{direct::rings, dm::ring, friend::FriendHost};
use rekindle_types::subscription_events::{CallEvent, SubscriptionEvent};

use super::admission::{fresh, held, participants, roster, storage_error};
use super::lifecycle::{Leg, LegState, LiveCall, Side};
use super::storage;
use crate::host::{
    adapters::{friends::HostFriends, outbox::signaling::Work},
    Host,
};

impl Host {
    /// The caller's current group ring and its selected legs.
    pub async fn group_ring_status(
        &self,
        call_id: Option<&str>,
        group_id: Option<&str>,
    ) -> Option<rekindle_types::dto::group_ring::GroupRingStatus> {
        self.ctx.group_rings.status(call_id, group_id).await
    }

    /// The current held-group call and the action available to this participant.
    pub async fn group_call_snapshot(
        &self,
        call_id: Option<&str>,
        group_id: Option<&str>,
    ) -> Option<rekindle_types::dto::group_ring::GroupRingSnapshot> {
        self.ctx
            .group_rings
            .snapshot(call_id, group_id, self.ctx.clock.now_ms_i64())
            .await
    }

    /// Start an authenticated ring for a held group.
    ///
    /// # Errors
    /// The call fails the group's start policy or cannot be committed.
    pub async fn start_group_ring(
        &self,
        group: GroupId,
        invitees: Vec<String>,
        video: bool,
    ) -> Result<String, CallError> {
        start(
            &HostFriends::of(&self.ctx),
            group,
            invitees,
            u8::from(video),
        )
        .await
    }

    /// Whether the Host currently owns this call.
    pub async fn owns_group_ring(&self, call: &str) -> bool {
        self.ctx.group_rings.calls.lock().await.contains_key(call)
    }

    /// Join an incoming verified call.
    ///
    /// # Errors
    /// The call ended or the incoming invitation is no longer valid.
    pub async fn join_group_ring(&self, call: &str) -> Result<(), CallError> {
        join(&HostFriends::of(&self.ctx), call).await
    }

    /// Decline or end a verified call.
    ///
    /// # Errors
    /// The local call is gone or its terminal work cannot be committed.
    pub async fn end_group_ring(&self, call: &str, decline: bool) -> Result<(), CallError> {
        end(&HostFriends::of(&self.ctx), call, decline).await
    }
}

pub(crate) async fn start(
    host: &HostFriends,
    group: GroupId,
    selected: Vec<String>,
    kind: u8,
) -> Result<String, CallError> {
    let ctx = host.ctx();
    let _membership = ctx.friend_stores.group_membership_gate.lock().await;
    let mut calls = ctx.group_rings.calls.lock().await;
    if calls
        .values()
        .any(|call| call.group == group && (!call.expired || call.active))
    {
        return Err(CallError::GroupCallRefused(
            "a group call is already open".into(),
        ));
    }
    let owner = ctx
        .require_owner()
        .map_err(|_| CallError::IdentityNotLoaded)?;
    let (roster, invitees) = check_selection(roster(host, group).await?, &owner, selected)?;
    let named = participants(host, &owner, &owner, &invitees, &roster)?;
    let roster_wire = canonical_roster(&roster);
    let mut call_nonce = [0; 16];
    host.rng().fill(&mut call_nonce);
    let budget = i64::try_from((SIGNALING_T1 * 64).as_millis()).map_err(|_| storage_error())?;
    let expires = host.clock().now_ms_i64().saturating_add(budget.min(60_000));
    let call_id = RingBinding::committed_call_id(&call_nonce, expires, &group, &owner);
    let start = RingStart {
        group,
        initiator: owner.clone(),
        nonce: call_nonce,
        expires,
        kind,
        roster: roster_wire.clone(),
        invitees: invitees.clone(),
    };
    let mut legs = Vec::new();
    let mut work = Vec::new();
    let mut suppressed = Vec::new();
    for (index, recipient) in invitees.iter().enumerate() {
        let offer = start.offer(index)?;
        let binding = offer.binding.clone();
        let eligible = rings::admitted(host, recipient).await;
        let body = DirectBody::RingOffer(offer);
        if eligible {
            work.push(Work::new(&body).ok_or_else(storage_error)?);
        } else {
            suppressed.push(u8::try_from(index).map_err(|_| storage_error())?);
        }
        legs.push(Leg {
            binding,
            eligible,
            state: LegState::Pending,
        });
    }
    let first = legs.first().ok_or_else(storage_error)?.binding.clone();
    storage::enqueue(host, first, start, work, suppressed).await?;
    calls.insert(
        call_id.clone(),
        LiveCall {
            group,
            initiator: owner,
            expires,
            kind,
            roster: roster_wire,
            participants: named.clone(),
            side: Side::Outgoing(legs),
            joined: HashSet::new(),
            transitions: HashMap::new(),
            active: false,
            expired: false,
        },
    );
    publish(
        host,
        CallEvent::GroupStarted {
            call_id: call_id.clone(),
            kind: kind_name(kind),
            group_id: Some(hex::encode(group)),
            expires_at_ms: expires.try_into().unwrap_or_default(),
            participants: named,
        },
    );
    ctx.group_rings.wake.notify_one();
    Ok(call_id)
}

pub(crate) async fn join(host: &HostFriends, call_id: &str) -> Result<(), CallError> {
    let ctx = host.ctx();
    let _membership = ctx.friend_stores.group_membership_gate.lock().await;
    let mut calls = ctx.group_rings.calls.lock().await;
    let call = calls.get_mut(call_id).ok_or_else(gone)?;
    let Side::Incoming { binding, .. } = &mut call.side else {
        return Err(gone());
    };
    if call.active
        || !fresh(binding, host.clock().now_ms_i64())
        || !rings::admitted(host, &binding.initiator).await
        || canonical_roster(&held(host, call.group).await?) != call.roster
    {
        return Err(gone());
    }
    let body = DirectBody::GroupCallAccept(GroupCallMember {
        transition_seq: super::controls::JOINED,
        call_id: call_id.to_owned(),
        pubkey: binding.recipient.clone(),
    });
    let work = notice(host, call.expires, &call.initiator, &body)?;
    storage::transition(host, &binding.recipient, None, vec![work], Some(binding)).await?;
    call.active = true;
    publish(host, connected(call_id, call.group));
    Ok(())
}

pub(crate) async fn end(host: &HostFriends, call_id: &str, decline: bool) -> Result<(), CallError> {
    let (reply, outcome) = tokio::sync::oneshot::channel();
    let owned = host.clone();
    let call_id = call_id.to_owned();
    host.scope().spawn_or_drop("end group call", async move {
        let _ = reply.send(end_owned(&owned, &call_id, decline).await);
    });
    outcome.await.map_err(|_| gone())?
}

async fn end_owned(host: &HostFriends, call_id: &str, decline: bool) -> Result<(), CallError> {
    let ctx = host.ctx();
    let _membership = ctx.friend_stores.group_membership_gate.lock().await;
    let mut calls = ctx.group_rings.calls.lock().await;
    let call = calls.get(call_id).ok_or_else(gone)?;
    finish(host, call_id, call, decline).await?;
    calls.remove(call_id);
    publish(host, ended(call_id));
    Ok(())
}

pub(super) async fn finish(
    host: &HostFriends,
    call_id: &str,
    call: &LiveCall,
    decline: bool,
) -> Result<(), CallError> {
    match &call.side {
        Side::Outgoing(legs) => {
            let bindings = legs
                .iter()
                .filter(|leg| leg.eligible)
                .map(|leg| leg.binding.clone())
                .collect();
            let mut notices = Vec::new();
            if call.active {
                let body = participant_left(call_id, &call.initiator, super::controls::LEFT);
                for peer in call.transitions.keys() {
                    notices.push(notice(host, call.expires, peer, &body)?);
                }
            }
            storage::cancel(
                host,
                call.initiator.clone(),
                call_id.to_owned(),
                bindings,
                notices,
            )
            .await?;
            host.ctx().outbox.wake_signaling();
        }
        Side::Incoming { binding, .. } => {
            let body = if decline || !call.active {
                DirectBody::GroupCallDecline(CallClosed {
                    call_id: call_id.to_owned(),
                    reason: String::new(),
                })
            } else {
                participant_left(call_id, &binding.recipient, super::controls::LEFT)
            };
            let work = notice(host, call.expires, &call.initiator, &body)?;
            storage::transition(host, &binding.recipient, None, vec![work], Some(binding)).await?;
        }
    }
    Ok(())
}

pub(super) fn participant_left(call_id: &str, participant: &str, seq: u64) -> DirectBody {
    DirectBody::GroupCallParticipantLeft(GroupCallParticipantLeft {
        call_id: call_id.to_owned(),
        participant_pubkey: participant.to_owned(),
        reason: String::new(),
        transition_seq: seq,
    })
}

pub(super) fn notice(
    host: &HostFriends,
    expires: i64,
    peer: &str,
    body: &DirectBody,
) -> Result<Work, CallError> {
    let window = i64::try_from((SIGNALING_T1 * 64).as_millis()).map_err(|_| storage_error())?;
    let deadline = expires.max(host.clock().now_ms_i64().saturating_add(window));
    let owner = host
        .ctx()
        .require_owner()
        .map_err(|_| CallError::IdentityNotLoaded)?;
    Work::control(body, peer, &owner, deadline).ok_or_else(storage_error)
}

pub(in crate::host::adapters) async fn statement(
    host: &HostFriends,
    peer: &str,
    body: &DirectBody,
) -> bool {
    if !rings::admitted(host, peer).await {
        return false;
    }
    let Some(route) = ring::general_route(host, peer).await else {
        return false;
    };
    let Some(bytes) = ring::seal(host, peer, body).await else {
        return false;
    };
    route.statement(bytes).await
}

pub(super) fn publish(host: &HostFriends, event: CallEvent) {
    host.publish(SubscriptionEvent::Call(event));
}

pub(super) fn connected(call: &str, group: GroupId) -> CallEvent {
    CallEvent::Connected {
        call_id: call.to_owned(),
        direct: None,
        group_id: Some(hex::encode(group)),
    }
}

pub(super) fn ended(call: &str) -> CallEvent {
    CallEvent::Ended {
        call_id: call.to_owned(),
        reason: String::new(),
    }
}

pub(super) fn kind_name(kind: u8) -> String {
    if kind == 1 { "video" } else { "audio" }.into()
}

fn gone() -> CallError {
    CallError::InvalidState("the group call is no longer available".into())
}
