//! Explicit group call actions and participant announcements.

use rekindle_calls::group_ring::canonical_roster;
use rekindle_codec::capnp_codec::direct::{DirectBody, GroupCallMember};
use rekindle_transport::operations::{
    direct::rings::{self, Disposition},
    friend::FriendHost,
};
use rekindle_types::subscription_events::CallEvent;

use super::admission::held;
use super::lifecycle::{leg_ordinal, Leg, LegState, Side};
use super::requests::{connected, ended, participant_left, publish, statement};
use super::storage;
use crate::host::adapters::friends::HostFriends;

#[derive(Clone, Copy)]
enum Signal<'a> {
    Accept(&'a str),
    Decline,
    Joined(&'a str),
    Left(&'a str),
}

pub(super) async fn receive(
    host: &HostFriends,
    owner: &str,
    sender: &str,
    body: &DirectBody,
) -> Disposition {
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
            let Side::Outgoing(legs) = &mut call.side else {
                return Disposition::Applied;
            };
            let Some(leg) = legs.iter_mut().find(|leg| {
                leg.eligible
                    && matches!(leg.state, LegState::Pending | LegState::Confirmed)
                    && leg.binding.recipient == sender
            }) else {
                return Disposition::Applied;
            };
            if call.joined.contains(sender) {
                return Disposition::Applied;
            }
            if leg.state == LegState::Pending {
                match storage::discard(host, &leg.binding).await {
                    Ok(_) => confirm(host, leg),
                    Err(_) => return Disposition::Retry,
                }
            }
            if !call.active {
                call.active = true;
                publish(host, connected(id, call.group));
            }
            let mut notices = Vec::new();
            for peer in &call.joined {
                notices.push((peer.clone(), joined_statement(id, sender)));
                notices.push((sender.to_owned(), joined_statement(id, peer)));
            }
            call.joined.insert(sender.to_owned());
            joined(host, id, sender);
            announce(host, notices);
        }
        Signal::Decline | Signal::Left(_) if call.initiator == owner => {
            if matches!(signal, Signal::Left(member) if member != sender || !call.joined.contains(member))
            {
                return Disposition::Applied;
            }
            let Side::Outgoing(legs) = &mut call.side else {
                return Disposition::Applied;
            };
            if let Some(leg) = legs.iter_mut().find(|leg| {
                leg.eligible
                    && matches!(leg.state, LegState::Pending | LegState::Confirmed)
                    && leg.binding.recipient == sender
            }) {
                if storage::discard(host, &leg.binding).await.is_err() {
                    return Disposition::Retry;
                }
                leg.state = LegState::Withdrawn;
                publish(
                    host,
                    CallEvent::GroupRingWithdrawn {
                        call_id: id.clone(),
                        group_id: hex::encode(call.group),
                        leg_ordinal: leg_ordinal(&leg.binding),
                    },
                );
                let was_joined = call.joined.remove(sender);
                left(host, id, sender);
                if was_joined {
                    call.departed.insert(sender.to_owned());
                    let notices = call
                        .joined
                        .iter()
                        .map(|peer| (peer.clone(), participant_left(id, sender)))
                        .collect();
                    announce(host, notices);
                }
            }
        }
        Signal::Joined(member) if sender == call.initiator && call.active => {
            if member != owner
                && !call.departed.contains(member)
                && call.participants.iter().any(|row| row.public_key == member)
                && call.joined.insert(member.to_owned())
            {
                joined(host, id, member);
            }
        }
        Signal::Left(member) if sender == call.initiator => {
            if member == sender {
                calls.remove(id);
                publish(host, ended(id));
            } else if call.active
                && member != owner
                && call.participants.iter().any(|row| row.public_key == member)
            {
                call.departed.insert(member.to_owned());
                if call.joined.remove(member) {
                    left(host, id, member);
                }
            }
        }
        _ => {}
    }
    Disposition::Applied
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
        call_id: id.to_owned(),
        pubkey: peer.to_owned(),
    })
}

fn announce(host: &HostFriends, notices: Vec<(String, DirectBody)>) {
    for (peer, notice) in notices {
        let owned = host.clone();
        host.scope()
            .spawn_or_drop("group call participant", async move {
                statement(&owned, &peer, &notice).await;
            });
    }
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
