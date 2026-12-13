//! Group-DM bodies (plan E2.6): 3-8 members, no governance, sender-owned
//! keys. Each member holds a random group sending key of its own and sends
//! it to every other member over their pairwise session (0x0120 from the
//! creator, 0x0121 from each joiner); content (0x0124) is sealed under the
//! sender's key and written to the sender's group chain. Signing, sealing
//! and verifying are `rekindle-dm`'s (slice G2); these are the bytes.

use rekindle_types::dht_layout::group_rendezvous as rendezvous;
use rekindle_types::group_dm::{GroupDmRosterMember, MAX_MEMBERS, MAX_NAME_CHARS, MIN_MEMBERS};
use rekindle_types::presence::limits::MAX_DISPLAY_NAME_LEN;

use crate::capnp_codec::direct::{bounded_text, data, fixed, list_len, public_key, record_key};
use crate::capnp_codec::{capnp_err, CodecError};
use crate::direct_capnp::{
    group_content, group_dm_accept, group_dm_decline, group_dm_invite, group_dm_leave,
    group_dm_rename, group_dm_roster_grow,
};

/// A group's id: 16 random bytes its creator mints.
pub type GroupId = [u8; 16];

/// 0x0120 GroupDmInvite, inside the ratchet to each invited member: the
/// signed roster and the creator's sending key.
#[derive(Clone, PartialEq, Eq)]
pub struct GroupDmInvite {
    pub group_id: GroupId,
    pub name: String,
    /// Every member, the creator included.
    pub roster: Vec<GroupDmRosterMember>,
    pub creator_sender_key: [u8; 32],
    /// The creator's key epoch.
    pub epoch: u32,
    /// The creator's identity signature over [`Self::signing_bytes`].
    pub signature: [u8; 64],
    /// The creator's group chain (a `dm_participant` record).
    pub creator_chain_key: String,
    /// The group's rendezvous record (plan decision 67 item 3), signed.
    pub rendezvous_key: String,
    /// The recipient's slot: its row (it writes) and column (it watches).
    pub slot: u8,
    /// The recipient's one-time writer of row [`Self::slot`] (keypair
    /// text), sealed to that recipient alone by the pairwise session.
    pub slot_writer: String,
    /// Each roster member's slot, in roster order, signed.
    pub slots: Vec<u8>,
}

/// The key is never printed.
impl std::fmt::Debug for GroupDmInvite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GroupDmInvite")
            .field("group_id", &hex::encode(self.group_id))
            .field("name", &self.name)
            .field("roster", &self.roster)
            .field("epoch", &self.epoch)
            .field("creator_chain_key", &self.creator_chain_key)
            .field("rendezvous_key", &self.rendezvous_key)
            .field("slot", &self.slot)
            .field("slots", &self.slots)
            .finish_non_exhaustive()
    }
}

/// Append `bytes` with its length (u32 big-endian) in front.
fn put_len_prefixed(out: &mut Vec<u8>, bytes: &[u8]) -> Result<(), CodecError> {
    out.extend_from_slice(&crate::capnp_codec::wire_len(bytes.len())?.to_be_bytes());
    out.extend_from_slice(bytes);
    Ok(())
}

impl GroupDmInvite {
    /// The bytes the creator signs: `GROUP_DM_INVITE ‖ group_id ‖ name ‖
    /// roster ‖ creator_chain_key ‖ epoch ‖ rendezvous_key ‖ slots`, every
    /// variable field length-prefixed, the roster in its order. The sending
    /// key, the recipient's `slot` and its `slot_writer` are not signed: the
    /// pairwise session already authenticates them to their one recipient,
    /// and a signature over a secret would make it a transferable artifact.
    /// What admission reads (who is on the roster, under which records, in
    /// which rendezvous row) is signed.
        pub fn signing_bytes(&self) -> Result<Vec<u8>, CodecError> {
        let mut out = rekindle_types::domains::GROUP_DM_INVITE.as_bytes().to_vec();
        out.extend_from_slice(&self.group_id);
        put_len_prefixed(&mut out, self.name.as_bytes())?;
        out.extend_from_slice(&list_len(&self.roster)?.to_be_bytes());
        for member in &self.roster {
            put_len_prefixed(&mut out, member.identity.as_bytes())?;
            put_len_prefixed(&mut out, member.profile_record_key.as_bytes())?;
            put_len_prefixed(&mut out, member.display_name.as_bytes())?;
            out.extend_from_slice(&member.membership_generation);
        }
        put_len_prefixed(&mut out, self.creator_chain_key.as_bytes())?;
        out.extend_from_slice(&self.epoch.to_be_bytes());
        put_len_prefixed(&mut out, self.rendezvous_key.as_bytes())?;
        put_len_prefixed(&mut out, &self.slots)?;
        Ok(out)
    }

