//! The in-memory state of verified group calls.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use rekindle_calls::{
    group_ring::{canonical_roster, RingStart},
    CallError,
};
use rekindle_codec::capnp_codec::direct::{
    DirectBody, GroupId, RingBinding, RingOffer, RingRosterMember,
};
use rekindle_db::repo::{group_ring, outbox};
use rekindle_transport::operations::{direct::rings, friend::FriendHost};
use rekindle_types::dto::group_ring::{
    GroupCallControl, GroupRingLeg, GroupRingSnapshot, GroupRingStatus,
};
use rekindle_types::subscription_events::{CallEvent, CallParticipant};
use tokio::sync::{Mutex, Notify};
use tokio_util::sync::CancellationToken;

use super::acks::AckState;
use super::admission::{held, participants, storage_error};
use super::requests::{ended, kind_name, publish};
use super::storage;
use crate::host::adapters::{friends::HostFriends, outbox::signaling::decode};

#[derive(Default)]
pub(crate) struct HostCalls {
    pub(super) calls: Mutex<HashMap<String, LiveCall>>,
    pub(crate) wake: Notify,
    pub(crate) ack_permits: super::ack_permits::AckPermits,
}

impl HostCalls {
    pub(crate) async fn is_live(&self, call: &str) -> bool {
        self.calls.lock().await.contains_key(call)
    }

    pub(crate) async fn clear(&self) {
        let mut calls = self.calls.lock().await;
        self.ack_permits.revoke_all();
        calls.clear();
    }

    pub(crate) async fn status(
        &self,
        call_id: Option<&str>,
        group_id: Option<&str>,
    ) -> Option<GroupRingStatus> {
        let calls = self.calls.lock().await;
        let (id, call) = calls
            .iter()
            .filter(|(id, call)| {
                call_id.is_none_or(|wanted| *id == wanted)
                    && group_id.is_none_or(|wanted| hex::encode(call.group) == wanted)
                    && matches!(&call.side, Side::Outgoing(_))
            })
            .max_by_key(|(_, call)| call.expires)?;
        ring_status(id, call)
    }

    pub(crate) async fn snapshot(
        &self,
        call_id: Option<&str>,
        group_id: Option<&str>,
        now: i64,
    ) -> Option<GroupRingSnapshot> {
        let calls = self.calls.lock().await;
        let (id, call) = calls
            .iter()
            .filter(|(id, call)| {
                call_id.is_none_or(|wanted| *id == wanted)
                    && group_id.is_none_or(|wanted| hex::encode(call.group) == wanted)
            })
            .max_by_key(|(_, call)| (call.active || call.expires > now, call.expires))?;
        let control = if call.active {
            Some(GroupCallControl::Leave)
        } else {
            match call.side {
                Side::Incoming { .. } if call.expires > now => Some(GroupCallControl::Join),
                Side::Incoming { .. } => None,
                Side::Outgoing(_) => Some(GroupCallControl::Cancel),
            }
        };
        Some(GroupRingSnapshot {
            call_id: id.clone(),
            control,
            ring: ring_status(id, call),
        })
    }
}

fn ring_status(id: &str, call: &LiveCall) -> Option<GroupRingStatus> {
    let Side::Outgoing(legs) = &call.side else {
        return None;
    };
    let mut legs: Vec<_> = legs
        .iter()
        .filter_map(|leg| {
            let ordinal = leg_ordinal(&leg.binding);
            let participant = call.participants.get(usize::from(ordinal) + 1)?;
            Some(GroupRingLeg {
                ordinal,
                display_name: participant.display_name.clone(),
                state: leg.state,
            })
        })
        .collect();
    legs.sort_unstable_by_key(|leg| leg.ordinal);
    Some(GroupRingStatus {
        call_id: id.to_owned(),
        group_id: hex::encode(call.group),
        kind: kind_name(call.kind),
        expires_at_ms: call.expires,
        legs,
    })
}

