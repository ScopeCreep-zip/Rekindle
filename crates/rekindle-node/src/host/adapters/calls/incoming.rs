//! Authenticated application of group ring frames.

use std::collections::HashSet;

use rekindle_calls::group_ring::{
    canonical_roster, check_offer, compete, current_binding, Glare, OfferCheck,
};
use rekindle_calls::CallError;
use rekindle_codec::capnp_codec::direct::{DirectBody, RingAck, RingCancel, RingOffer};
use rekindle_db::repo::group_ring::Recorded;
use rekindle_transport::operations::direct::{
    rings::{self, Disposition},
    Opened,
};
use rekindle_transport::operations::dm::ring;
use rekindle_transport::operations::friend::{FriendHost, ParticipantGate};
use rekindle_types::subscription_events::{CallEvent, NotificationEvent, SubscriptionEvent};

use super::admission::{fresh, held, participants};
use super::lifecycle::{leg_ordinal, LegState, LiveCall, Side};
use super::requests::{connected, ended, finish, kind_name, publish, statement};
use super::storage;
use crate::host::adapters::friends::HostFriends;

pub(crate) async fn receive(host: &HostFriends, opened: &Opened) -> Disposition {
    let ctx = host.ctx();
    let _membership = ctx.friend_stores.group_membership_gate.lock().await;
    let Ok(owner) = ctx.require_owner() else {
        return Disposition::Retry;
    };
    let sender = opened.sender_hex.as_str();
    let result = match &opened.body {
        DirectBody::RingOffer(offer) => offer_received(host, &owner, sender, offer).await,
        DirectBody::RingAck(ack) => ack_received(host, &owner, sender, ack).await,
        DirectBody::RingCancel(cancel) => cancel_received(host, &owner, sender, cancel).await,
        body => return control(host, &owner, sender, body).await,
    };
    let (disposition, outcome) = if result.is_ok() {
        (Disposition::Applied, "handled")
    } else {
        (Disposition::Retry, "apply failed")
    };
    tracing::debug!(operation = ?opened.type_id, outcome, "group ring ingress");
    disposition
}

async fn offer_received(
    host: &HostFriends,
    owner: &str,
    sender: &str,
    offer: &RingOffer,
) -> Result<(), CallError> {
    if !rings::admitted(host, sender).await {
        return Ok(());
    }
    let binding = &offer.binding;
    let roster = match held(host, binding.group_id).await {
        Ok(roster) => roster,
        Err(CallError::NotInGroup(_)) => return Ok(()),
        Err(error) => return Err(error),
    };
    let ctx = host.ctx();
    let now = host.clock().now_ms_i64();
    let scope = check_offer(offer, &roster, sender, owner, now);
    if scope == OfferCheck::Scope
        || ctx.call_mutes.is_muted(sender, host.clock().now_ms())
        || scope == OfferCheck::Expired
    {
        return Ok(());
    }
    let mut calls = ctx.group_rings.calls.lock().await;
    let marker = storage::record(host, binding.clone(), false).await?;
    let id = binding.call_id.as_str();
    match marker {
        Recorded::Rejected | Recorded::Cancelled | Recorded::FreshCancel => return Ok(()),
        Recorded::Claimed => {
            if let Some(call) = calls.get_mut(id) {
                if let Side::Incoming {
                    binding: current,
                    ack_pending,
                } = &mut call.side
                {
                    if current == binding
                        && call.kind == offer.kind
                        && call
                            .participants
                            .iter()
                            .skip(1)
                            .map(|p| &p.public_key)
                            .eq(&offer.invitees)
                    {
                        *ack_pending = true;
                        send_ack(host, call).await;
                    }
                }
            }
            return Ok(());
        }
        Recorded::Fresh => {}
    }
    let glare = calls
        .iter()
        .find(|(_, call)| call.group == binding.group_id && (!call.expired || call.active));
    if let Some((other, call)) = glare {
        let other = other.clone();
        let decision = compete(&other, id);
        if decision == Glare::Keep {
            return Ok(());
        }
        if matches!(&call.side, Side::Outgoing(_)) {
            finish(host, &other, call, false).await?;
        }
        calls.remove(&other);
        publish(host, ended(&other));
        if decision == Glare::CloseBoth {
            return Ok(());
        }
    }
    let named = participants(host, owner, sender, &offer.invitees, &roster)?;
    let event = CallEvent::Incoming {
        call_id: binding.call_id.clone(),
        from: sender.to_owned(),
        display_name: named
            .first()
            .ok_or_else(super::admission::storage_error)?
            .display_name
            .clone(),
        kind: kind_name(offer.kind),
        participants: named.clone(),
        is_group: true,
        expires_at_ms: binding.expires_at_ms.try_into().unwrap_or_default(),
        group_id: Some(hex::encode(binding.group_id)),
    };
    let mut call = LiveCall {
        group: binding.group_id,
        initiator: sender.to_owned(),
        expires: binding.expires_at_ms,
        participants: named,
        roster: offer.roster.clone(),
        kind: offer.kind,
        side: Side::Incoming {
            binding: binding.clone(),
            ack_pending: true,
        },
        joined: HashSet::new(),
        active: false,
        expired: false,
    };
    if ctx.unlock_scope_or_closed().is_closed() || !fresh(binding, host.clock().now_ms_i64()) {
        return Ok(());
    }
    let CallEvent::Incoming {
        display_name,
        kind,
        expires_at_ms,
        ..
    } = &event
    else {
        return Ok(());
    };
    let notice = NotificationEvent::CallIncoming {
        call_id: binding.call_id.clone(),
        from: sender.to_owned(),
        display_name: display_name.clone(),
        kind: kind.clone(),
        expires_at_ms: *expires_at_ms,
        is_group: true,
    };
    publish(host, event);
    host.publish(SubscriptionEvent::Notification(notice));
    send_ack(host, &mut call).await;
    calls.insert(binding.call_id.clone(), call);
    ctx.group_rings.wake.notify_one();
    Ok(())
}

