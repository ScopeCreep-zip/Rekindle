//! A group's lifecycle (plan E2.6): create, an invite received, accept,
//! decline, leave, a member's key, a member gone, and our key's rotation.
//! Each returns the frame to send and the members to send it to over their
//! pairwise sessions; the Host adapter (slice G2b) sends them.
//!
//! On any leave, decline or block every remaining member rotates its own
//! key (epoch + 1) and resends it; no member is elected to rotate. A
//! member's first key (its accept) is answered with our current key, so
//! two joiners who accepted in either order both end up holding each
//! other's key.

use rekindle_codec::capnp_codec::direct::{
    GroupDmAccept, GroupDmDecline, GroupDmInvite, GroupDmLeave, GroupId,
};
use rekindle_secrets::group_dm::GroupSenderKey;
use rekindle_types::group_dm::GroupDmRosterMember;
use rekindle_types::subscription_events::{GroupDmEvent, GroupDmMember};

use crate::error::DmError;
use crate::group::{self, group_id_hex, KeyUpdate, Roster};
use crate::ports::{AdmissionChanged, GroupDmDeps, GroupState, PendingInvite, RendezvousMint};
use crate::sender_key;

mod grow;
pub use grow::{grow, on_roster_grow, Grown};

/// A frame and the members to send it to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outbound<F, Recipient = String> {
    pub frame: F,
    pub to: Vec<Recipient>,
}

/// A group we created, and the invite to send to each other member, one
/// frame each (its own rendezvous slot and writer, plan decision 67).
#[derive(Debug, Clone)]
pub struct Created {
    pub group: GroupState,
    pub invites: Vec<Outbound<GroupDmInvite>>,
}

/// The signed invite as one frame per member of `to`, each with its own
/// slot and writer from `mint`.
pub(crate) fn per_recipient(
    signed: &GroupDmInvite,
    to: Vec<String>,
    mint: &RendezvousMint,
) -> Result<Vec<Outbound<GroupDmInvite>>, DmError> {
    to.into_iter()
        .map(|member| {
            Ok(Outbound {
                frame: group::for_recipient(signed, &member, mint)?,
                to: vec![member],
            })
        })
        .collect()
}

async fn member<D: GroupDmDeps + ?Sized>(deps: &D, identity: &str) -> GroupDmMember {
    GroupDmMember {
        public_key: identity.to_owned(),
        display_name: deps.display_name(identity).await,
    }
}

async fn held_group<D: GroupDmDeps + ?Sized>(
    deps: &D,
    group_id: &GroupId,
) -> Result<GroupState, DmError> {
    deps.group(group_id)
        .await?
        .ok_or_else(|| DmError::UnknownGroup(group_id_hex(group_id)))
}

async fn own_key<D: GroupDmDeps + ?Sized>(
    deps: &D,
    group: &GroupState,
) -> Result<GroupSenderKey, DmError> {
    let me = deps.own_identity();
    deps.latest_sender_key(&group.group_id, &me)
        .await?
        .ok_or(DmError::KeyMissing {
            member: me,
            epoch: group.epoch,
        })
}

async fn own_chain<D: GroupDmDeps + ?Sized>(
    deps: &D,
    group_id: &GroupId,
) -> Result<String, DmError> {
    deps.chain(group_id, &deps.own_identity())
        .await?
        .ok_or_else(|| DmError::ChainMissing(group_id_hex(group_id)))
}

/// `who`'s membership generation in `roster`: the admission it holds.
fn generation_of(roster: &Roster, who: &str) -> Result<[u8; 16], DmError> {
    roster
        .member(who)
        .map(|m| m.membership_generation)
        .ok_or_else(|| DmError::NotOnRoster(who.to_owned()))
}

/// Our key frame, speaking for our admission in `roster`.
fn key_frame(
    roster: &Roster,
    me: &str,
    group_id: GroupId,
    key: &GroupSenderKey,
    chain: &str,
) -> Result<GroupDmAccept, DmError> {
    Ok(GroupDmAccept {
        group_id,
        epoch: key.epoch(),
        sender_key: *key.as_bytes(),
        chain_record_key: chain.to_owned(),
        membership_generation: generation_of(roster, me)?,
    })
}

