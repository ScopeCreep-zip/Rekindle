//! Group DMs on both hosts (plan E2.6 G2b): the Host-facing operations
//! over `rekindle-dm`'s lifecycle (through `FriendHost::group_dm`), their
//! pairwise control frames, the receive arms and the group admission.
//!
//! Every lifecycle step returns a frame and the members it goes to; each
//! goes over that member's pairwise session: an entry of our DM chain to an
//! accepted friend (plan RV2c, [`crate::operations::dm::friend_control`]),
//! a `friend_handshake` outbox row to any other member
//! ([`crate::operations::dm::handshake::enqueue_when_ready`]), sent until
//! it settles and survives a restart. The keys inside are never
//! printed.

pub(crate) mod admission;
pub mod content;
mod inbound;
pub mod lobby;
mod pairwise;
pub mod receive;
mod rename;
pub mod rendezvous;
pub mod retire;
mod review;
mod room;
pub use rename::rename;
pub use room::create_from;
mod view;

pub use admission::admitted;
pub(crate) use admission::invited_member;
pub use content::send;
pub use inbound::apply;
pub(crate) use inbound::on_stream_record;
pub(crate) use pairwise::member_profile;
pub use pairwise::GroupFirstContact;
pub(crate) use pairwise::{
    drop_sessions, member_bundle, opened_by_group, opens_member_session, refusal_admitted,
};
pub use pairwise::{
    end_former_member_sessions, end_previous_admission, sweep_former_member_sessions,
    sweep_own_ended,
};
pub use review::{key_changes, send_reviewed};
pub use view::{find, list, messages};
#[path = "mod_first_contact.rs"]
pub(crate) mod first_contact;

use rekindle_codec::capnp_codec::direct::{DirectBody, GroupDmAccept, GroupId};
use rekindle_dm::{DmError, Outbound};

use crate::operations::dm::friend_control;
use rekindle_types::group_dm::GroupDmRosterMember;
use rekindle_types::subscription_events::ConversationContext;

use crate::operations::friend::{state, FriendError, FriendHost};

/// A lifecycle error, as the operations report it.
pub(crate) fn friend_error(e: &DmError) -> FriendError {
    match e {
        DmError::UnknownGroup(_) => FriendError::NotFound(e.to_string()),
        DmError::AlreadyMember(_)
        | DmError::StaleEpoch { .. }
        | DmError::ConflictingKey(_)
        | DmError::AdmissionEnded
        | DmError::StaleInvite => FriendError::Conflict(e.to_string()),
        DmError::Storage(_) | DmError::Crypto(_) | DmError::EpochExhausted => {
            FriendError::Failed(e.to_string())
        }
        DmError::InvalidRoster(_)
        | DmError::InvalidName(_)
        | DmError::BadSignature
        | DmError::NotOnRoster(_)
        | DmError::Codec(_)
        | DmError::KeyMissing { .. } => FriendError::Invalid(e.to_string()),
        DmError::ChainMissing(_) | DmError::AdmissionNotHeld => {
            FriendError::NotReady(e.to_string())
        }
    }
}

/// The conversation of the group `id`.
fn conversation(id: &GroupId) -> ConversationContext {
    ConversationContext::GroupDm {
        group_id: rekindle_dm::group::group_id_hex(id),
    }
}

/// A group id as a frontend names it: 32 lowercase hex.
///
/// # Errors
/// `Invalid` when it is not.
pub fn parse_group_id(text: &str) -> Result<GroupId, FriendError> {
    let bytes =
        hex::decode(text).map_err(|_| FriendError::Invalid("group id is not hex".into()))?;
    bytes
        .try_into()
        .map_err(|_| FriendError::Invalid("group id is not 16 bytes".into()))
}