    pub(super) fn write(&self, mut b: group_dm_invite::Builder<'_>) -> Result<(), CodecError> {
        b.set_group_id(&self.group_id);
        b.set_name(&self.name);
        let mut roster = b.reborrow().init_roster(list_len(&self.roster)?);
        for (i, member) in (0u32..).zip(&self.roster) {
            let mut m = roster.reborrow().get(i);
            m.set_identity(&member.identity);
            m.set_profile_record_key(&member.profile_record_key);
            m.set_display_name(&member.display_name);
            m.set_membership_generation(&member.membership_generation);
        }
        b.set_creator_sender_key(&self.creator_sender_key);
        b.set_epoch(self.epoch);
        b.set_signature(&self.signature);
        b.set_creator_chain_key(&self.creator_chain_key);
        b.set_rendezvous_key(&self.rendezvous_key);
        b.set_slot(self.slot);
        b.set_slot_writer(&self.slot_writer);
        b.set_slots(&self.slots);
        Ok(())
    }

    /// A roster outside 3-8 members, a member that is not an identity key
    /// with a profile record key, or an empty name or one past its bound is
    /// malformed.
    pub(super) fn read(r: group_dm_invite::Reader<'_>) -> Result<Self, CodecError> {
        let list = r.get_roster().map_err(|e| capnp_err(&e))?;
        let count = list.len() as usize;
        if !(MIN_MEMBERS..=MAX_MEMBERS).contains(&count) {
            return Err(CodecError::Deserialization(format!(
                "group roster of {count} members, want {MIN_MEMBERS}-{MAX_MEMBERS}"
            )));
        }
        let roster = list
            .iter()
            .map(|m| {
                Ok(GroupDmRosterMember {
                    membership_generation: fixed(m.get_membership_generation(), "roster membership generation")?,
                    identity: public_key(m.get_identity(), "roster identity")?,
                    profile_record_key: record_key(
                        m.get_profile_record_key(),
                        "roster profile record key",
                    )?,
                    display_name: bounded_text(
                        m.get_display_name(),
                        MAX_DISPLAY_NAME_LEN,
                        "roster display name",
                    )?,
                })
            })
            .collect::<Result<Vec<_>, CodecError>>()?;
        let name = bounded_text(r.get_name(), MAX_NAME_CHARS, "group name")?;
        if name.is_empty() {
            return Err(CodecError::Deserialization("empty group name".into()));
        }
        Ok(Self {
            group_id: fixed(r.get_group_id(), "group id")?,
            name,
            roster,
            creator_sender_key: fixed(r.get_creator_sender_key(), "creator sender key")?,
            epoch: r.get_epoch(),
            signature: fixed(r.get_signature(), "group invite signature")?,
            creator_chain_key: record_key(r.get_creator_chain_key(), "creator chain key")?,
            rendezvous_key: record_key(r.get_rendezvous_key(), "rendezvous key")?,
            slot: rendezvous_slot(r.get_slot())?,
            slot_writer: bounded_text(r.get_slot_writer(), MAX_WRITER_LEN, "slot writer")?,
            slots: rendezvous_slots(data(r.get_slots())?, count)?,
        })
    }
}

/// The longest one-time writer keypair text read (`VLD0:` key and secret).
const MAX_WRITER_LEN: usize = 256;