pub(super) struct LiveCall {
    pub(super) group: GroupId,
    pub(super) initiator: String,
    pub(super) expires: i64,
    pub(super) kind: u8,
    pub(super) roster: Vec<RingRosterMember>,
    pub(super) participants: Vec<CallParticipant>,
    pub(super) side: Side,
    pub(super) joined: HashSet<String>,
    pub(super) transitions: HashMap<String, u64>,
    pub(super) active: bool,
    pub(super) expired: bool,
}

pub(super) enum Side {
    Outgoing(Vec<Leg>),
    Incoming { binding: RingBinding, ack: AckState },
}

pub(super) struct Leg {
    pub(super) binding: RingBinding,
    pub(super) eligible: bool,
    pub(super) state: LegState,
}

pub(super) use rekindle_types::dto::group_ring::GroupRingLegState as LegState;

pub(crate) async fn restore(host: &HostFriends, owner: &str) -> Result<(), CallError> {
    let db = host.db().map_err(|_| storage_error())?;
    let local = owner.to_owned();
    let now = host.clock().now_ms_i64();
    let (rows, suppressed) = db
        .call(move |conn| {
            Ok((
                outbox::prefix_rows(conn, &local, "signaling:")?,
                group_ring::suppressed::load(conn, &local, now)?,
            ))
        })
        .await
        .map_err(|_| storage_error())?;
    let mut calls = host.ctx().group_rings.calls.lock().await;
    let mut closed = HashSet::new();
    let mut sending = Vec::new();
    for row in rows.into_iter().filter(|row| row.deadline > now) {
        match decode(&row.payload) {
            Some(DirectBody::RingCancel(cancel)) => {
                closed.insert(cancel.binding.call_id);
            }
            Some(DirectBody::RingOffer(offer)) if offer.binding.expires_at_ms == row.deadline => {
                sending.push((offer, true));
            }
            _ => {}
        }
    }
    for (ring, leg) in suppressed {
        if closed.contains(&ring.call) {
            storage::clear_suppressed(host, owner, &ring.call).await?;
        } else if let Some(offer) = restore_suppressed(host, owner, ring, leg).await? {
            sending.push((offer, false));
        }
    }
    for (offer, eligible) in sending {
        let binding = offer.binding;
        if binding.initiator != owner {
            continue;
        }
        if closed.contains(&binding.call_id) {
            storage::clear_suppressed(host, owner, &binding.call_id).await?;
            continue;
        }
        let roster = match held(host, binding.group_id).await {
            Ok(roster) if canonical_roster(&roster) == offer.roster => roster,
            Ok(_) | Err(CallError::NotInGroup(_)) => {
                storage::clear_suppressed(host, owner, &binding.call_id).await?;
                continue;
            }
            Err(error) => return Err(error),
        };
        let call_id = binding.call_id.clone();
        let named = participants(host, owner, owner, &offer.invitees, &roster)?;
        let call = calls.entry(call_id).or_insert_with(|| LiveCall {
            group: binding.group_id,
            initiator: owner.to_owned(),
            expires: binding.expires_at_ms,
            kind: offer.kind,
            roster: offer.roster,
            participants: named,
            side: Side::Outgoing(Vec::new()),
            joined: HashSet::new(),
            transitions: HashMap::new(),
            active: false,
            expired: false,
        });
        if let Side::Outgoing(legs) = &mut call.side {
            legs.push(Leg {
                binding,
                eligible,
                state: LegState::Pending,
            });
        }
    }
    host.ctx().skin.signals.poke();
    Ok(())
}

async fn restore_suppressed(
    host: &HostFriends,
    owner: &str,
    ring: group_ring::suppressed::SuppressedRing,
    leg: u8,
) -> Result<Option<RingOffer>, CallError> {
    let roster = match held(host, ring.group).await {
        Ok(roster) => canonical_roster(&roster),
        Err(CallError::NotInGroup(_)) => Vec::new(),
        Err(error) => return Err(error),
    };
    if storage::roster_digest(&roster) != ring.roster_digest {
        storage::clear_suppressed(host, owner, &ring.call).await?;
        return Ok(None);
    }
    let start = RingStart {
        group: ring.group,
        initiator: owner.to_owned(),
        nonce: ring.nonce,
        expires: ring.expires,
        kind: ring.kind,
        invitees: serde_json::from_str(&ring.selection).map_err(|_| storage_error())?,
        roster,
    };
    let offer = start.offer(usize::from(leg))?;
    if offer.binding.call_id != ring.call {
        return Err(storage_error());
    }
    Ok(Some(offer))
}