/// Commit `out`'s frame to every member it names: an entry of our DM chain
/// to a member who is our accepted friend (plan RV2c,
/// [`friend_control::enqueue_when_ready`]), a handshake row to any other.
/// A member whose session cannot be opened yet (their prekey record not
/// readable) gets the frame committed to wait for it
/// ([`crate::operations::dm::handshake::enqueue_when_ready`], finding GA1): the step is committed
/// at once and sent when the session opens. A member whose row could not
/// be framed or stored does not stop the rest; the first such error is
/// returned once all were tried.
///
/// # Errors
/// A row to some member could not be framed or stored.
pub(crate) async fn send_pairwise<F>(
    host: &dyn FriendHost,
    out: Outbound<F>,
    wrap: fn(F) -> DirectBody,
) -> Result<(), FriendError> {
    let body = wrap(out.frame);
    let mut first_error = None;
    for to in &out.to {
        if let Err(e) = friend_control::enqueue_when_ready(host, to, &body).await {
            tracing::warn!(to = %to, kind = ?body.type_id(), error = %e,
                "group frame not committed to this member");
            first_error.get_or_insert(e);
        }
    }
    first_error.map_or(Ok(()), Err)
}

/// Send our key frame `out`, one copy per recipient naming that
/// recipient's admission in the roster we hold (`rekindle_dm::key_copies`,
/// #124), each committed to its own row as [`send_pairwise`] does.
///
/// # Errors
/// The group is no longer held, or a member's row.
pub(crate) async fn send_key_frames(
    host: &dyn FriendHost,
    out: Outbound<GroupDmAccept>,
) -> Result<(), FriendError> {
    let deps = host.group_dm()?;
    let copies = rekindle_dm::key_copies(deps.as_ref(), out)
        .await
        .map_err(|e| friend_error(&e))?;
    let mut first_error = None;
    for (to, frame) in copies {
        let body = DirectBody::GroupDmAccept(frame);
        if let Err(e) = friend_control::enqueue_when_ready(host, &to, &body).await {
            tracing::warn!(peer_tag = %rekindle_utils::log_scrub::tag(&to), error = %e, "group key frame not committed to this member");
            first_error.get_or_insert(e);
        }
    }
    first_error.map_or(Ok(()), Err)
}

/// Create a group named `name` of us and `members` (our friends, 2-7 of
/// them): our chain first, then the signed invite to each member. The new
/// group's id.
///
/// # Errors
/// A member who is not a friend (we need their profile record), an
/// invalid name or roster, the chain record, storage, or a member's row.
pub async fn create(
    host: &dyn FriendHost,
    name: &str,
    members: &[String],
) -> Result<String, FriendError> {
    rekindle_dm::group::check_name(name).map_err(|e| friend_error(&e))?;
    // The roster names our profile: wait for the own-records stage to
    // hold it (live finding 24), as a friend request does.
    let own = crate::operations::friend::published_identity(host).await?;
    let others = friend_members(host, members)?;
    let me = GroupDmRosterMember {
        membership_generation: [0; 16],
        identity: own.public_key,
        profile_record_key: own.profile_dht_key,
        display_name: own.display_name,
    };
    let group_id = rekindle_dm::group::new_group_id(host.rng());
    let gid = rekindle_dm::group::group_id_hex(&group_id);
    // The group's gate across its chain and its store (G1): nothing below
    // takes it again, and no leave can run before the group exists.
    let gate = crate::operations::friend::ParticipantGate::lock(host, &gid).await;
    let chain = host.group_chain_writer(&gate, false).await?;
    let deps = host.group_dm()?;
    let mint = mint_rendezvous(host, &gid).await?;
    let created = rekindle_dm::create(
        deps.as_ref(),
        group_id,
        name,
        me,
        others,
        &chain.record_key,
        &mint,
    )
    .await
    .map_err(|e| friend_error(&e))?;
    // Stored: released before any send, which may take a member's gate
    // (no conversation gate is ever taken while a group's is held).
    drop(gate);
    host.sync_group_rendezvous().await;
    send_each(host, created.invites, DirectBody::GroupDmInvite).await?;
    Ok(gid)
}

