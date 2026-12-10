//! Group departures retain the signed route profile after local deletion.

use rekindle_codec::capnp_codec::direct::{ContentHint, DirectBody, DmFrame, DmTypeId, FrameBody};
use rekindle_types::group_dm::GroupDmRosterMember;

use super::{answered, attempt_call, client_id, commit, encode, Answered, Rejection};
use crate::operations::dm::{frame, friend_control, outbox::Attempt, send, Framed};
use crate::operations::friend::{FriendError, FriendHost};

pub(super) async fn attempt_receipted(
    host: &dyn FriendHost,
    to: &str,
    datagram: Vec<u8>,
    kind: DmTypeId,
    framed: &Framed,
) -> Attempt {
    let Framed::DepartureWire {
        body,
        profile_record_key,
        retried,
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
            return match queue(
                host,
                to,
                kind,
                body.clone(),
                profile_record_key.clone(),
                true,
            )
            .await
            {
                Ok(_) => Attempt::Superseded(format!("{kind:?} will retry with fresh prekeys")),
                Err(e) => Attempt::Wedged(format!("queue {kind:?} with fresh prekeys: {e}")),
            };
        }
        Answered::Rejected | Answered::Refused => {
            Attempt::Superseded(format!("{kind:?} refused by {to}"))
        }
        Answered::DispatchRejected => {
            tracing::info!(?kind, "group departure rejected before dispatch — not sent");
            Attempt::Superseded(format!("{kind:?} rejected before dispatch"))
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
        )
        .await;
    };
    let established = matches!(&frame.body, FrameBody::Ratchet(_));
    let id = queue_wire(host, to, &frame, encoded, member.profile_record_key, false).await?;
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
) -> Result<String, FriendError> {
    let kind = match &frame.body {
        FrameBody::PreKeyInit(init) => init.first_type_id,
        FrameBody::Ratchet(_) | FrameBody::Sealed(_) => frame.type_id,
    };
    let payload = encode(&Framed::DepartureWire {
        datagram: frame::wire(frame)?,
        body,
        profile_record_key,
        retried,
    })?;
    commit(host, to, client_id(host, kind), payload).await
}

async fn queue(
    host: &dyn FriendHost,
    to: &str,
    kind: DmTypeId,
    body: Vec<u8>,
    profile_record_key: String,
    retried: bool,
) -> Result<String, FriendError> {
    let payload = encode(&Framed::Departure {
        type_id: kind.as_u16(),
        body,
        profile_record_key,
        retried,
    })?;
    commit(host, to, client_id(host, kind), payload).await
}

pub(super) async fn frame_departure(
    host: &dyn FriendHost,
    to: &str,
    type_id: u16,
    body: &[u8],
    profile: &str,
    retried: bool,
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
        queue_wire(host, to, &frame, body.to_vec(), profile.to_owned(), retried).await?;
        Ok::<_, FriendError>(())
    };
    match framed.await {
        Ok(()) => Attempt::Sent,
        Err(FriendError::NotReady(_) | FriendError::Locked) => Attempt::Deferred,
        Err(e) => Attempt::Wedged(e.to_string()),
    }
}
