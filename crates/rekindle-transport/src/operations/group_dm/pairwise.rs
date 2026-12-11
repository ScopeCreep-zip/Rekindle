//! The pairwise sessions of a group (plan E2.6): a roster member who is
//! not our friend gets one opened from their prekey record, found through
//! the roster's `profile_record_key` (E2.4's B2 pick), with our group
//! control frame as the init's first payload; a refusal of its prekeys
//! resends that frame once from a fresh slot (B6); and the session ends
//! when the member is in no group we hold and is not our friend.

use rekindle_codec::capnp_codec::direct::{DirectBody, DmTypeId, GroupId};
use rekindle_crypto::signal::PreKeyBundle;
use rekindle_dm::AdmissionChanged;

use rekindle_types::friend::FriendshipState;

use crate::operations::direct::admission::friendship_authoritative;
use crate::operations::dm::handshake;
use crate::operations::friend::{state, FriendError, FriendHost};

/// Our group control frame that opened a session with a roster member,
/// until they answer under it.
#[derive(Debug, Clone)]
pub struct GroupFirstContact {
    pub body: DirectBody,
    /// It was resent once from a fresh slot (B6).
    pub retried: bool,
}

/// The profile record of `peer`, a member of a group we hold, as the
/// creator-signed roster names it (the decided 2026-10-21 rule): where a
/// member who is not our friend publishes the prekeys our first contact
/// opens from and the route our frames to them take. `None`: they are on
/// no roster we hold.
pub(crate) async fn member_profile(host: &dyn FriendHost, peer: &str) -> Option<String> {
    let deps = host.group_dm().ok()?;
    let groups = match deps.groups().await {
        Ok(groups) => groups,
        Err(e) => {
            tracing::debug!(error = %e, "groups not read for a member profile");
            return None;
        }
    };
    groups
        .iter()
        .find_map(|g| g.roster.member(peer))
        .map(|m| m.profile_record_key.clone())
}

/// The bundle a session with `peer`, a member of a group we hold, opens
/// from: a slot of the prekey record their roster profile names.
///
/// # Errors
/// `peer` is on no roster we hold, or no bundle can be picked from it.
pub(crate) async fn member_bundle(
    host: &dyn FriendHost,
    peer: &str,
) -> Result<PreKeyBundle, FriendError> {
    let profile = member_profile(host, peer).await.ok_or_else(|| {
        FriendError::Conflict(format!(
            "no secure session with {}: they are on no group we hold",
            state::short_key(peer)
        ))
    })?;
    crate::operations::prekeys::pick_bundle(host, peer, &profile).await
}

/// Our init carrying the group frame `body` to `peer` went out: remember
/// it until they answer, keeping a resend's `retried`.
pub(crate) fn began(host: &dyn FriendHost, peer: &str, body: &DirectBody) {
    host.stores()
        .group_first_contacts
        .lock()
        .entry(peer.to_string())
        .or_insert_with(|| GroupFirstContact {
            body: body.clone(),
            retried: false,
        });
}

/// `peer` answered under the session: the group first contact landed.
pub(crate) fn acknowledged(host: &dyn FriendHost, peer: &str) {
    host.stores().group_first_contacts.lock().remove(peer);
}

/// B6 for a group first contact: `peer` refused the prekeys of our init
/// (its session already discarded). The frame is resent once, opening a
/// session from a fresh slot; a second refusal drops it, logged. Whether
/// a group first contact was pending.
pub(crate) async fn on_rejected(host: &dyn FriendHost, peer: &str) -> bool {
    let contact = host.stores().group_first_contacts.lock().get(peer).cloned();
    let Some(contact) = contact else {
        return false;
    };
    if contact.retried {
        host.stores().group_first_contacts.lock().remove(peer);
        tracing::warn!(peer = %peer, kind = ?contact.body.type_id(),
            "they refused our keys twice; the group frame is not delivered");
        return true;
    }
    if let Some(entry) = host.stores().group_first_contacts.lock().get_mut(peer) {
        entry.retried = true;
    }
    tracing::info!(peer = %peer, kind = ?contact.body.type_id(),
        "our group first contact was refused; resending from a fresh key");
    if let Err(e) = handshake::enqueue(host, peer, &contact.body).await {
        tracing::warn!(peer = %peer, error = %e, "group first contact not resent");
    }
    true
}

