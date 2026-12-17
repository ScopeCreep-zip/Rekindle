//! Ring claims, fresh-start reservations and outgoing work.

use rekindle_calls::group_ring::{quota, RingStart};
use rekindle_calls::CallError;
use rekindle_codec::capnp_codec::direct::{
    DirectBody, GroupCallMember, RingAck, RingBinding, RingRosterMember,
};
use rekindle_db::repo::group_ring::{
    self, quota as ledger, suppressed::SuppressedRing, Recorded, RingReplayClaim,
};
use rekindle_db::repo::{outbox, outbox::signaling};
use rekindle_transport::operations::friend::FriendHost;

use super::admission::storage_error;
use crate::host::adapters::{
    friends::HostFriends,
    outbox::signaling::{job_id, ControlScope, Work},
};

pub(super) async fn enqueue(
    host: &HostFriends,
    binding: RingBinding,
    ring: RingStart,
    work: Vec<Work>,
    suppressed: Vec<u8>,
) -> Result<(), CallError> {
    let db = host.db().map_err(|_| storage_error())?;
    let now = host.clock().now_ms_i64();
    let metadata = SuppressedRing {
        call: binding.call_id.clone(),
        group: ring.group,
        nonce: ring.nonce,
        kind: ring.kind,
        selection: serde_json::to_string(&ring.invitees).map_err(|_| storage_error())?,
        roster_digest: roster_digest(&ring.roster),
        expires: ring.expires,
    };
    let stored = db
        .call(move |conn| {
            let tx = conn.transaction()?;
            let start = start(&binding.initiator, &binding);
            let after = now.saturating_sub(quota::GROUP_RING_QUOTA_WINDOW_MS);
            let group = ledger::group_starts(&tx, &start, after)?;
            for invitee in &ring.invitees {
                if !quota::admits(group, ledger::pair_starts(&tx, &start, invitee, after)?) {
                    return Ok(false);
                }
            }
            ledger::prune(&tx, start.owner, after)?;
            ledger::charge(&tx, &start, &ring.invitees, now)?;
            for job in &work {
                outbox::append(&tx, &job.row(start.owner, now), None)?;
            }
            group_ring::suppressed::insert(&tx, start.owner, &metadata, &suppressed)?;
            tx.commit()?;
            Ok(true)
        })
        .await
        .map_err(|_| storage_error())?;
    if !stored {
        return Err(CallError::GroupRingQuota);
    }
    host.ctx().outbox.wake_signaling();
    Ok(())
}

pub(in crate::host) fn roster_digest(roster: &[RingRosterMember]) -> [u8; 32] {
    let mut digest = blake3::Hasher::new();
    for member in roster {
        digest.update(member.identity.as_bytes());
        digest.update(&member.membership_generation);
    }
    *digest.finalize().as_bytes()
}

fn start<'a>(owner: &'a str, binding: &'a RingBinding) -> ledger::Start<'a> {
    ledger::Start {
        owner,
        group_id: &binding.group_id,
        call_id: &binding.call_id,
        initiator: &binding.initiator,
    }
}

pub(super) async fn record(
    host: &HostFriends,
    binding: RingBinding,
    cancel: bool,
) -> Result<Recorded, CallError> {
    let bytes = encode_binding(&binding)?;
    let db = host.db().map_err(|_| storage_error())?;
    let now = host.clock().now_ms_i64();
    let host = host.clone();
    db.call(move |conn| {
        let tx = conn.transaction()?;
        let owner = binding.recipient.as_str();
        let replay = claim(&binding, &bytes);
        let result = group_ring::record(&tx, &replay, now, cancel)?;
        if matches!(result, Recorded::Fresh | Recorded::FreshCancel) {
            let start = start(owner, &binding);
            let after = now.saturating_sub(quota::GROUP_RING_QUOTA_WINDOW_MS);
            let group = ledger::group_starts(&tx, &start, after)?;
            if !quota::admits(group, ledger::pair_starts(&tx, &start, owner, after)?) {
                return Ok(Recorded::Rejected);
            }
            ledger::prune(&tx, owner, after)?;
            ledger::charge(&tx, &start, &[owner.to_owned()], now)?;
        }
        if matches!(result, Recorded::Cancelled | Recorded::FreshCancel) {
            signaling::discard_call(&tx, owner, &binding.call_id)?;
            host.ctx().group_rings.ack_permits.revoke_binding(&binding);
        }
        tx.commit()?;
        Ok(result)
    })
    .await
    .map_err(|_| storage_error())
}

fn claim<'a>(binding: &'a RingBinding, bytes: &'a [u8]) -> RingReplayClaim<'a> {
    RingReplayClaim {
        owner: &binding.recipient,
        group_id: &binding.group_id,
        call_id: &binding.call_id,
        initiator: &binding.initiator,
        binding: bytes,
        expires_at: binding.expires_at_ms,
    }
}

fn encode_binding(binding: &RingBinding) -> Result<Vec<u8>, CallError> {
    DirectBody::RingAck(RingAck {
        offer_seq: binding.seq,
        binding: binding.clone(),
    })
    .encode()
    .map_err(|_| CallError::invalid("invalid ring binding"))
}

/// Queue the acknowledgement of a presented ring, or bring the queued one
/// forward: a repeated offer means the caller has not had it yet.
pub(super) async fn queue_ack(host: &HostFriends, binding: &RingBinding) -> Result<(), CallError> {
    let work = Work::ack(binding).ok_or_else(storage_error)?;
    let db = host.db().map_err(|_| storage_error())?;
    let now = host.clock().now_ms_i64();
    let (owner, caller) = (binding.recipient.clone(), binding.initiator.clone());
    db.call(move |conn| {
        if outbox::get(conn, &owner, work.id())?.is_some() {
            signaling::bring_forward(conn, &owner, &caller, now)?;
        } else {
            outbox::append(conn, &work.row(&owner, now), None)?;
        }
        Ok(())
    })
    .await
    .map_err(|_| storage_error())
}

