//! Explicit group call actions and participant announcements.

use std::time::Duration;

use rekindle_calls::{group_ring::canonical_roster, CallError};
use rekindle_codec::capnp_codec::direct::{DirectBody, GroupCallMember};
use rekindle_outbox::SIGNALING_T2;
use rekindle_transport::operations::direct::rings::{self, Disposition};
use rekindle_types::subscription_events::CallEvent;

use super::admission::held;
use super::lifecycle::{leg_ordinal, Leg, LegState, LiveCall, Side};
use super::requests::{connected, ended, notice, participant_left, publish};
use super::storage;
use crate::host::adapters::friends::HostFriends;

pub(super) const JOINED: u64 = 1;
pub(super) const LEFT: u64 = 2;

#[derive(Clone, Copy)]
enum Signal<'a> {
    Accept(&'a GroupCallMember),
    Decline,
    Joined(&'a str, u64),
    Left(&'a str, u64),
}

pub(super) async fn receive(
    host: &HostFriends,
    owner: &str,
    sender: &str,
    body: &DirectBody,
    received_at: i64,
) -> Disposition {
    let (id, signal) = match body {
        DirectBody::GroupCallAccept(member) => (&member.call_id, Signal::Accept(member)),
        DirectBody::GroupCallDecline(closed) => (&closed.call_id, Signal::Decline),
        DirectBody::GroupCallParticipantJoined(member) => (
            &member.call_id,
            Signal::Joined(&member.pubkey, member.transition_seq),
        ),
        DirectBody::GroupCallParticipantLeft(left) => (
            &left.call_id,
            Signal::Left(&left.participant_pubkey, left.transition_seq),
        ),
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

    let outcome = if call.initiator == owner {
        let accept_in_time = received_at <= call.expires
            || Duration::from_millis(received_at.abs_diff(call.expires)) < SIGNALING_T2;
        match signal {
            Signal::Accept(member)
                if member.transition_seq == JOINED && member.pubkey == sender && accept_in_time =>
            {
                transition(host, id, call, sender, JOINED).await
            }
            Signal::Left(member, LEFT) if member == sender => {
                transition(host, id, call, sender, LEFT).await
            }
            Signal::Decline => transition(host, id, call, sender, LEFT).await,
            _ => Ok(()),
        }
    } else if sender == call.initiator {
        match signal {
            Signal::Joined(member, JOINED) => {
                apply_relay(host, id, call, owner, member, JOINED);
                Ok(())
            }
            Signal::Left(member, LEFT) if member == sender => {
                if let Err(error) = storage::retire(host, owner, id, Vec::new()).await {
                    Err(error)
                } else {
                    calls.remove(id);
                    publish(host, ended(id));
                    Ok(())
                }
            }
            Signal::Left(member, LEFT) => {
                apply_relay(host, id, call, owner, member, LEFT);
                Ok(())
            }
            _ => Ok(()),
        }
    } else {
        Ok(())
    };
    if outcome.is_ok() {
        Disposition::Applied
    } else {
        Disposition::Retry
    }
}

async fn transition(
    host: &HostFriends,
    id: &str,
    call: &mut LiveCall,
    member: &str,
    seq: u64,
) -> Result<(), CallError> {
    if !is_newer(call, member, seq) {
        return Ok(());
    }
    let Side::Outgoing(legs) = &call.side else {
        return Ok(());
    };
    let Some(index) = legs.iter().position(|leg| {
        leg.eligible
            && leg.binding.recipient == member
            && (seq == LEFT
                || matches!(
                    leg.state,
                    LegState::Pending | LegState::Confirmed | LegState::NotReached
                ))
    }) else {
        return Ok(());
    };

    let body = if seq == JOINED {
        joined_statement(id, member)
    } else {
        participant_left(id, member, seq)
    };
    let mut notices = Vec::new();
    for peer in call.joined.iter().filter(|peer| *peer != member) {
        notices.push(notice(host, call, peer, &body)?);
        if seq == JOINED {
            notices.push(notice(host, call, member, &joined_statement(id, peer))?);
        }
    }
    storage::transition(host, &call.initiator, &legs[index].binding, notices).await?;
    let Side::Outgoing(legs) = &mut call.side else {
        unreachable!("the outgoing side is unchanged");
    };
    let leg = &mut legs[index];

    if seq == JOINED {
        if leg.state != LegState::Confirmed {
            confirm(host, leg);
        }
        if !call.active {
            call.active = true;
            publish(host, connected(id, call.group));
        }
    } else {
        leg.state = LegState::Withdrawn;
        publish(
            host,
            CallEvent::GroupRingWithdrawn {
                call_id: id.to_owned(),
                group_id: hex::encode(call.group),
                leg_ordinal: leg_ordinal(&leg.binding),
            },
        );
    }
    apply_transition(host, id, call, member, seq);
    Ok(())
}

fn apply_relay(
    host: &HostFriends,
    id: &str,
    call: &mut LiveCall,
    owner: &str,
    member: &str,
    seq: u64,
) {
    if call.active
        && member != owner
        && is_newer(call, member, seq)
        && call.participants.iter().any(|row| row.public_key == member)
    {
        apply_transition(host, id, call, member, seq);
    }
}

fn is_newer(call: &LiveCall, member: &str, seq: u64) -> bool {
    call.transitions
        .get(member)
        .is_none_or(|previous| seq > *previous)
}

fn apply_transition(host: &HostFriends, id: &str, call: &mut LiveCall, member: &str, seq: u64) {
    call.transitions.insert(member.to_owned(), seq);
    let event = if seq == JOINED {
        call.joined.insert(member.to_owned());
        CallEvent::ParticipantJoined {
            call_id: id.to_owned(),
            participant_pubkey: member.to_owned(),
        }
    } else {
        call.joined.remove(member);
        CallEvent::ParticipantLeft {
            call_id: id.to_owned(),
            participant_pubkey: member.to_owned(),
            reason: String::new(),
        }
    };
    publish(host, event);
}

pub(super) fn confirm(host: &HostFriends, leg: &mut Leg) {
    leg.state = LegState::Confirmed;
    let binding = &leg.binding;
    publish(
        host,
        CallEvent::GroupRingConfirmed {
            call_id: binding.call_id.clone(),
            group_id: hex::encode(binding.group_id),
            leg_ordinal: leg_ordinal(binding),
        },
    );
}

fn joined_statement(id: &str, peer: &str) -> DirectBody {
    DirectBody::GroupCallParticipantJoined(GroupCallMember {
        joined_at_ms: 0,
        call_id: id.to_owned(),
        pubkey: peer.to_owned(),
        transition_seq: JOINED,
    })
}