/// Whether `kind` opens a session with a group member who is not a
/// friend: a pairwise group control kind on the first-payload allowlist.
#[must_use]
pub(crate) fn opens_member_session(kind: DmTypeId) -> bool {
    rekindle_dm::admission::is_group_kind(kind) && kind.is_first_payload()
}

/// End the established pairwise sessions with each of `members` who is
/// not our accepted friend (a friend's 1:1 session stays) and is on no
/// roster of a group we still hold, after a leave (ours or theirs).
pub(crate) async fn drop_sessions(host: &dyn FriendHost, members: &[String]) {
    let own = state::own_identity(host).map(|o| o.public_key).ok();
    let held = match host.group_dm() {
        Ok(deps) => match deps.groups().await {
            Ok(groups) => groups,
            Err(e) => {
                tracing::warn!(error = %e, "groups unreadable; sessions kept");
                return;
            }
        },
        Err(_) => return,
    };
    for member in members {
        if own.as_deref() == Some(member.as_str()) || held.iter().any(|g| g.roster.contains(member))
        {
            continue;
        }
        // The stored row (the Host's friend authority), as the gate reads it.
        // An unreadable row judges nothing: the session stays (RV5 M1).
        if matches!(
            friendship_authoritative(host, member).await,
            Ok(Some(FriendshipState::Accepted)) | Err(_)
        ) {
            continue;
        }
        host.stores().group_first_contacts.lock().remove(member);
        state::forget_session(host, member).await;
        tracing::debug!(
            peer_tag = %rekindle_utils::log_scrub::tag(member),
            "pairwise session with a former group member ended"
        );
    }
}

/// [`rekindle_dm::ports::GroupDmDeps::end_previous_admission`]: a signed
/// roster changed `members`' admission to `group_id` (or ours, `whose`).
/// Our queued departure from `group_id` to each is settled: it must not
/// reach a member of the new admission. With each who is not our accepted
/// friend and shares no other group we hold, every session a previous
/// admission left is archived, our unanswered initiations included, before
/// the new admission is stored, whose ever the admission is
/// ([`AdmissionChanged`]; #124; Sesame s3.2 demotes, never deletes, a
/// superseded session). Nothing of it is sent on again or made active
/// again: our next frame to them is a fresh first contact, bound to both
/// admissions. A late frame of theirs on it (a departure framed before they
/// heard of the re-admission) still decrypts in place and is applied by its
/// sender's generation; a key frame of the old admission that decrypts
/// there is consumed by the binding. A friend's 1:1 session is never
/// touched.
///
/// # Errors
/// An unreadable friend row, group list or session, or a failed deletion:
/// the caller fails the roster that asked, so it is applied again later
/// and never stored over sessions it should have ended (review of #124).
pub async fn end_previous_admission(
    host: &dyn FriendHost,
    group_id: &GroupId,
    creator: &str,
    members: &[String],
    whose: AdmissionChanged,
) -> Result<(), FriendError> {
    let own = state::own_identity(host)?.public_key;
    let held = host
        .group_dm()?
        .groups()
        .await
        .map_err(|e| super::friend_error(&e))?;
    let (db, local) = (host.db()?, host.local_party()?);
    for member in members {
        if *member == own {
            continue;
        }
        let cancelled =
            crate::operations::dm::handshake::cancel_rows(host, member, |id, payload| {
                crate::operations::dm::handshake::departs_from(id, payload, group_id, creator)
            })
            .await;
        if held
            .iter()
            .any(|g| g.group_id != *group_id && g.roster.contains(member))
        {
            continue;
        }
        let friendship = friendship_authoritative(host, member)
            .await
            .map_err(|_| FriendError::Failed("friendship unreadable".into()))?;
        if friendship == Some(FriendshipState::Accepted) {
            continue;
        }
        let address = crate::operations::dm::frame::peer_address(member)?;
        let archived = rekindle_db::ratchet::archive_previous_admission(&db, &local, &address)
            .await
            .map_err(|e| ratchet_failed(&e))?;
        if !archived {
            continue;
        }
        host.stores().group_first_contacts.lock().remove(member);
        tracing::info!(
            peer_tag = %rekindle_utils::log_scrub::tag(member),
            ours = whose == AdmissionChanged::Ours,
            cancelled,
            "pairwise sessions from a previous group admission archived; the next frame either side sends opens afresh"
        );
    }
    Ok(())
}

