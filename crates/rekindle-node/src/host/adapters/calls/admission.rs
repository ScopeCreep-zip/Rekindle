//! Held-group scope and presentation data.

use rekindle_calls::group_ring::{canonical_roster, current_binding};
use rekindle_calls::signaling::deps::call_shown_name;
use rekindle_calls::CallError;
use rekindle_codec::capnp_codec::direct::{DirectBody, GroupId, RingBinding};
use rekindle_transport::operations::{direct::rings, friend::FriendHost};
use rekindle_types::group_dm::{GroupCallRoster, GroupDmRosterMember};
use rekindle_types::subscription_events::CallParticipant;

use crate::host::adapters::friends::HostFriends;

pub(super) fn storage_error() -> CallError {
    CallError::InvalidState("group ring storage unavailable".into())
}

pub(super) async fn roster(
    host: &HostFriends,
    group: GroupId,
) -> Result<GroupCallRoster, CallError> {
    let owner = host
        .ctx()
        .require_owner()
        .map_err(|_| CallError::IdentityNotLoaded)?;
    let now = host.clock().now_ms_i64();
    host.db()
        .map_err(|_| storage_error())?
        .call(move |conn| {
            rekindle_db::repo::group_dms::call_roster(conn, &owner, &hex::encode(group), now)
        })
        .await
        .map_err(|_| storage_error())
}

pub(super) async fn held(
    host: &HostFriends,
    group: GroupId,
) -> Result<Vec<GroupDmRosterMember>, CallError> {
    match roster(host, group).await? {
        GroupCallRoster::Held(roster) => Ok(roster),
        _ => Err(CallError::NotInGroup("the group is unavailable".into())),
    }
}

pub(super) fn participants(
    host: &HostFriends,
    owner: &str,
    initiator: &str,
    invitees: &[String],
    roster: &[GroupDmRosterMember],
) -> Result<Vec<CallParticipant>, CallError> {
    let session = host.session().read();
    let session = session.as_ref().ok_or(CallError::IdentityNotLoaded)?;
    std::iter::once(initiator)
        .chain(invitees.iter().map(String::as_str))
        .map(|peer| {
            let own = (owner == peer).then(|| session.identity.display_name.clone());
            let friend = session.friends.get(peer).map(|row| {
                row.nickname
                    .clone()
                    .unwrap_or_else(|| row.display_name.clone())
            });
            let member = roster.iter().find(|row| row.identity == peer);
            let sources = own
                .into_iter()
                .chain(friend)
                .chain(member.map(|row| row.display_name.clone()));
            Ok(CallParticipant {
                public_key: peer.to_owned(),
                display_name: call_shown_name(peer, sources)
                    .map_err(|_| CallError::invalid("invalid group participant"))?,
                is_self: owner == peer,
            })
        })
        .collect()
}

pub(super) fn fresh(binding: &RingBinding, now: i64) -> bool {
    binding.expires_at_ms > now && binding.expires_at_ms <= now.saturating_add(60_000)
}

pub(crate) async fn send_allowed(host: &HostFriends, body: &DirectBody) -> bool {
    let binding = match body {
        DirectBody::RingOffer(offer) => &offer.binding,
        DirectBody::RingCancel(cancel) => &cancel.binding,
        _ => return false,
    };
    if !fresh(binding, host.clock().now_ms_i64())
        || !rings::admitted(host, &binding.recipient).await
        || !host
            .ctx()
            .require_owner()
            .is_ok_and(|owner| owner == binding.initiator)
    {
        return false;
    }
    let Ok(held) = held(host, binding.group_id).await else {
        return false;
    };
    match body {
        DirectBody::RingOffer(offer) => {
            if offer.roster != canonical_roster(&held) {
                return false;
            }
            let calls = host.ctx().group_rings.calls.lock().await;
            calls.get(&binding.call_id).is_some_and(|call| {
                matches!(&call.side, super::lifecycle::Side::Outgoing(legs)
                    if legs.iter().any(|leg| leg.state == super::lifecycle::LegState::Pending
                        && leg.binding == *binding))
            })
        }
        DirectBody::RingCancel(_) => {
            let calls = host.ctx().group_rings.calls.lock().await;
            current_binding(binding, &held)
                && !calls
                    .get(&binding.call_id)
                    .is_some_and(|call| matches!(call.side, super::lifecycle::Side::Outgoing(_)))
        }
        _ => false,
    }
}