/// A slot is a row of the rendezvous record.
fn rendezvous_slot(slot: u8) -> Result<u8, CodecError> {
    if slot < rendezvous::WRITERS {
        Ok(slot)
    } else {
        Err(CodecError::Deserialization(format!(
            "rendezvous slot {slot} past {}",
            rendezvous::WRITERS
        )))
    }
}

/// One distinct slot per roster member.
fn rendezvous_slots(slots: Vec<u8>, members: usize) -> Result<Vec<u8>, CodecError> {
    if slots.len() != members {
        return Err(CodecError::Deserialization(format!(
            "{} rendezvous slots for {members} members",
            slots.len()
        )));
    }
    let mut seen = 0u8;
    for slot in &slots {
        let bit = 1u8 << rendezvous_slot(*slot)?;
        if seen & bit != 0 {
            return Err(CodecError::Deserialization(format!(
                "rendezvous slot {slot} given twice"
            )));
        }
        seen |= bit;
    }
    Ok(slots)
}

/// 0x0121 GroupDmAccept, inside the ratchet to each member: we joined, and
/// our sending key of `epoch` and our group chain. A rotation resends it.
#[derive(Clone, PartialEq, Eq)]
pub struct GroupDmAccept {
    pub group_id: GroupId,
    pub epoch: u32,
    pub sender_key: [u8; 32],
    /// Our group chain (a `dm_participant` record), authenticated by the
    /// pairwise session it travels on.
    pub chain_record_key: String,
    /// The admission of ours it speaks for: our membership generation in
    /// the roster we hold. A member holding us at another generation has
    /// not applied that admission yet and defers it (defect 83).
    pub membership_generation: [u8; 16],
    /// The recipient's admission it is for: their membership generation in
    /// the roster we hold when it is framed to them, one copy per
    /// recipient. A recipient whose admission it names has ended consumes
    /// it unopened, and one naming an admission of theirs they have not
    /// reached defers it: a key frame (or the first contact it opens) made
    /// for a member's previous admission never reaches the next one.
    pub recipient_generation: [u8; 16],
}

/// The key is never printed.
impl std::fmt::Debug for GroupDmAccept {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GroupDmAccept")
            .field("group_id", &hex::encode(self.group_id))
            .field("epoch", &self.epoch)
            .field("chain_record_key", &self.chain_record_key)
            .field(
                "membership_generation",
                &hex::encode(self.membership_generation),
            )
            .field(
                "recipient_generation",
                &hex::encode(self.recipient_generation),
            )
            .finish_non_exhaustive()
    }
}

impl GroupDmAccept {
    pub(super) fn write(&self, mut b: group_dm_accept::Builder<'_>) {
        b.set_group_id(&self.group_id);
        b.set_epoch(self.epoch);
        b.set_sender_key(&self.sender_key);
        b.set_chain_record_key(&self.chain_record_key);
        b.set_membership_generation(&self.membership_generation);
        b.set_recipient_generation(&self.recipient_generation);
    }

    pub(super) fn read(r: group_dm_accept::Reader<'_>) -> Result<Self, CodecError> {
        Ok(Self {
            group_id: fixed(r.get_group_id(), "group id")?,
            epoch: r.get_epoch(),
            sender_key: fixed(r.get_sender_key(), "group sender key")?,
            chain_record_key: record_key(r.get_chain_record_key(), "group chain key")?,
            membership_generation: fixed(r.get_membership_generation(), "membership generation")?,
            recipient_generation: fixed(r.get_recipient_generation(), "recipient generation")?,
        })
    }
}

/// 0x0122 GroupDmDecline, inside the ratchet to the creator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupDmDecline {
    pub group_id: GroupId,
    pub membership_generation: [u8; 16],
}

impl GroupDmDecline {
    pub(super) fn write(&self, mut b: group_dm_decline::Builder<'_>) {
        b.set_group_id(&self.group_id);
        b.set_membership_generation(&self.membership_generation);
    }