/// A ratchet store failure, as a teardown reports it.
fn ratchet_failed(e: &rekindle_db::ratchet::RatchetError) -> FriendError {
    FriendError::Failed(format!("previous admission's sessions: {e}"))
}

/// The session a stale departure from `group_id` opened with `sender` (its
/// PreKeyInit's `base_key`), ended when `sender` is not our accepted friend
/// and shares no other group we hold; a friend's session, one another room
/// still uses (a re-delivered init carries the live session's base key,
/// review of #124 finding 5), or one the init did not open, stays. Logged
/// with a tag only.
pub(crate) async fn forget_stale_departure_session(
    host: &dyn FriendHost,
    group_id: &GroupId,
    sender: &str,
    base_key: [u8; 32],
) {
    if shares_another_group(host, group_id, sender).await {
        return;
    }
    if matches!(
        friendship_authoritative(host, sender).await,
        Ok(Some(FriendshipState::Accepted)) | Err(_)
    ) {
        return;
    }
    let (Ok(db), Ok(local), Ok(peer)) = (
        host.db(),
        host.local_party(),
        crate::operations::dm::frame::peer_address(sender),
    ) else {
        return;
    };
    match rekindle_db::ratchet::forget_opened_by(&db, &local, &peer, base_key).await {
        Ok(true) => tracing::info!(
            peer_tag = %rekindle_utils::log_scrub::tag(sender),
            "session a stale group departure opened was ended"
        ),
        Ok(false) => {}
        Err(e) => tracing::warn!(error = %e, "stale departure's session not ended"),
    }
}

/// Whether `member` is on the roster of a group we hold other than
/// `group_id`; an unreadable store counts as shared, so nothing ends.
async fn shares_another_group(host: &dyn FriendHost, group_id: &GroupId, member: &str) -> bool {
    let Ok(deps) = host.group_dm() else {
        return true;
    };
    match deps.groups().await {
        Ok(held) => held
            .iter()
            .any(|g| g.group_id != *group_id && g.roster.contains(member)),
        Err(e) => {
            tracing::warn!(error = %e, "groups unreadable; stale departure's session kept");
            true
        }
    }
}

/// End every session with `peer` once nothing we share needs one, when a
/// group opened them (defect 83's bound): what a departure keeps (our
/// unanswered initiations, so a late copy still lands while its row is
/// queued) has no use once its row is settled or expired. The conditions
/// (a group's pairwise peer, never a friend of any state, past or
/// present; on no roster of a group or invite we hold; nothing of ours
/// queued to them) are read in the transaction that deletes
/// ([`rekindle_db::ratchet::forget_unshared`]), under the membership gate
/// an accept or a grow holds. Run when a handshake row settles, and over
/// every marked peer at start ([`sweep_former_member_sessions`]). An
/// unreadable store ends nothing.
pub async fn end_former_member_sessions(host: &dyn FriendHost, peer: &str) {
    // The owner's key from the session, not `local_party`: forking the
    // Host's random source here would shift every later draw of a seeded
    // Host for a check that draws nothing.
    let (Ok(deps), Ok(db), Ok(owner)) = (host.group_dm(), host.db(), state::owner(host)) else {
        return;
    };
    let named = peer.to_owned();
    let lists_peer = Box::new(move |body: &[u8]| {
        matches!(
            DirectBody::decode(DmTypeId::GroupDmInvite, body),
            Ok(DirectBody::GroupDmInvite(invite))
                if invite.roster.iter().any(|m| m.identity == named)
        )
    });
    let _membership = deps.membership_gate().lock().await;
    match rekindle_db::ratchet::forget_unshared(&db, owner, peer.to_owned(), lists_peer).await {
        Ok(true) => {
            host.stores().group_first_contacts.lock().remove(peer);
            tracing::info!(
                peer_tag = %rekindle_utils::log_scrub::tag(peer),
                "sessions with a former group member ended: nothing shared remains"
            );
        }
        Ok(false) => {}
        Err(e) => tracing::warn!(error = %e, "former group member's sessions not ended"),
    }
}