pub(crate) async fn run(host: HostFriends, stop: CancellationToken) {
    loop {
        let wake = host.ctx().group_rings.wake.notified();
        let next = expire_due(&host).await;
        let delay = async {
            if let Some(next) = next {
                let ms = next.saturating_sub(host.clock().now_ms_i64()).max(0);
                tokio::time::sleep(Duration::from_millis(ms.try_into().unwrap_or_default())).await;
            } else {
                std::future::pending::<()>().await;
            }
        };
        tokio::select! {
            biased;
            () = stop.cancelled() => return,
            () = wake => {}
            () = delay => {}
        }
    }
}

async fn expire_due(host: &HostFriends) -> Option<i64> {
    let ctx = host.ctx();
    let _membership = ctx.friend_stores.group_membership_gate.lock().await;
    let mut calls = ctx.group_rings.calls.lock().await;
    let now = host.clock().now_ms_i64();
    let mut remove = Vec::new();
    let mut next = None::<i64>;
    for (id, call) in &mut *calls {
        let current = held(host, call.group).await;
        let changed = match current {
            Ok(roster) => canonical_roster(&roster) != call.roster,
            Err(CallError::NotInGroup(_)) => true,
            Err(_) => false,
        };
        if changed {
            remove.push(id.clone());
            continue;
        }
        if let Side::Incoming { binding, .. } = &call.side {
            if !rings::admitted(host, &binding.initiator).await
                || (!call.active && call.expires <= now)
            {
                remove.push(id.clone());
                continue;
            }
        }
        if call.expires > now {
            next = Some(next.map_or(call.expires, |old| old.min(call.expires)));
        } else if !call.expired {
            if let Side::Outgoing(legs) = &mut call.side {
                for leg in legs.iter_mut().filter(|leg| leg.state == LegState::Pending) {
                    let _ = storage::discard(host, &leg.binding).await;
                    leg.state = LegState::NotReached;
                    publish(
                        host,
                        CallEvent::GroupRingNotReached {
                            call_id: id.clone(),
                            group_id: hex::encode(call.group),
                            leg_ordinal: leg_ordinal(&leg.binding),
                        },
                    );
                }
            }
            call.expired = true;
        }
    }
    if let Ok(owner) = ctx.require_owner() {
        for id in remove {
            if storage::retire(host, &owner, &id, Vec::new())
                .await
                .is_err()
            {
                let retry = now.saturating_add(1_000);
                next = Some(next.map_or(retry, |previous| previous.min(retry)));
                continue;
            }
            calls.remove(&id);
            publish(host, ended(&id));
        }
    }
    let (Ok(db), Ok(owner)) = (host.db(), ctx.require_owner()) else {
        return next;
    };
    let stored = db
        .call(move |conn| {
            group_ring::prune(conn, &owner, now)?;
            group_ring::quota::prune(
                conn,
                &owner,
                now.saturating_sub(rekindle_calls::group_ring::quota::GROUP_RING_QUOTA_WINDOW_MS),
            )?;
            group_ring::next_prune(
                conn,
                &owner,
                rekindle_calls::group_ring::quota::GROUP_RING_QUOTA_WINDOW_MS,
            )
        })
        .await
        .unwrap_or_else(|_| Some(now.saturating_add(1_000)));
    next.into_iter().chain(stored).min()
}

pub(super) fn leg_ordinal(binding: &RingBinding) -> u8 {
    u8::try_from(binding.seq.saturating_sub(1)).unwrap_or_default()
}
