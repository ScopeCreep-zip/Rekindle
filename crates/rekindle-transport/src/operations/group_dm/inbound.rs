//! The receive arms of the group control kinds (plan E2.6): each opened
//! frame goes to its lifecycle step, and the step's reply (our key to a
//! joiner, our rotated key after a leave or decline) goes pairwise.

use rekindle_codec::capnp_codec::direct::DirectBody;

use super::friend_error;
use crate::operations::friend::FriendHost;

/// A member's `StreamRecord{group_id}`: the record replaces that member's
/// own group chain; whether it applied. Never the 1:1 path.
pub(crate) async fn on_stream_record(
    host: &dyn FriendHost,
    sender: &str,
    record: &rekindle_codec::capnp_codec::direct::StreamRecord,
) -> bool {
    let (Some(group_id), Ok(deps)) = (record.group_id, host.group_dm()) else {
        return false;
    };
    match rekindle_dm::on_member_chain(deps.as_ref(), sender, &group_id, &record.record_key).await {
        Ok(()) => {
            super::receive::watch_member(host, &group_id, sender, &record.record_key).await;
            super::receive::spawn_diff(host, &group_id, sender);
            true
        }
        Err(e) => {
            tracing::info!(from = %sender, error = %friend_error(&e), "group chain refused");
            false
        }
    }
}

/// Apply an opened group frame from `sender`; whether it applied. A
/// `GroupContent` pairwise is a member's hint (or typing,
/// [`super::receive::on_hint`]); a member's key, once held, watches and
/// diffs their chain (an entry at that epoch may be waiting for it).
/// `opened_by_init`: the base key of the PreKeyInit it arrived in.
pub async fn apply(
    host: &dyn FriendHost,
    sender: &str,
    body: &DirectBody,
    opened_by_init: Option<[u8; 32]>,
) -> bool {
    // A group frame opened this session: a group's pairwise peer, unless
    // a friend (the bound on what a departure keeps reads the mark).
    if opened_by_init.is_some() {
        super::pairwise::opened_by_group(host, sender).await;
    }
    if let DirectBody::GroupContent(content) = body {
        return super::receive::on_hint(host, sender, content).await;
    }
    let Ok(deps) = host.group_dm() else {
        return false;
    };
    let deps = deps.as_ref();
    let reply = match body {
        DirectBody::GroupDmInvite(invite) => rekindle_dm::on_invite(deps, sender, invite.clone())
            .await
            .map(|()| None),
        DirectBody::GroupDmAccept(key) => rekindle_dm::on_member_key(deps, sender, key).await,
        DirectBody::GroupDmDecline(d) => rekindle_dm::on_decline(deps, sender, d).await,
        DirectBody::GroupDmLeave(l) => rekindle_dm::on_member_left(deps, sender, l).await,
        DirectBody::GroupDmRosterGrow(g) => rekindle_dm::on_roster_grow(deps, sender, g).await,
        _ => {
            tracing::debug!(from = %sender, kind = ?body.type_id(), "not a pairwise group frame");
            return false;
        }
    };
    if matches!(reply, Ok(Some(_)))
        && matches!(
            body,
            DirectBody::GroupDmLeave(_) | DirectBody::GroupDmDecline(_)
        )
    {
        tracing::info!(kind = ?body.type_id(), "group DM member removed from roster");
        // The leaver is off the roster: their session ends unless they
        // are our friend or share another group with us.
        super::pairwise::drop_sessions(host, &[sender.to_string()]).await;
    }
    // A departure that removed no one (its admission already ended, or a
    // group we do not hold) and opened a session with its init leaves no
    // session behind from a member who is not our friend: their new
    // admission's first contact must find none (ruling Q1).
    if let (Ok(None), Some(base_key)) = (&reply, opened_by_init) {
        let departed = match body {
            DirectBody::GroupDmLeave(l) => Some(l.group_id),
            DirectBody::GroupDmDecline(d) => Some(d.group_id),
            _ => None,
        };
        if let Some(group_id) = departed {
            super::pairwise::forget_stale_departure_session(host, &group_id, sender, base_key)
                .await;
        }
    }
    // A departure that removed no one, from someone we now share nothing
    // with, leaves no session established toward them: what decrypted it
    // ends in the same step (defect 83).
    if matches!(reply, Ok(None))
        && matches!(
            body,
            DirectBody::GroupDmLeave(_) | DirectBody::GroupDmDecline(_)
        )
    {
        super::pairwise::end_former_member_sessions(host, sender).await;
    }
    // A member added (or added again) is on our roster only from here; a
    // refused grow logs below as a refused frame.
    if reply.is_ok() && matches!(body, DirectBody::GroupDmRosterGrow(_)) {
        tracing::info!("group DM roster grow applied");
    }
    match reply {
        Ok(None) => {
            member_key_held(host, sender, body).await;
            true
        }
        Ok(Some(out)) => {
            member_key_held(host, sender, body).await;
            if let Err(e) = super::send_key_frames(host, out).await {
                tracing::warn!(error = %e, "group key reply not committed");
            }
            true
        }
        // A key of an admission our roster ended is consumed as any stale
        // control: applied as nothing, so a chain's cursor and our ack step
        // past it (review of #124, S2); never kept for a replay.
        Err(rekindle_dm::DmError::AdmissionEnded) => {
            tracing::debug!(
                peer_tag = %rekindle_utils::log_scrub::tag(sender),
                "stale group key of an ended admission consumed"
            );
            true
        }
        // A late copy of an invite (or of the invite a grow carries) for
        // an admission of ours we ended, or no newer than the one we hold,
        // is consumed the same way: acked as any
        // invite is, so the creator's outbox row clears, and never stored.
        Err(rekindle_dm::DmError::StaleInvite) => {
            tracing::debug!(
                peer_tag = %rekindle_utils::log_scrub::tag(sender),
                "stale group invite consumed"
            );
            true
        }
        // A copy of an invite to a group we already hold (the creator's
        // outbox re-sending a row whose ack was lost) has nothing left to
        // apply: it is consumed as a duplicate, acked so the creator's row
        // clears, and never kept for a replay that could never apply it.
        Err(rekindle_dm::DmError::AlreadyMember(_))
            if matches!(body, DirectBody::GroupDmInvite(_)) =>
        {
            tracing::debug!(
                peer_tag = %rekindle_utils::log_scrub::tag(sender),
                "group invite for a held group consumed"
            );
            true
        }
        Err(e) => {
            tracing::info!(from = %sender, kind = ?body.type_id(), error = %friend_error(&e),
                "group frame refused");
            false
        }
    }
}

/// After a member's key applied: watch the chain it names and diff it.
async fn member_key_held(host: &dyn FriendHost, sender: &str, body: &DirectBody) {
    if let DirectBody::GroupDmAccept(key) = body {
        super::receive::watch_member(host, &key.group_id, sender, &key.chain_record_key).await;
        super::receive::spawn_diff(host, &key.group_id, sender);
    }
}