/// [`send_pairwise`] for one frame per member (each its own rendezvous
/// slot and writer): every frame is tried, the first error returned.
async fn send_each<F>(
    host: &dyn FriendHost,
    outs: Vec<Outbound<F>>,
    wrap: fn(F) -> DirectBody,
) -> Result<(), FriendError> {
    let mut first_error = None;
    for out in outs {
        if let Err(e) = send_pairwise(host, out, wrap).await {
            first_error.get_or_insert(e);
        }
    }
    first_error.map_or(Ok(()), Err)
}

/// Mint `group_id`'s rendezvous record (plan decision 67 item 3) through
/// the pool, as a request inbox is (`inbox::new_inbox_for`): eight fresh
/// one-time writers, the record created locally under their schema and put
/// on the network by its owner subkey's one write ([`OPENED`]). The owner
/// keypair is never kept (the owner subkey is written once, here); the
/// writers go to the vault before any invite names the record.
///
/// [`OPENED`]: rekindle_types::dht_layout::group_rendezvous::OPENED
///
/// # Errors
/// The record could not be created or opened, or the vault write failed.
async fn mint_rendezvous(
    host: &dyn FriendHost,
    group_id: &str,
) -> Result<rekindle_dm::RendezvousMint, FriendError> {
    use rekindle_types::dht_layout::group_rendezvous as layout;
    let signers: Vec<rekindle_secrets::ed25519_dalek::SigningKey> = (0..layout::WRITERS)
        .map(|_| {
            let mut secret = zeroize::Zeroizing::new([0u8; 32]);
            host.rng().fill(secret.as_mut_slice());
            rekindle_secrets::ed25519_dalek::SigningKey::from_bytes(&secret)
        })
        .collect();
    let publics: [[u8; 32]; layout::WRITERS as usize] =
        std::array::from_fn(|i| signers[i].verifying_key().to_bytes());
    let pool = crate::operations::friend::inbox::records(host)?;
    let (lease, record_key, _owner) = pool
        .create(&rekindle_records::schema::group_rendezvous(&publics), None)
        .await
        .map_err(|e| FriendError::Failed(format!("group rendezvous not created: {e}")))?;
    let opened = pool
        .set(lease, layout::OWNER_SUBKEY, layout::OPENED.to_vec(), None)
        .await
        .and_then(|outcome| outcome.require_stored(layout::OWNER_SUBKEY));
    pool.release(lease).await;
    opened.map_err(|e| FriendError::Failed(format!("group rendezvous not opened: {e}")))?;
    let writers: Vec<String> = signers
        .iter()
        .map(rekindle_crypto::keypair_text::keypair_text_from_signing)
        .collect();
    let mint = rekindle_dm::RendezvousMint {
        record_key,
        writers,
    };
    host.keep_group_rendezvous(group_id, &mint)?;
    Ok(mint)
}

/// Grow `group_id`'s roster by `members` (our friends; plan E7.2 G8,
/// Xfire's "Invite users to room"): only its creator, up to eight. The
/// invite goes to each newcomer, who accepts or declines it on the E2.6
/// path, and the grow to each member already on it.
///
/// # Errors
/// Not a group we hold, we are not its creator, it would pass eight, a
/// member who is not a friend or is already on it, storage, or a row.
pub async fn invite(
    host: &dyn FriendHost,
    group_id: &str,
    members: &[String],
) -> Result<(), FriendError> {
    let id = parse_group_id(group_id)?;
    let deps = host.group_dm()?;
    let held = content::held(host, &id).await?;
    if let Some(reason) = rekindle_dm::invite_refused(&held.roster, &deps.own_identity()) {
        return Err(FriendError::Invalid(reason));
    }
    let max = rekindle_types::group_dm::MAX_MEMBERS;
    if held.roster.members().len() + members.len() > max {
        return Err(FriendError::Invalid(format!(
            "a group holds at most {max} members"
        )));
    }
    let added = friend_members(host, members)?;
    let mint = host
        .group_rendezvous_writers(group_id)?
        .ok_or_else(|| FriendError::Invalid("the group has no rendezvous record".into()))?;
    let grown = rekindle_dm::grow(deps.as_ref(), &id, added, &mint)
        .await
        .map_err(|e| friend_error(&e))?;
    let invited = send_each(host, grown.invites, DirectBody::GroupDmInvite).await;
    let told = send_each(host, grown.grows, DirectBody::GroupDmRosterGrow).await;
    invited.and(told)
}