async fn send_ack(host: &HostFriends, call: &mut LiveCall) {
    let Side::Incoming {
        binding,
        ack_pending,
    } = &mut call.side
    else {
        return;
    };
    let peer = binding.initiator.as_str();
    if !*ack_pending
        || host.invisible()
        || !fresh(binding, host.clock().now_ms_i64())
        || host.ctx().call_mutes.is_muted(peer, host.clock().now_ms())
        || !rings::admitted(host, peer).await
    {
        return;
    }
    let Ok(current) = held(host, binding.group_id).await else {
        return;
    };
    if canonical_roster(&current) != call.roster {
        return;
    }
    let body = DirectBody::RingAck(RingAck {
        offer_seq: binding.seq,
        binding: binding.clone(),
    });
    let Some(route) = ring::general_route(host, peer).await else {
        return;
    };
    let _peer = ParticipantGate::lock(host, peer).await;
    if !rings::admitted(host, peer).await {
        return;
    }
    let Some(bytes) = ring::seal(host, peer, &body).await else {
        return;
    };
    if !host.invisible()
        && fresh(binding, host.clock().now_ms_i64())
        && !host.ctx().call_mutes.is_muted(peer, host.clock().now_ms())
        && route.statement(bytes).await
    {
        *ack_pending = false;
    }
}

pub(crate) async fn flush(host: &HostFriends) {
    let ctx = host.ctx();
    let _membership = ctx.friend_stores.group_membership_gate.lock().await;
    let mut calls = ctx.group_rings.calls.lock().await;
    for call in calls.values_mut() {
        send_ack(host, call).await;
    }
}

async fn ack_received(
    host: &HostFriends,
    owner: &str,
    sender: &str,
    ack: &RingAck,
) -> Result<(), CallError> {
    let binding = &ack.binding;
    if owner != binding.initiator
        || sender != binding.recipient
        || ack.offer_seq != binding.seq
        || !fresh(binding, host.clock().now_ms_i64())
        || !rings::admitted(host, sender).await
    {
        return Ok(());
    }
    let mut calls = host.ctx().group_rings.calls.lock().await;
    let Some(call) = calls.get_mut(&binding.call_id) else {
        return Ok(());
    };
    let Side::Outgoing(legs) = &mut call.side else {
        return Ok(());
    };
    let Some(leg) = legs
        .iter_mut()
        .find(|leg| leg.eligible && leg.state == LegState::Pending && leg.binding == *binding)
    else {
        return Ok(());
    };
    if canonical_roster(&held(host, call.group).await?) != call.roster {
        return Ok(());
    }
    storage::discard(host, binding).await?;
    leg.state = LegState::Confirmed;
    let leg_ordinal = leg_ordinal(binding);
    tracing::debug!(
        operation = "ring settlement",
        leg_ordinal,
        outcome = "confirmed"
    );
    publish(
        host,
        CallEvent::GroupRingConfirmed {
            call_id: binding.call_id.clone(),
            group_id: hex::encode(binding.group_id),
            leg_ordinal,
        },
    );
    Ok(())
}

