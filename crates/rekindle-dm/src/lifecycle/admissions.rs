//! Departures (a leave, a decline, a removal) and the admissions a signed
//! roster ended (defect 83): a member's generation a departure or a
//! re-admission replaced is recorded, so a key frame naming it is told
//! from one whose admission has not reached us yet.

use rekindle_codec::capnp_codec::direct::{GroupDmAccept, GroupDmDecline, GroupDmLeave, GroupId};
use rekindle_types::subscription_events::GroupDmEvent;

use super::{generation_of, held_group, member, rotate_in, Outbound};
use crate::error::DmError;
use crate::group::group_id_hex;
use crate::ports::{GroupDmDeps, GroupState};

/// The first admission's generation (`create`, `on_invite`): every grow
/// re-admitting a member mints a non-zero one.
const FIRST_ADMISSION: [u8; 16] = [0; 16];

/// What a member's key frame naming an admission generation is to us.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAdmission {
    /// The admission our roster shows for them: applied.
    Current,
    /// One our roster ended: one it showed before the one it shows now (a
    /// departure or a re-admission recorded it in `ended`), or the first
    /// admission's while it shows a later one. Stale, consumed unapplied.
    Ended,
    /// One never seen: its grow has not reached us. Deferred.
    NotYet,
}

/// How a key frame naming `generation` stands against the roster's
/// `current` generation for its sender and the generations of theirs it
/// `ended` (defect 83, review of #124 S2).
#[must_use]
pub fn key_admission(current: [u8; 16], ended: &[[u8; 16]], generation: [u8; 16]) -> KeyAdmission {
    if generation == current {
        KeyAdmission::Current
    } else if generation == FIRST_ADMISSION || ended.contains(&generation) {
        KeyAdmission::Ended
    } else {
        KeyAdmission::NotYet
    }
}

/// How a key frame stands against both admissions it is bound to (#124):
/// its sender's (`sent`) and ours as its recipient (`received`). Stale when
/// either ended, waiting when either has not reached us, applied only when
/// both are the ones our roster shows.
#[must_use]
pub fn both_admissions(sent: KeyAdmission, received: KeyAdmission) -> KeyAdmission {
    match (sent, received) {
        (KeyAdmission::Ended, _) | (_, KeyAdmission::Ended) => KeyAdmission::Ended,
        (KeyAdmission::NotYet, _) | (_, KeyAdmission::NotYet) => KeyAdmission::NotYet,
        (KeyAdmission::Current, KeyAdmission::Current) => KeyAdmission::Current,
    }
}

/// [`key_admission`] for `member` of the held `group`.
///
/// # Errors
/// `member` is not on the roster, or storage.
pub(crate) async fn admission_of<D: GroupDmDeps + ?Sized>(
    deps: &D,
    group: &GroupState,
    member: &str,
    generation: [u8; 16],
) -> Result<KeyAdmission, DmError> {
    let current = generation_of(&group.roster, member)?;
    if generation == current {
        return Ok(KeyAdmission::Current);
    }
    let ended = deps.ended_admissions(&group.group_id, member).await?;
    Ok(key_admission(current, &ended, generation))
}

/// `who` is gone from `group_id` (its leave, its decline, or our block of
/// it): off our roster, its keys deleted, and our key rotated to the rest.
///
/// # Errors
/// No such group, `who` not on it, or storage.
pub async fn remove_member<D: GroupDmDeps + ?Sized>(
    deps: &D,
    group_id: &GroupId,
    who: &str,
) -> Result<Outbound<GroupDmAccept>, DmError> {
    let _membership = deps.membership_gate().lock().await;
    let group = held_group(deps, group_id).await?;
    remove_from(deps, &group, who).await
}

async fn remove_from<D: GroupDmDeps + ?Sized>(
    deps: &D,
    group: &GroupState,
    who: &str,
) -> Result<Outbound<GroupDmAccept>, DmError> {
    let group_id = &group.group_id;
    if who == deps.own_identity() {
        return Err(DmError::InvalidRoster("we leave with leave()".into()));
    }
    let roster = group
        .roster
        .without(who)
        .ok_or_else(|| DmError::NotOnRoster(who.to_owned()))?;
    // Their admission ends here: a key of it that arrives later (a copy
    // on their chain, a retried row) is stale, not pending a grow.
    deps.end_admission(group_id, who, generation_of(&group.roster, who)?)
        .await?;
    deps.delete_member_keys(group_id, who).await?;
    deps.publish(GroupDmEvent::Left {
        group_id: group_id_hex(group_id),
        member: member(deps, who).await,
    });
    rotate_in(deps, group, &roster).await
}

/// A member's `GroupDmLeave` over `from`'s session.
///
/// # Errors
/// Storage or key rotation failed.
pub async fn on_member_left<D: GroupDmDeps + ?Sized>(
    deps: &D,
    from: &str,
    leave: &GroupDmLeave,
) -> Result<Option<Outbound<GroupDmAccept>>, DmError> {
    on_departure(deps, &leave.group_id, from, leave.membership_generation).await
}

/// An invitee's `GroupDmDecline` over `from`'s session: it held our key
/// from the invite, so it leaves as a member does.
///
/// # Errors
/// Storage or key rotation failed.
pub async fn on_decline<D: GroupDmDeps + ?Sized>(
    deps: &D,
    from: &str,
    decline: &GroupDmDecline,
) -> Result<Option<Outbound<GroupDmAccept>>, DmError> {
    on_departure(deps, &decline.group_id, from, decline.membership_generation).await
}

async fn on_departure<D: GroupDmDeps + ?Sized>(
    deps: &D,
    group_id: &GroupId,
    from: &str,
    generation: [u8; 16],
) -> Result<Option<Outbound<GroupDmAccept>>, DmError> {
    let _membership = deps.membership_gate().lock().await;
    let Some(group) = deps.group(group_id).await? else {
        return Ok(None);
    };
    if group
        .roster
        .member(from)
        .is_none_or(|m| m.membership_generation != generation)
    {
        return Ok(None);
    }
    remove_from(deps, &group, from).await.map(Some)
}