/// Create a group named `name` of `own` (us, the creator, first on the
/// roster) and `others`, with our first sending key and our group chain
/// `own_chain` (carried in the signed invite). `group_id` is fresh
/// ([`group::new_group_id`]): the host made our chain for it first, and
/// minted the group's rendezvous record `mint` (plan decision 67 item 3):
/// each roster member takes the slot of its roster position, and each
/// invite carries its recipient's writer only.
///
/// # Errors
/// An invalid name or roster, `own` not our identity, or storage.
pub async fn create<D: GroupDmDeps + ?Sized>(
    deps: &D,
    group_id: GroupId,
    name: &str,
    own: GroupDmRosterMember,
    others: Vec<GroupDmRosterMember>,
    own_chain: &str,
    mint: &RendezvousMint,
) -> Result<Created, DmError> {
    let _membership = deps.membership_gate().lock().await;
    group::check_name(name)?;
    let me = deps.own_identity();
    if own.identity != me {
        return Err(DmError::InvalidRoster("the creator is not us".into()));
    }
    let roster = Roster::new(
        std::iter::once(own)
            .chain(others)
            .map(|mut member| {
                member.membership_generation = [0; 16];
                member
            })
            .collect(),
    )?;
    let key = sender_key::mint_first(deps.rng());
    let slots: Vec<u8> = (0..roster.members().len())
        .map(|i| u8::try_from(i).expect("a roster of at most eight"))
        .collect();
    let plan = group::RendezvousPlan {
        record_key: &mint.record_key,
        slots: &slots,
    };
    let invite = group::build_invite(group_id, name, &roster, &key, own_chain, plan, |m| {
        deps.sign_identity(m)
    })?;
    let to = roster.others(&me);
    let invites = per_recipient(&invite, to, mint)?;
    let own_slot = group::for_recipient(&invite, &me, mint)?;
    let state = GroupState {
        group_id,
        name: name.to_owned(),
        epoch: key.epoch(),
        roster,
        created_at_ms: deps.now_ms(),
    };
    deps.insert_group(&state).await?;
    deps.put_sender_key(&group_id, &me, &key).await?;
    deps.put_chain(&group_id, &me, own_chain).await?;
    deps.put_rendezvous(&group_id, &group::rendezvous_of(&own_slot, &me)?)
        .await?;
    deps.publish(GroupDmEvent::Joined {
        group_id: group_id_hex(&group_id),
        member: member(deps, &me).await,
    });
    Ok(Created {
        group: state,
        invites,
    })
}

/// A creator's invite over `from`'s session: verified, we are on its
/// roster, and held until we answer it.
///
/// # Errors
/// It does not verify, we are not on it, we already hold the group, or
/// storage.
pub async fn on_invite<D: GroupDmDeps + ?Sized>(
    deps: &D,
    from: &str,
    invite: GroupDmInvite,
) -> Result<(), DmError> {
    let _membership = deps.membership_gate().lock().await;
    let roster = group::verify_invite(&invite, from)?;
    let me = deps.own_identity();
    if !roster.contains(&me) {
        return Err(DmError::NotOnRoster(me));
    }
    if deps.group(&invite.group_id).await?.is_some() {
        return Err(DmError::AlreadyMember(group_id_hex(&invite.group_id)));
    }
    // This invite is a new admission: a pairwise session an earlier one
    // left with a co-member (a declined invite's departure, a leave) ends
    // here, before anything of this one can arrive (a group frame from a
    // member of a group or invite we do not hold is refused at admission),
    // so what the members send while it is pending stays, and our first
    // key at accept goes by a fresh first contact.
    deps.end_previous_admission(
        &invite.group_id,
        from,
        &roster.others(&me),
        AdmissionChanged::Ours,
    )
    .await;
    let mut members = Vec::with_capacity(roster.members().len());
    for m in roster.members() {
        members.push(member(deps, &m.identity).await);
    }
    let event = GroupDmEvent::Invited {
        group_id: group_id_hex(&invite.group_id),
        name: invite.name.clone(),
        inviter: member(deps, from).await,
        members,
    };
    deps.stash_invite(&PendingInvite {
        from: from.to_owned(),
        invite,
    })
    .await?;
    deps.publish(event);
    Ok(())
}