    pub(super) fn read(r: group_dm_decline::Reader<'_>) -> Result<Self, CodecError> {
        Ok(Self {
            group_id: fixed(r.get_group_id(), "group id")?,
            membership_generation: fixed(r.get_membership_generation(), "membership generation")?,
        })
    }
}

/// 0x0123 GroupDmLeave, inside the ratchet to each member: we left at our
/// key's `epoch`; every remaining member rotates its own key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupDmLeave {
    pub group_id: GroupId,
    pub epoch: u32,
    pub membership_generation: [u8; 16],
}

impl GroupDmLeave {
    pub(super) fn write(&self, mut b: group_dm_leave::Builder<'_>) {
        b.set_group_id(&self.group_id);
        b.set_epoch(self.epoch);
        b.set_membership_generation(&self.membership_generation);
    }

    pub(super) fn read(r: group_dm_leave::Reader<'_>) -> Result<Self, CodecError> {
        Ok(Self {
            group_id: fixed(r.get_group_id(), "group id")?,
            membership_generation: fixed(r.get_membership_generation(), "membership generation")?,
            epoch: r.get_epoch(),
        })
    }
}

/// 0x0125 GroupDmRosterGrow, inside the ratchet to each member already on
/// the roster (plan E7.2 G8): the creator's re-signed invite with the grown
/// roster and its sending key of the next epoch. `rekindle-dm` verifies it
/// as an invite and checks the held roster is its prefix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupDmRosterGrow {
    pub invite: GroupDmInvite,
}

impl GroupDmRosterGrow {
    pub(super) fn write(&self, b: group_dm_roster_grow::Builder<'_>) -> Result<(), CodecError> {
        self.invite.write(b.init_invite())?;
        Ok(())
    }

    pub(super) fn read(r: group_dm_roster_grow::Reader<'_>) -> Result<Self, CodecError> {
        Ok(Self {
            invite: GroupDmInvite::read(r.get_invite().map_err(|e| capnp_err(&e))?)?,
        })
    }
}

/// 0x0126 GroupDmRename, sealed inside a `GroupContent` inner only: the
/// creator's new name for the group (1-`MAX_NAME_CHARS` characters).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupDmRename {
    pub group_id: GroupId,
    pub name: String,
}

impl GroupDmRename {
    pub(super) fn write(&self, mut b: group_dm_rename::Builder<'_>) {
        b.set_group_id(&self.group_id);
        b.set_name(&self.name);
    }

    pub(super) fn read(r: group_dm_rename::Reader<'_>) -> Result<Self, CodecError> {
        let name = bounded_text(r.get_name(), MAX_NAME_CHARS, "group name")?;
        if name.trim().is_empty() {
            return Err(CodecError::Deserialization("empty group name".into()));
        }
        Ok(Self {
            group_id: fixed(r.get_group_id(), "group id")?,
            name,
        })
    }
}

/// 0x0124 GroupContent: a content kind or typing, sealed under the
/// sender's sending key of `epoch` (`GROUP_DM_CONTENT`), written once to
/// the sender's group chain.
#[derive(Clone, PartialEq, Eq)]
pub struct GroupContent {
    pub group_id: GroupId,
    pub epoch: u32,
    pub sealed: Vec<u8>,
}

/// The ciphertext is shown by its length only.
impl std::fmt::Debug for GroupContent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GroupContent")
            .field("group_id", &hex::encode(self.group_id))
            .field("epoch", &self.epoch)
            .field("sealed_len", &self.sealed.len())
            .finish()
    }
}

impl GroupContent {
    pub(super) fn write(&self, mut b: group_content::Builder<'_>) {
        b.set_group_id(&self.group_id);
        b.set_epoch(self.epoch);
        b.set_sealed(&self.sealed);
    }

    /// An empty ciphertext is malformed.
    pub(super) fn read(r: group_content::Reader<'_>) -> Result<Self, CodecError> {
        let sealed = data(r.get_sealed())?;
        if sealed.is_empty() {
            return Err(CodecError::Deserialization("empty group content".into()));
        }
        Ok(Self {
            group_id: fixed(r.get_group_id(), "group id")?,
            epoch: r.get_epoch(),
            sealed,
        })
    }
}