/// `members` (each a friend the picker allows, GC3) as roster entries.
fn friend_members(
    host: &dyn FriendHost,
    members: &[String],
) -> Result<Vec<GroupDmRosterMember>, FriendError> {
    let mut others = Vec::with_capacity(members.len());
    for key in members {
        let friend = state::friend(host, key).ok_or_else(|| {
            FriendError::Invalid(format!("{} is not a friend", state::short_key(key)))
        })?;
        // The picker's own check (plan E2.6, GC3): it shows this reason.
        if let Some(reason) = rekindle_types::dto::friends::group_dm_block(&friend) {
            return Err(FriendError::Invalid(format!(
                "{}: {reason}",
                friend.display_name
            )));
        }
        let (profile, display_name) = friend
            .dht_record_key
            .map(|profile| (profile, friend.display_name))
            .ok_or_else(|| FriendError::Invalid("no profile record".into()))?;
        others.push(GroupDmRosterMember {
            membership_generation: [0; 16],
            identity: key.clone(),
            profile_record_key: profile,
            display_name,
        });
    }
    Ok(others)
}

/// Accept the pending invite to `group_id`: our chain first, then our
/// first key and chain go to every other member.
///
/// # Errors
/// No such invite, the chain record, storage, or a member's row.
pub async fn accept(host: &dyn FriendHost, group_id: &str) -> Result<(), FriendError> {
    let id = parse_group_id(group_id)?;
    let deps = host.group_dm()?;
    // The group's gate across the invite check, our chain and the accept
    // (G2, finding 4 of the third #113 review): no chain record is made,
    // written or saved for an invite that is gone (a repeated or late
    // accept, an accept after a leave); a leave takes the same gate.
    let gate = crate::operations::friend::ParticipantGate::lock(host, group_id).await;
    let invited = deps
        .invites()
        .await
        .map_err(|e| friend_error(&e))?
        .iter()
        .any(|pending| pending.invite.group_id == id);
    if !invited {
        return Err(FriendError::NotFound(
            "This group invite is no longer pending".into(),
        ));
    }
    let chain = host.group_chain_writer(&gate, false).await?;
    let out = rekindle_dm::accept(deps.as_ref(), &id, &chain.record_key)
        .await
        .map_err(|e| friend_error(&e))?;
    drop(gate);
    host.sync_group_rendezvous().await;
    send_key_frames(host, out).await
}

async fn send_departure(
    host: &dyn FriendHost,
    members: Vec<GroupDmRosterMember>,
    body: &DirectBody,
    creator: &str,
) -> Result<(), FriendError> {
    let mut first_error = None;
    for member in members {
        if let Err(e) =
            crate::operations::dm::handshake::enqueue_departure(host, member, body, creator).await
        {
            tracing::warn!(kind = ?body.type_id(), error = %e, "group departure not committed");
            first_error.get_or_insert(e);
        }
    }
    first_error.map_or(Ok(()), Err)
}