/// [`end_former_member_sessions`] for every peer a group opened a session
/// with: a row that settled while we were stopped is covered at start.
pub async fn sweep_former_member_sessions(host: &dyn FriendHost) {
    let Ok(owner) = state::owner(host) else {
        return;
    };
    let Ok(peers) = state::db_call!(host, "read the group peers", move |conn| {
        rekindle_db::repo::group_dm_peers::all(conn, &owner)
    })
    .await
    else {
        return;
    };
    for peer in peers {
        end_former_member_sessions(host, &peer).await;
    }
}

/// Delete our ended admissions past their age (`group_dm_own_ended`), once
/// at unlock: a row otherwise goes only at the next end, and a device that
/// ends nothing more would keep it (fifth review of #124, finding 1).
pub async fn sweep_own_ended(host: &dyn FriendHost) {
    let Ok(owner) = state::owner(host) else {
        return;
    };
    let now = host.clock().now_ms_i64();
    if let Ok(gone) = state::db_call!(host, "sweep our ended admissions", move |conn| {
        rekindle_db::repo::group_dm_own_ended::prune(conn, &owner, now)
    })
    .await
    {
        if gone > 0 {
            tracing::debug!(gone, "ended group admissions past their age deleted");
        }
    }
}

/// Whether `sender`'s `PreKeyRejected` by message may reach its handler
/// although the friend gate admits none from a peer who is not our friend
/// (defect 103; run 5 of #124's proof): they are on a roster of a group we
/// hold or are a group's marked pairwise peer, and our active session with
/// them is our own unanswered init, the only one a rejection can name
/// (`prekeys::on_rejected` then checks that it names it). Both are read
/// from the store, so a restart or a teardown between our init and their
/// notice does not drop it. A stranger's notice, or one from a member we
/// hold no unanswered init toward, is dropped before it is opened; an
/// unreadable store admits nothing.
pub(crate) async fn refusal_admitted(host: &dyn FriendHost, sender: &str) -> bool {
    let Ok(owner) = state::owner(host) else {
        return false;
    };
    let member = member_profile(host, sender).await.is_some() || {
        let owner = owner.clone();
        state::db_call!(host, "read the group peers", move |conn| {
            rekindle_db::repo::group_dm_peers::all(conn, &owner)
        })
        .await
        .is_ok_and(|peers| peers.iter().any(|p| p == sender))
    };
    if !member {
        return false;
    }
    let (Ok(db), Ok(owner), Ok(peer)) = (
        host.db(),
        <[u8; 32]>::try_from(hex::decode(&owner).unwrap_or_default().as_slice()),
        crate::operations::dm::frame::peer_address(sender),
    ) else {
        return false;
    };
    rekindle_db::ratchet::has_pending_init(&db, &owner, &peer)
        .await
        .unwrap_or_else(|e| {
            tracing::warn!(error = %e, "session unreadable; a member's refusal is dropped");
            false
        })
}

/// Mark `peer` a group's pairwise peer (a group frame opened our session
/// with them), unless they are our friend: only such a peer's sessions
/// end once nothing shared remains ([`end_former_member_sessions`]).
pub(crate) async fn opened_by_group(host: &dyn FriendHost, peer: &str) {
    let Ok(owner) = state::owner(host) else {
        return;
    };
    let peer = peer.to_owned();
    if let Err(e) = state::db_call!(host, "mark a group peer", move |conn| {
        rekindle_db::repo::group_dm_peers::mark(conn, &owner, &peer)
    })
    .await
    {
        tracing::warn!(error = %e, "group peer not marked");
    }
}
