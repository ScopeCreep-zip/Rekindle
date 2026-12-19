//! A group's entries: ours sealed under our current key, a member's opened
//! with that member's key of the epoch the entry names.
//!
//! An entry's epoch is bound into its AD with the group and the sender, and
//! entries reach us only from the writer's own chain or over its pairwise
//! session. So an entry a member sealed before it rotated opens with the
//! key of that epoch while we hold it: refusing it would lose the message
//! and protect nothing, since a rotation protects what is sealed after a
//! leave, the sender's act. An inbound Megolm session is looked up the same
//! way, by the session id the event names (matrix-rust-sdk,
//! `machine/mod.rs` `decrypt_megolm_events`).

use rekindle_codec::capnp_codec::direct::{GroupContent, GroupId};

use super::{held_group, own_key};
use crate::error::DmError;
use crate::ports::GroupDmDeps;
use crate::sender_key;

/// Seal `plaintext` (a content kind or typing) as our entry in
/// `group_id`, under our current key.
///
/// # Errors
/// No such group or key, the cipher, or storage.
pub async fn seal_for_send<D: GroupDmDeps + ?Sized>(
    deps: &D,
    group_id: &GroupId,
    plaintext: &[u8],
) -> Result<GroupContent, DmError> {
    let group = held_group(deps, group_id).await?;
    let key = own_key(deps, &group).await?;
    sender_key::seal(&key, *group_id, &deps.own_identity(), plaintext)
}

/// Open `from`'s entry: `from` on the roster, the entry opened with
/// `from`'s key of the entry's epoch. A key not held waits when the epoch
/// is newer than every key of `from` we hold (`KeyMissing`), and is
/// refused when older (`StaleEpoch`: a key we never had or dropped).
///
/// # Errors
/// No such group, `from` not on it, the epoch, the cipher, or storage.
pub async fn open_received<D: GroupDmDeps + ?Sized>(
    deps: &D,
    from: &str,
    content: &GroupContent,
) -> Result<Vec<u8>, DmError> {
    let group = held_group(deps, &content.group_id).await?;
    if !group.roster.contains(from) {
        return Err(DmError::NotOnRoster(from.to_owned()));
    }
    if let Some(key) = deps
        .sender_key(&content.group_id, from, content.epoch)
        .await?
    {
        return sender_key::open(&key, from, content);
    }
    // Not held: the newest key's epoch decides, by the same check the
    // cipher runs (`group::check_frame_epoch`).
    let newest = deps
        .latest_sender_key(&content.group_id, from)
        .await?
        .ok_or_else(|| DmError::KeyMissing {
            member: from.to_owned(),
            epoch: content.epoch,
        })?;
    sender_key::open(&newest, from, content)
}