/// Decline the pending invite to `group_id` and queue notice to the roster.
///
/// # Errors
/// No such invite, storage, or a recipient's row.
pub async fn decline(host: &dyn FriendHost, group_id: &str) -> Result<(), FriendError> {
    let deps = host.group_dm()?;
    // Under the group's gate (finding 5 of the fourth #113 review): an
    // accept checks the invite, makes its chain and accepts under it, so
    // a decline never consumes the invite between its check and its chain.
    let gate = crate::operations::friend::ParticipantGate::lock(host, group_id).await;
    let id = parse_group_id(group_id)?;
    // The invite's signer, kept on each departure row it queues.
    let creator = deps
        .invites()
        .await
        .map_err(|e| friend_error(&e))?
        .into_iter()
        .find(|pending| pending.invite.group_id == id)
        .map(|pending| pending.from);
    let out = rekindle_dm::decline(deps.as_ref(), &id)
        .await
        .map_err(|e| friend_error(&e))?;
    drop(gate);
    let creator = creator.ok_or_else(|| FriendError::NotFound("the declined invite".into()))?;
    tracing::info!(
        recipients = out.to.len(),
        "group DM invite declined locally"
    );
    send_departure(
        host,
        out.to,
        &DirectBody::GroupDmDecline(out.frame),
        &creator,
    )
    .await
}

/// Leave `group_id`: our state of it is deleted and the leave goes to
/// every other member, who each rotate their own key. The outbox sends
/// each departure independently of the local deletion.
///
/// # Errors
/// No such group, storage, or a member's row.
pub async fn leave(host: &dyn FriendHost, group_id: &str) -> Result<(), FriendError> {
    let deps = host.group_dm()?;
    let id = parse_group_id(group_id)?;
    // Under the group chain's gate: an append already writing finishes
    // first, and none starts after the group is gone (defect 53).
    let gate = crate::operations::friend::ParticipantGate::lock(host, group_id).await;
    // The group's creator, kept on each departure row it queues.
    let creator = deps
        .group(&id)
        .await
        .map_err(|e| friend_error(&e))?
        .map(|g| g.roster.creator().identity.clone());
    let out = rekindle_dm::leave(deps.as_ref(), &id)
        .await
        .map_err(|e| friend_error(&e))?;
    let creator = creator.ok_or_else(|| FriendError::NotFound("the left group".into()))?;
    // Our chain in it goes with it, its re-sends cancelled (decision 67
    // item 2): the vault entry shares the dm variant, keyed by group id.
    host.forget_participant_writer(&gate);
    drop(gate);
    tracing::info!(recipients = out.to.len(), "group DM left locally");
    // The group is gone: our column's watch goes with its row, and, as its
    // creator, the writers we minted (plan decision 67 item 3).
    let sent = send_departure(host, out.to, &DirectBody::GroupDmLeave(out.frame), &creator).await;
    let forgot = host.forget_group_rendezvous(group_id);
    let owned = host.owned();
    host.scope()
        .spawn_or_drop("release departed group rendezvous", async move {
            owned.sync_group_rendezvous().await;
        });
    let result = sent.and(forgot);
    if result.is_ok() {
        tracing::info!("group DM leave committed and notices queued");
    }
    result
}

/// We blocked `peer` (`friend::block`, whose transaction dropped our
/// sessions with them): off every group's roster we share, its keys
/// deleted, and our key rotated to the rest of each.
///
/// # Errors
/// The groups could not be read; a group's rotation or a member's row.
pub async fn on_blocked(host: &dyn FriendHost, peer: &str) -> Result<(), FriendError> {
    let deps = host.group_dm()?;
    let groups = deps.groups().await.map_err(|e| friend_error(&e))?;
    let mut first_error = None;
    for group in groups.iter().filter(|g| g.roster.contains(peer)) {
        let sent = match rekindle_dm::remove_member(deps.as_ref(), &group.group_id, peer).await {
            Ok(out) => send_key_frames(host, out).await,
            Err(e) => Err(friend_error(&e)),
        };
        if let Err(e) = sent {
            first_error.get_or_insert(e);
        }
    }
    first_error.map_or(Ok(()), Err)
}