/// Accept the pending invite to `group_id`: the group is ours, the
/// creator's key and chain are held, and our first key with our group
/// chain `own_chain` goes to every other member.
///
/// # Errors
/// No such invite, or storage.
pub async fn accept<D: GroupDmDeps + ?Sized>(
    deps: &D,
    group_id: &GroupId,
    own_chain: &str,
) -> Result<Outbound<GroupDmAccept>, DmError> {
    let _membership = deps.membership_gate().lock().await;
    let pending = deps
        .take_invite(group_id)
        .await?
        .ok_or_else(|| DmError::UnknownGroup(group_id_hex(group_id)))?;
    let roster = group::verify_invite(&pending.invite, &pending.from)?;
    let me = deps.own_identity();
    let place = group::rendezvous_of(&pending.invite, &me)?;
    let key = sender_key::mint_first(deps.rng());
    let state = GroupState {
        group_id: *group_id,
        name: pending.invite.name.clone(),
        roster,
        epoch: key.epoch(),
        created_at_ms: deps.now_ms(),
    };
    deps.insert_group(&state).await?;
    let creator_key = GroupSenderKey::new(pending.invite.epoch, pending.invite.creator_sender_key);
    deps.put_sender_key(group_id, &pending.from, &creator_key)
        .await?;
    deps.put_sender_key(group_id, &me, &key).await?;
    deps.put_chain(group_id, &pending.from, &pending.invite.creator_chain_key)
        .await?;
    deps.put_chain(group_id, &me, own_chain).await?;
    deps.put_rendezvous(group_id, &place).await?;
    deps.publish(GroupDmEvent::Joined {
        group_id: group_id_hex(group_id),
        member: member(deps, &me).await,
    });
    Ok(Outbound {
        frame: key_frame(&state.roster, &me, *group_id, &key, own_chain)?,
        to: state.roster.others(&me),
    })
}

/// Decline the pending invite to `group_id` and notify its signed roster.
///
/// # Errors
/// No such invite, or storage.
pub async fn decline<D: GroupDmDeps + ?Sized>(
    deps: &D,
    group_id: &GroupId,
) -> Result<Outbound<GroupDmDecline, GroupDmRosterMember>, DmError> {
    let _membership = deps.membership_gate().lock().await;
    let pending = deps
        .take_invite(group_id)
        .await?
        .ok_or_else(|| DmError::UnknownGroup(group_id_hex(group_id)))?;
    let me = deps.own_identity();
    let membership_generation = pending
        .invite
        .roster
        .iter()
        .find(|m| m.identity == me)
        .ok_or_else(|| DmError::NotOnRoster(me.clone()))?
        .membership_generation;
    Ok(Outbound {
        frame: GroupDmDecline {
            group_id: *group_id,
            membership_generation,
        },
        to: pending
            .invite
            .roster
            .into_iter()
            .filter(|m| m.identity != me)
            .collect(),
    })
}

/// Leave `group_id`: the group and its keys are deleted, and the leave
/// goes to every other member.
///
/// # Errors
/// No such group, or storage.
pub async fn leave<D: GroupDmDeps + ?Sized>(
    deps: &D,
    group_id: &GroupId,
) -> Result<Outbound<GroupDmLeave, GroupDmRosterMember>, DmError> {
    let _membership = deps.membership_gate().lock().await;
    let group = held_group(deps, group_id).await?;
    let me = deps.own_identity();
    let membership_generation = group
        .roster
        .member(&me)
        .ok_or_else(|| DmError::NotOnRoster(me.clone()))?
        .membership_generation;
    deps.delete_group(group_id).await?;
    deps.publish(GroupDmEvent::Left {
        group_id: group_id_hex(group_id),
        member: member(deps, &me).await,
    });
    Ok(Outbound {
        frame: GroupDmLeave {
            group_id: *group_id,
            epoch: group.epoch,
            membership_generation,
        },
        to: group
            .roster
            .into_members()
            .into_iter()
            .filter(|m| m.identity != me)
            .collect(),
    })
}

/// Our key's next epoch in `group_id`, to every other member.
///
/// # Errors
/// No such group or key, epochs exhausted, or storage.
pub async fn rotate_own_key<D: GroupDmDeps + ?Sized>(
    deps: &D,
    group_id: &GroupId,
) -> Result<Outbound<GroupDmAccept>, DmError> {
    let _membership = deps.membership_gate().lock().await;
    let group = held_group(deps, group_id).await?;
    rotate_in(deps, &group, &group.roster).await
}

