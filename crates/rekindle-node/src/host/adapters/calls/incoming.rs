//! Authenticated application of group ring frames.

use std::collections::{HashMap, HashSet};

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
use rekindle_transport::operations::friend::{FriendHost, ParticipantGate};
use rekindle_types::group_dm::GroupDmRosterMember;
use rekindle_types::subscription_events::{CallEvent, NotificationEvent, SubscriptionEvent};

use super::acks::{self, AckState};
use super::admission::{fresh, held, participants};
use super::controls::{self, confirm};
use super::lifecycle::{leg_ordinal, LegState, LiveCall, Side};
use super::requests::{ended, finish, kind_name, publish};
use super::storage;
use crate::host::adapters::friends::HostFriends;

/// Log why an offer ended here, then return from the handler.
macro_rules! skip {
    ($outcome:expr) => {{
        let outcome: &'static str = $outcome;
        tracing::debug!(operation = "ring offer", outcome);
        return Ok(());
    }};
}

/// Log why an acknowledgement was not applied, then return from the handler.
macro_rules! drop_ack {
    ($outcome:expr) => {{
        tracing::debug!(operation = "ring ack received", outcome = $outcome);
        return Ok(());
    }};
}

pub(crate) async fn receive(host: &HostFriends, opened: &Opened, received_at: i64) -> Disposition {
    let ctx = host.ctx();
    let _membership = ctx.friend_stores.group_membership_gate.lock().await;
    let Ok(owner) = ctx.require_owner() else {
        return Disposition::Retry;
    };
    let sender = opened.sender_hex.as_str();
    let result = match &opened.body {
        DirectBody::RingOffer(offer) => {
            offer_received(host, &owner, sender, offer, received_at).await
        }
        DirectBody::RingAck(ack) => ack_received(host, &owner, sender, ack).await,
        DirectBody::RingCancel(cancel) => cancel_received(host, &owner, sender, cancel).await,
        body => return controls::receive(host, &owner, sender, body, received_at).await,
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
    received_at: i64,
) -> Result<(), CallError> {
    if !rings::admitted(host, sender).await {
        skip!("not admitted");
    }
    let binding = &offer.binding;
    let roster = match held(host, binding.group_id).await {
        Ok(roster) => roster,
        Err(CallError::NotInGroup(_)) => skip!("not in group"),
        Err(error) => return Err(error),
    };
    let ctx = host.ctx();
    let scope = check_offer(offer, &roster, sender, owner, received_at);
    if scope != OfferCheck::Current {
        skip!(scope_label(offer, &roster, sender, owner, &scope));
    }
    if ctx.call_mutes.is_muted(sender, host.clock().now_ms()) {
        skip!("muted");
    }
    let mut calls = ctx.group_rings.calls.lock().await;
    let marker = storage::record(host, binding.clone(), false).await?;
    if let Some(outcome) = terminal(&marker) {
        skip!(outcome);
    }
    let _peer = ParticipantGate::lock(host, sender).await;
    let recheck = if ctx.unlock_scope_or_closed().is_closed() {
        Some("locked")
    } else if binding.expires_at_ms <= host.clock().now_ms_i64() {
        Some("deadline passed")
    } else if ctx.call_mutes.is_muted(sender, host.clock().now_ms()) {
        Some("muted")
    } else if !rings::admitted(host, sender).await {
        Some("not admitted")
    } else {
        None
    };
    if let Some(outcome) = recheck {
        skip!(outcome);
    }
    let roster = match held(host, binding.group_id).await {
        Ok(roster) => {
            let scope = check_offer(offer, &roster, sender, owner, received_at);
            if scope != OfferCheck::Current {
                skip!(scope_label(offer, &roster, sender, owner, &scope));
            }
            roster
        }
        Err(CallError::NotInGroup(_)) => skip!("not in group"),
        Err(error) => return Err(error),
    };
    if let Some(outcome) = terminal(&marker) {
        skip!(outcome);
    }
    let id = binding.call_id.as_str();
    if let Some(call) = calls.get_mut(id) {
        if let Side::Incoming {
            binding: current,
            ack,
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
                && *ack != AckState::Sending
            {
                if marker != Recorded::Presented {
                    storage::present(host, binding).await?;
                }
                *ack = AckState::Pending;
                acks::schedule(host, binding.clone());
                skip!("ack rescheduled");
            }
            skip!(if *ack == AckState::Sending {
                "ack in flight"
            } else {
                "call differs"
            });
        }
    }
    if marker == Recorded::Presented {
        skip!("already presented");
    }
    let glare = calls
        .iter()
        .find(|(_, call)| call.group == binding.group_id && (!call.expired || call.active));
    if let Some((other, call)) = glare {
        let other = other.clone();
        let decision = compete(&other, id);
        if decision == Glare::Keep {
            skip!("glare keep");
        }
        if matches!(&call.side, Side::Outgoing(_)) {
            finish(host, &other, call, false).await?;
        } else {
            storage::retire(host, owner, &other, Vec::new()).await?;
        }
        if calls.remove(&other).is_some() {
            publish(host, ended(&other));
        }
        if decision == Glare::CloseBoth {
            skip!("glare close both");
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
    let call = LiveCall {
        group: binding.group_id,
        initiator: sender.to_owned(),
        expires: binding.expires_at_ms,
        participants: named,
        roster: offer.roster.clone(),
        kind: offer.kind,
        side: Side::Incoming {
            binding: binding.clone(),
            ack: AckState::Unmarked,
        },
        joined: HashSet::new(),
        transitions: HashMap::new(),
        active: false,
        expired: false,
    };
    if ctx.unlock_scope_or_closed().is_closed() {
        skip!("locked");
    }
    if binding.expires_at_ms <= host.clock().now_ms_i64() {
        skip!("deadline passed");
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
    if ctx
        .journal
        .publish_to_live(SubscriptionEvent::Call(event))
        .await
        == 0
    {
        skip!("no live frontend");
    }
    let mut call = call;
    let presented = storage::present(host, binding).await;
    if presented.is_ok() {
        call.side = Side::Incoming {
            binding: binding.clone(),
            ack: AckState::Pending,
        };
    }
    calls.insert(binding.call_id.clone(), call);
    host.publish(SubscriptionEvent::Notification(notice));
    ctx.group_rings.wake.notify_one();
    presented?;
    acks::schedule(host, binding.clone());
    skip!("presented")
}

fn terminal(marker: &Recorded) -> Option<&'static str> {
    match marker {
        Recorded::Rejected => Some("rejected"),
        Recorded::Cancelled | Recorded::FreshCancel => Some("cancelled"),
        _ => None,
    }
}

/// Which part of the offer's scope differs from the held roster.
fn scope_label(
    offer: &RingOffer,
    roster: &[GroupDmRosterMember],
    sender: &str,
    owner: &str,
    scope: &OfferCheck,
) -> &'static str {
    let binding = &offer.binding;
    let generation = |identity: &str| {
        roster
            .iter()
            .find(|row| row.identity == identity)
            .map(|row| row.membership_generation)
    };
    let held = canonical_roster(roster);
    if *scope == OfferCheck::Expired {
        "outside window"
    } else if sender != binding.initiator || owner != binding.recipient {
        "roles differ"
    } else if generation(&binding.initiator) != Some(binding.initiator_generation) {
        "initiator generation differs"
    } else if generation(&binding.recipient) != Some(binding.recipient_generation) {
        "recipient generation differs"
    } else if offer.roster.len() > held.len() {
        "caller roster larger"
    } else if offer.roster.len() < held.len() {
        "callee roster larger"
    } else if offer
        .roster
        .iter()
        .map(|m| &m.identity)
        .ne(held.iter().map(|m| &m.identity))
    {
        "roster members differ"
    } else {
        "roster generations differ"
    }
}

async fn ack_received(
    host: &HostFriends,
    owner: &str,
    sender: &str,
    ack: &RingAck,
) -> Result<(), CallError> {
    let binding = &ack.binding;
    if owner != binding.initiator || sender != binding.recipient {
        drop_ack!("roles differ");
    }
    if ack.offer_seq != binding.seq {
        drop_ack!("seq differs");
    }
    if !fresh(binding, host.clock().now_ms_i64()) {
        drop_ack!("not fresh");
    }
    if !rings::admitted(host, sender).await {
        drop_ack!("not admitted");
    }
    let mut calls = host.ctx().group_rings.calls.lock().await;
    let Some(call) = calls.get_mut(&binding.call_id) else {
        drop_ack!("no call");
    };
    let Side::Outgoing(legs) = &mut call.side else {
        drop_ack!("not outgoing");
    };
    let Some(leg) = legs
        .iter_mut()
        .find(|leg| leg.eligible && leg.state == LegState::Pending && leg.binding == *binding)
    else {
        drop_ack!("no pending leg");
    };
    if canonical_roster(&held(host, call.group).await?) != call.roster {
        drop_ack!("roster changed");
    }
    if !storage::discard(host, binding).await? {
        drop_ack!("leg work gone");
    }
    tracing::debug!(
        operation = "ring settlement",
        leg_ordinal = leg_ordinal(binding),
        outcome = "confirmed"
    );
    confirm(host, leg);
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