pub(super) async fn present(host: &HostFriends, binding: &RingBinding) -> Result<(), CallError> {
    let bytes = encode_binding(binding)?;
    let binding = binding.clone();
    let recorded = host
        .db()
        .map_err(|_| storage_error())?
        .call(move |conn| group_ring::present(conn, &claim(&binding, &bytes)))
        .await
        .map_err(|_| storage_error())?;
    if !recorded {
        return Err(storage_error());
    }
    Ok(())
}

pub(super) async fn discard(host: &HostFriends, binding: &RingBinding) -> Result<bool, CallError> {
    let db = host.db().map_err(|_| storage_error())?;
    let owner = binding.initiator.clone();
    let id = job_id(binding, false);
    let removed = db
        .call(move |conn| signaling::discard(conn, &owner, &id))
        .await
        .map_err(|_| storage_error())?;
    host.ctx().outbox.wake_signaling();
    Ok(removed)
}

pub(super) async fn join(
    host: &HostFriends,
    binding: &RingBinding,
    scope: ControlScope,
    unmarked: bool,
) -> Result<(), CallError> {
    let bytes = encode_binding(binding)?;
    let owned = host.clone();
    let binding = binding.clone();
    let joined = host
        .db()
        .map_err(|_| storage_error())?
        .call(move |conn| {
            let tx = conn.transaction()?;
            let now = owned.clock().now_ms_i64();
            if now >= binding.expires_at_ms {
                return Ok(false);
            }
            let body = DirectBody::GroupCallAccept(GroupCallMember {
                transition_seq: super::controls::JOINED,
                joined_at_ms: now,
                call_id: binding.call_id.clone(),
                pubkey: binding.recipient.clone(),
            });
            let work = super::requests::notice_in(
                &owned,
                binding.expires_at_ms,
                &binding.initiator,
                &body,
                scope,
            )
            .map_err(|_| rekindle_db::rusqlite::Error::InvalidQuery)?;
            if unmarked && !group_ring::present(&tx, &claim(&binding, &bytes))? {
                return Err(rekindle_db::rusqlite::Error::InvalidQuery);
            }
            signaling::supersede(&tx, &work.row(&binding.recipient, now))?;
            if owned.clock().now_ms_i64() >= binding.expires_at_ms {
                return Ok(false);
            }
            owned.ctx().group_rings.ack_permits.revoke_binding(&binding);
            tx.commit()?;
            Ok(true)
        })
        .await
        .map_err(|_| storage_error())?;
    if !joined {
        return Err(super::requests::gone());
    }
    host.ctx().outbox.wake_signaling();
    Ok(())
}

pub(super) async fn transition(
    host: &HostFriends,
    owner: &str,
    offer: &RingBinding,
    work: Vec<Work>,
) -> Result<(), CallError> {
    let now = host.clock().now_ms_i64();
    let owner = owner.to_owned();
    let offer = job_id(offer, false);
    host.db()
        .map_err(|_| storage_error())?
        .call(move |conn| {
            let tx = conn.transaction()?;
            signaling::discard_in(&tx, &owner, &offer)?;
            for notice in work {
                signaling::supersede(&tx, &notice.row(&owner, now))?;
            }
            tx.commit()
        })
        .await
        .map_err(|_| storage_error())?;
    host.ctx().outbox.wake_signaling();
    Ok(())
}

pub(super) async fn retire(
    host: &HostFriends,
    owner: &str,
    call: &str,
    notices: Vec<Work>,
) -> Result<(), CallError> {
    let now = host.clock().now_ms_i64();
    let (owner, call, owned) = (owner.to_owned(), call.to_owned(), host.clone());
    host.db()
        .map_err(|_| storage_error())?
        .call(move |conn| {
            let tx = conn.transaction()?;
            signaling::discard_call(&tx, &owner, &call)?;
            group_ring::suppressed::discard(&tx, &owner, &call)?;
            for notice in notices {
                signaling::supersede(&tx, &notice.row(&owner, now))?;
            }
            owned.ctx().group_rings.ack_permits.revoke_call(&call);
            tx.commit()
        })
        .await
        .map_err(|_| storage_error())?;
    host.ctx().outbox.wake_signaling();
    Ok(())
}

pub(super) async fn cancel(
    host: &HostFriends,
    owner: String,
    call: String,
    bindings: Vec<RingBinding>,
    mut notices: Vec<Work>,
) -> Result<(), CallError> {
    let now = host.clock().now_ms_i64();

    for binding in bindings {
        if binding.expires_at_ms <= now {
            continue;
        }
        let terminal_seq = binding.seq.saturating_add(1);
        notices.push(
            Work::new(&DirectBody::RingCancel(
                rekindle_codec::capnp_codec::direct::RingCancel {
                    binding,
                    terminal_seq,
                },
            ))
            .ok_or_else(storage_error)?,
        );
    }
    retire(host, &owner, &call, notices).await
}

pub(super) async fn clear_suppressed(
    host: &HostFriends,
    owner: &str,
    call: &str,
) -> Result<(), CallError> {
    let owner = owner.to_owned();
    let call = call.to_owned();
    host.db()
        .map_err(|_| storage_error())?
        .call(move |conn| group_ring::suppressed::discard(conn, &owner, &call))
        .await
        .map_err(|_| storage_error())
}