async fn rotate_in<D: GroupDmDeps + ?Sized>(
    deps: &D,
    group: &GroupState,
    roster: &Roster,
) -> Result<Outbound<GroupDmAccept>, DmError> {
    let me = deps.own_identity();
    let next = sender_key::rotate(&own_key(deps, group).await?, deps.rng())?;
    let chain = own_chain(deps, &group.group_id).await?;
    deps.put_sender_key(&group.group_id, &me, &next).await?;
    deps.update_group(&group.group_id, roster, next.epoch())
        .await?;
    deps.publish(GroupDmEvent::KeyRotated {
        group_id: group_id_hex(&group.group_id),
        member: member(deps, &me).await,
        epoch: next.epoch(),
    });
    Ok(Outbound {
        frame: key_frame(roster, &me, group.group_id, &next, &chain)?,
        to: roster.others(&me),
    })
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

/// A member's sending key (its accept, or a rotation's resend) over
/// `from`'s session. Epochs only move up. A member's first key is a join,
/// answered with our current key to that member.
///
/// # Errors
/// No such group, `from` not on it, an older or conflicting key, or
/// storage.
pub async fn on_member_key<D: GroupDmDeps + ?Sized>(
    deps: &D,
    from: &str,
    frame: &GroupDmAccept,
) -> Result<Option<Outbound<GroupDmAccept>>, DmError> {
    let _membership = deps.membership_gate().lock().await;
    let group = held_group(deps, &frame.group_id).await?;
    if !group.roster.contains(from) || from == deps.own_identity() {
        return Err(DmError::NotOnRoster(from.to_owned()));
    }
    // A key of an admission our roster does not show is not applied: its
    // grow has not reached us (the transport defers such a frame before
    // its session is stored), or it is of an ended admission.
    if frame.membership_generation != generation_of(&group.roster, from)? {
        return Err(DmError::AdmissionNotHeld(from.to_owned()));
    }
    let incoming = GroupSenderKey::new(frame.epoch, frame.sender_key);
    let held = deps.latest_sender_key(&frame.group_id, from).await?;
    group::key_update(held.as_ref(), &incoming)?;
    deps.put_chain(&frame.group_id, from, &frame.chain_record_key)
        .await?;
    if group::key_update(held.as_ref(), &incoming)? == KeyUpdate::Duplicate {
        return Ok(None);
    }
    deps.put_sender_key(&frame.group_id, from, &incoming)
        .await?;
    let gid = group_id_hex(&frame.group_id);
    if held.is_some() {
        deps.publish(GroupDmEvent::KeyRotated {
            group_id: gid,
            member: member(deps, from).await,
            epoch: incoming.epoch(),
        });
        return Ok(None);
    }
    deps.publish(GroupDmEvent::Joined {
        group_id: gid,
        member: member(deps, from).await,
    });
    let ours = own_key(deps, &group).await?;
    let chain = own_chain(deps, &frame.group_id).await?;
    Ok(Some(Outbound {
        frame: key_frame(
            &group.roster,
            &deps.own_identity(),
            frame.group_id,
            &ours,
            &chain,
        )?,
        to: vec![from.to_owned()],
    }))
}

/// A member's `StreamRecord{group_id}` over `from`'s session: the record
/// it announces replaces `from`'s own group chain (never another
/// member's).
///
/// # Errors
/// No such group, `from` not on it (or us), or storage.
pub async fn on_member_chain<D: GroupDmDeps + ?Sized>(
    deps: &D,
    from: &str,
    group_id: &GroupId,
    record_key: &str,
) -> Result<(), DmError> {
    let _membership = deps.membership_gate().lock().await;
    let group = held_group(deps, group_id).await?;
    if !group.roster.contains(from) || from == deps.own_identity() {
        return Err(DmError::NotOnRoster(from.to_owned()));
    }
    deps.put_chain(group_id, from, record_key).await
}

/// Seal `plaintext` (a content kind or typing) as our entry in
/// `group_id`, under our current key.
///
/// # Errors
/// No such group or key, the cipher, or storage.
pub async fn seal_for_send<D: GroupDmDeps + ?Sized>(
    deps: &D,
    group_id: &GroupId,
    plaintext: &[u8],
) -> Result<rekindle_codec::capnp_codec::direct::GroupContent, DmError> {
    let group = held_group(deps, group_id).await?;
    let key = own_key(deps, &group).await?;
    sender_key::seal(&key, *group_id, &deps.own_identity(), plaintext)
}

/// Open `from`'s entry: `from` on the roster, the entry at its current
/// epoch (older is refused, newer waits for its key).
///
/// # Errors
/// No such group, `from` not on it, the epoch, the cipher, or storage.
pub async fn open_received<D: GroupDmDeps + ?Sized>(
    deps: &D,
    from: &str,
    content: &rekindle_codec::capnp_codec::direct::GroupContent,
) -> Result<Vec<u8>, DmError> {
    let group = held_group(deps, &content.group_id).await?;
    if !group.roster.contains(from) {
        return Err(DmError::NotOnRoster(from.to_owned()));
    }
    let key = deps
        .latest_sender_key(&content.group_id, from)
        .await?
        .ok_or_else(|| DmError::KeyMissing {
            member: from.to_owned(),
            epoch: content.epoch,
        })?;
    sender_key::open(&key, from, content)
}

#[cfg(test)]
#[path = "lifecycle/tests.rs"]
mod tests;