async fn cancel_received(
    host: &HostFriends,
    owner: &str,
    sender: &str,
    cancel: &RingCancel,
) -> Result<(), CallError> {
    let binding = &cancel.binding;
    if sender != binding.initiator
        || owner != binding.recipient
        || !fresh(binding, host.clock().now_ms_i64())
        || !rings::admitted(host, sender).await
    {
        return Ok(());
    }
    let roster = match held(host, binding.group_id).await {
        Ok(roster) => roster,
        Err(CallError::NotInGroup(_)) => return Ok(()),
        Err(error) => return Err(error),
    };
    if !current_binding(binding, &roster) {
        return Ok(());
    }
    let mut calls = host.ctx().group_rings.calls.lock().await;
    if !matches!(
        storage::record(host, binding.clone(), true).await?,
        Recorded::Cancelled | Recorded::FreshCancel
    ) {
        return Ok(());
    }
    host.ctx().group_rings.wake.notify_one();
    let id = binding.call_id.as_str();
    if calls.get(id).is_some_and(
        |call| matches!(&call.side, Side::Incoming { binding: current, .. } if current == binding),
    ) {
        calls.remove(id);
        publish(host, ended(id));
    }
    Ok(())
}

enum Signal<'a> {
    Accept(&'a str),
    Decline,
    Joined(&'a str),
    Left(&'a str),
}

async fn control(host: &HostFriends, owner: &str, sender: &str, body: &DirectBody) -> Disposition {
    let (id, signal) = match body {
        DirectBody::GroupCallAccept(member) => (&member.call_id, Signal::Accept(&member.pubkey)),
        DirectBody::GroupCallDecline(closed) => (&closed.call_id, Signal::Decline),
        DirectBody::GroupCallParticipantJoined(member) => {
            (&member.call_id, Signal::Joined(&member.pubkey))
        }
        DirectBody::GroupCallParticipantLeft(left) => {
            (&left.call_id, Signal::Left(&left.participant_pubkey))
        }
        _ => return Disposition::Unowned,
    };
    let mut calls = host.ctx().group_rings.calls.lock().await;
    let Some(call) = calls.get_mut(id) else {
        return Disposition::Unowned;
    };
    if !rings::admitted(host, sender).await
        || !call.participants.iter().any(|row| row.public_key == sender)
        || !held(host, call.group)
            .await
            .is_ok_and(|roster| canonical_roster(&roster) == call.roster)
    {
        return Disposition::Applied;
    }
    match signal {
        Signal::Accept(member)
            if member == sender
                && call.initiator == owner
                && call.expires > host.clock().now_ms_i64() =>
        {
            let Side::Outgoing(legs) = &call.side else {
                return Disposition::Applied;
            };
            if !legs.iter().any(|leg| {
                leg.eligible && leg.state != LegState::Withdrawn && leg.binding.recipient == sender
            }) || !call.joined.insert(sender.to_owned())
            {
                return Disposition::Applied;
            }
            if !call.active {
                call.active = true;
                publish(host, connected(id, call.group));
            }
            joined(host, id, sender);
            let announcement = DirectBody::GroupCallParticipantJoined(
                rekindle_codec::capnp_codec::direct::GroupCallMember {
                    call_id: id.clone(),
                    pubkey: sender.to_owned(),
                },
            );
            for peer in call.joined.iter().filter(|peer| peer.as_str() != sender) {
                statement(host, peer, &announcement).await;
            }
        }
        Signal::Decline if call.initiator == owner => {
            if let Side::Outgoing(legs) = &mut call.side {
                if let Some(leg) = legs.iter_mut().find(|leg| leg.binding.recipient == sender) {
                    if storage::discard(host, &leg.binding).await.is_err() {
                        return Disposition::Retry;
                    }
                    leg.state = LegState::Withdrawn;
                    call.joined.remove(sender);
                    left(host, id, sender);
                }
            }
        }
        Signal::Joined(member) if sender == call.initiator && call.active => {
            if call.participants.iter().any(|row| row.public_key == member)
                && call.joined.insert(member.to_owned())
            {
                joined(host, id, member);
            }
        }
        Signal::Left(member) if member == sender => {
            if sender == call.initiator {
                calls.remove(id);
                publish(host, ended(id));
            } else if call.joined.remove(sender) {
                left(host, id, sender);
            }
        }
        _ => {}
    }
    Disposition::Applied
}

fn joined(host: &HostFriends, id: &str, peer: &str) {
    publish(
        host,
        CallEvent::ParticipantJoined {
            call_id: id.to_owned(),
            participant_pubkey: peer.to_owned(),
        },
    );
}

fn left(host: &HostFriends, id: &str, peer: &str) {
    publish(
        host,
        CallEvent::ParticipantLeft {
            call_id: id.to_owned(),
            participant_pubkey: peer.to_owned(),
            reason: String::new(),
        },
    );
}
