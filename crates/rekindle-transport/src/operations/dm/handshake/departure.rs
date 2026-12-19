//! Group departures retain the signed route profile after local deletion.

use rekindle_codec::capnp_codec::direct::{ContentHint, DirectBody, DmFrame, DmTypeId, FrameBody};
use rekindle_types::group_dm::GroupDmRosterMember;

use super::{
    answered, attempt_call, client_id, commit, commit_replacing, encode, Answered, Rejection,
};
use crate::operations::dm::{frame, friend_control, outbox::Attempt, send, Framed};
use crate::operations::friend::{FriendError, FriendHost};

/// The departure row `attempted`'s receipted call. One refused for want of
/// fresh prekeys is queued once more in its place, unless `attempted` was
/// settled meanwhile (a re-admission's cancel, `cancel_rows`): then
/// nothing is queued, and the departure stays cancelled.
pub(super) async fn attempt_receipted(
    host: &dyn FriendHost,
    to: &str,
    attempted: &str,
    datagram: Vec<u8>,
    kind: DmTypeId,
    framed: &Framed,
) -> Attempt {
    let Framed::DepartureWire {
        body,
        profile_record_key,
        retried,
        creator,
        ..
    } = framed
    else {
        return attempt_call(host, to, datagram, kind).await;
    };
    let answer =
        send::call_datagram_with_profile(host, to, datagram, Some(profile_record_key)).await;
    let rejection = match &answer {
        Ok(send::CallAnswer::Reply(reply)) => {
            crate::operations::direct::on_departure_reply(host, to, reply).await
        }
        _ => Rejection::NotOurs,
    };
    let outcome = match answered(kind, &answer, rejection) {
        Answered::Receipt => Attempt::Receipted,
        Answered::Rejected if !retried => {
            let retry = departure_payload(
                kind,
                body.clone(),
                profile_record_key.clone(),
                true,
                creator,
            );
            let queued = match retry {
                Ok(payload) => {
                    commit_replacing(host, to, client_id(host, kind), payload, attempted).await
                }
                Err(e) => Err(e),
            };
            return match queued {
                Ok(Some(_)) => {
                    Attempt::Superseded(format!("{kind:?} will retry with fresh prekeys"))
                }
                Ok(None) => Attempt::Superseded(format!("{kind:?} was cancelled meanwhile")),
                Err(e) => Attempt::Wedged(format!("queue {kind:?} with fresh prekeys: {e}")),
            };
        }
        Answered::Rejected | Answered::Refused => {
            Attempt::Superseded(format!("{kind:?} refused by {to}"))
        }
        Answered::Again | Answered::Undelivered => return Attempt::Deferred,
    };
    crate::operations::group_dm::drop_sessions(host, &[to.to_owned()]).await;
    outcome
}

/// Queue the departure after local removal. An established session can
/// end as soon as the queued ciphertext no longer needs it.
pub(crate) async fn enqueue_departure(
    host: &dyn FriendHost,
    member: GroupDmRosterMember,
    body: &DirectBody,
    creator: &str,
) -> Result<String, FriendError> {
    if let Some(id) = friend_control::to_chain(host, &member.identity, body).await? {
        return Ok(id);
    }
    let to = &member.identity;
    let encoded = body.encode()?;
    let Some(frame) = frame::departure_frame(host, to, body).await? else {
        return queue(
            host,
            to,
            body.type_id(),
            encoded,
            member.profile_record_key,
            false,
            creator,
        )
        .await;
    };
    let established = matches!(&frame.body, FrameBody::Ratchet(_));
    let id = queue_wire(
        host,
        to,
        &frame,
        encoded,
        member.profile_record_key,
        false,
        creator,
    )
    .await?;
    if established {
        crate::operations::group_dm::drop_sessions(host, &[member.identity]).await;
    }
    Ok(id)
}

async fn queue_wire(
    host: &dyn FriendHost,
    to: &str,
    frame: &DmFrame,
    body: Vec<u8>,
    profile_record_key: String,
    retried: bool,
    creator: &str,
) -> Result<String, FriendError> {
    let (kind, payload) = wire_payload(frame, body, profile_record_key, retried, creator)?;
    commit(host, to, client_id(host, kind), payload).await
}

/// A framed departure's row: its kind and payload.
fn wire_payload(
    frame: &DmFrame,
    body: Vec<u8>,
    profile_record_key: String,
    retried: bool,
    creator: &str,
) -> Result<(DmTypeId, Vec<u8>), FriendError> {
    let kind = match &frame.body {
        FrameBody::PreKeyInit(init) => init.first_type_id,
        FrameBody::Ratchet(_) | FrameBody::Sealed(_) => frame.type_id,
    };
    let payload = encode(&Framed::DepartureWire {
        datagram: frame::wire(frame)?,
        body,
        profile_record_key,
        retried,
        creator: creator.to_owned(),
    })?;
    Ok((kind, payload))
}

async fn queue(
    host: &dyn FriendHost,
    to: &str,
    kind: DmTypeId,
    body: Vec<u8>,
    profile_record_key: String,
    retried: bool,
    creator: &str,
) -> Result<String, FriendError> {
    let payload = departure_payload(kind, body, profile_record_key, retried, creator)?;
    commit(host, to, client_id(host, kind), payload).await
}

/// An unframed departure's row payload (framed at its attempt).
fn departure_payload(
    kind: DmTypeId,
    body: Vec<u8>,
    profile_record_key: String,
    retried: bool,
    creator: &str,
) -> Result<Vec<u8>, FriendError> {
    encode(&Framed::Departure {
        type_id: kind.as_u16(),
        body,
        profile_record_key,
        retried,
        creator: creator.to_owned(),
    })
}

/// Frame the departure row `attempted` and queue its wire row in its
/// place, unless `attempted` was settled meanwhile (a re-admission's
/// cancel, `cancel_rows`): then nothing is queued.
pub(super) async fn frame_departure(
    host: &dyn FriendHost,
    to: &str,
    attempted: &str,
    type_id: u16,
    body: &[u8],
    profile: &str,
    retried: bool,
    creator: &str,
) -> Attempt {
    let Some(kind) = DmTypeId::from_u16(type_id) else {
        return Attempt::Wedged(format!("typeId {type_id:#06x}"));
    };
    let framed = async {
        let departure = DirectBody::decode(kind, body)?;
        let frame = frame::ratchet_frame_using(
            host,
            to,
            &departure,
            ContentHint::Default,
            frame::Position::default(),
            host.clock().now_ms(),
            Some(profile),
        )
        .await?;
        let (kind, payload) =
            wire_payload(&frame, body.to_vec(), profile.to_owned(), retried, creator)?;
        commit_replacing(host, to, client_id(host, kind), payload, attempted).await
    };
    match framed.await {
        Ok(Some(_)) => Attempt::Sent,
        Ok(None) => Attempt::Superseded(format!("{kind:?} was cancelled meanwhile")),
        Err(FriendError::NotReady(_) | FriendError::Locked) => Attempt::Deferred,
        Err(e) => Attempt::Wedged(e.to_string()),
    }
}

/// Settle (as failed) our queued handshake rows to `to` that `stale`
/// picks: a signed roster gave us, or them, a new admission to a group,
/// and what we queued under the previous one must not reach them (defect
/// 83). Sent after the new admission's sessions began, a queued PreKeyInit
/// opens a session on their side that ours no longer holds, and a queued
/// ratchet frame or departure was sealed for the session that ended. The
/// settled count.
pub(crate) async fn cancel_rows(
    host: &dyn FriendHost,
    to: &str,
    stale: impl Fn(&str, &[u8]) -> bool,
) -> usize {
    let Ok(owner) = crate::operations::friend::state::owner(host) else {
        return 0;
    };
    let stream = format!("friend_handshake:{to}");
    let read_owner = owner.clone();
    let Ok(rows) =
        crate::operations::friend::state::db_call!(host, "read the handshake rows", move |conn| {
            rekindle_db::repo::outbox::stream_rows(conn, &read_owner, &stream)
        })
        .await
    else {
        return 0;
    };
    let stale: Vec<String> = rows
        .into_iter()
        .filter(|row| stale(&row.client_id, &row.payload))
        .map(|row| row.client_id)
        .collect();
    if stale.is_empty() {
        return 0;
    }
    let settled = crate::operations::friend::state::db_call!(
        host,
        "settle stale handshake rows",
        move |conn| {
            let mut settled = 0;
            for client_id in &stale {
                if rekindle_db::repo::outbox::settle(
                    conn,
                    &owner,
                    client_id,
                    rekindle_types::message::SendState::Failed,
                )? {
                    settled += 1;
                }
            }
            Ok(settled)
        }
    )
    .await;
    settled.unwrap_or_else(|e| {
        tracing::warn!(error = %e, "stale handshake rows not settled");
        0
    })
}

/// Whether the handshake row `client_id` with `payload` is a queued
/// departure (leave or decline) from `group_id` as `creator` made it: a
/// group id alone is not proof, since anyone who knows a left group's id
/// can sign an invite naming it (review of #124, finding 4).
pub(crate) fn departs_from(
    client_id: &str,
    payload: &[u8],
    group_id: &rekindle_codec::capnp_codec::direct::GroupId,
    creator: &str,
) -> bool {
    let Some(kind) = [DmTypeId::GroupDmDecline, DmTypeId::GroupDmLeave]
        .into_iter()
        .find(|k| client_id.starts_with(&super::client_prefix(*k)))
    else {
        return false;
    };
    let Ok(
        Framed::Departure {
            body,
            creator: made_by,
            ..
        }
        | Framed::DepartureWire {
            body,
            creator: made_by,
            ..
        },
    ) = serde_json::from_slice::<Framed>(payload)
    else {
        return false;
    };
    if made_by != creator {
        return false;
    }
    match DirectBody::decode(kind, &body) {
        Ok(DirectBody::GroupDmDecline(d)) => d.group_id == *group_id,
        Ok(DirectBody::GroupDmLeave(l)) => l.group_id == *group_id,
        _ => false,
    }
}

#[cfg(test)]
#[path = "departure_tests.rs"]
mod tests;
