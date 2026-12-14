//! Pairwise wire bodies for verified held-group rings.

use std::collections::BTreeSet;
use std::fmt;

use rekindle_types::{group_dm::MAX_MEMBERS, key_format};

use crate::capnp_codec::direct::{fixed, list_len, public_key, set_text_list, text};
use crate::capnp_codec::{capnp_err, CodecError};
use crate::media_session_capnp::{ring_ack, ring_binding, ring_cancel, ring_offer};

use super::GroupId;

/// Maximum number of invitees on one verified ring.
pub const MAX_RING_INVITEES: usize = 3;

#[derive(Clone, PartialEq, Eq)]
pub struct RingBinding {
    pub group_id: GroupId,
    pub call_id: String,
    pub initiator: String,
    pub recipient: String,
    pub initiator_generation: [u8; 16],
    pub recipient_generation: [u8; 16],
    pub expires_at_ms: i64,
    pub seq: u64,
    pub call_nonce: [u8; 16],
}

impl fmt::Debug for RingBinding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RingBinding").finish_non_exhaustive()
    }
}

impl RingBinding {
    /// Derive the window-compatible call handle from the immutable ring scope.
    #[must_use]
    pub fn committed_call_id(
        call_nonce: &[u8; 16],
        expires_at_ms: i64,
        group_id: &GroupId,
        initiator: &str,
    ) -> String {
        let mut digest = blake3::Hasher::new();
        digest.update(b"rekindle-group-ring-call-id-v1\0");
        digest.update(call_nonce);
        digest.update(&expires_at_ms.to_be_bytes());
        digest.update(group_id);
        digest.update(initiator.as_bytes());
        let mut handle = [0; 16];
        digest.finalize_xof().fill(&mut handle);
        hex::encode(handle)
    }

    fn checked(&self) -> bool {
        self.seq != 0
            && self.initiator != self.recipient
            && key_format::call_id(&self.call_id).is_ok()
            && key_format::public_key_hex(&self.initiator).is_ok()
            && key_format::public_key_hex(&self.recipient).is_ok()
            && self.call_id
                == Self::committed_call_id(
                    &self.call_nonce,
                    self.expires_at_ms,
                    &self.group_id,
                    &self.initiator,
                )
    }

    fn write(&self, mut b: ring_binding::Builder<'_>) {
        b.set_group_id(&self.group_id);
        b.set_call_id(&self.call_id);
        b.set_initiator(&self.initiator);
        b.set_recipient(&self.recipient);
        b.set_initiator_generation(&self.initiator_generation);
        b.set_recipient_generation(&self.recipient_generation);
        b.set_expires_at_ms(self.expires_at_ms);
        b.set_seq(self.seq);
        b.set_call_nonce(&self.call_nonce);
    }

    fn read(r: ring_binding::Reader<'_>) -> Result<Self, CodecError> {
        Ok(Self {
            group_id: fixed(r.get_group_id(), "ring group")?,
            call_id: text(r.get_call_id())?,
            initiator: public_key(r.get_initiator(), "ring initiator")?,
            recipient: public_key(r.get_recipient(), "ring recipient")?,
            initiator_generation: fixed(r.get_initiator_generation(), "ring initiator generation")?,
            recipient_generation: fixed(r.get_recipient_generation(), "ring recipient generation")?,
            expires_at_ms: r.get_expires_at_ms(),
            seq: r.get_seq(),
            call_nonce: fixed(r.get_call_nonce(), "ring nonce")?,
        })
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct RingRosterMember {
    pub identity: String,
    pub membership_generation: [u8; 16],
}

#[derive(Clone, PartialEq, Eq)]
pub struct RingOffer {
    pub binding: RingBinding,
    /// 0 = audio, 1 = video.
    pub kind: u8,
    /// Selected invitees in the caller's leg order.
    pub invitees: Vec<String>,
    /// The complete held roster, ordered by identity.
    pub roster: Vec<RingRosterMember>,
}

impl fmt::Debug for RingOffer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RingOffer").finish_non_exhaustive()
    }
}

impl RingOffer {
    fn checked(&self) -> bool {
        if !self.binding.checked()
            || !matches!(self.kind, 0 | 1)
            || self.invitees.is_empty()
            || self.invitees.len() > MAX_RING_INVITEES
            || self.roster.len() > MAX_MEMBERS
        {
            return false;
        }

        let roster = &self.roster;
        let has_generation = |identity: &str, generation| {
            roster.iter().any(|member| {
                member.identity == identity && member.membership_generation == generation
            })
        };
        let mut distinct = BTreeSet::new();
        roster
            .iter()
            .zip(roster.iter().skip(1))
            .all(|(left, right)| left.identity < right.identity)
            && roster
                .iter()
                .all(|member| key_format::public_key_hex(&member.identity).is_ok())
            && has_generation(&self.binding.initiator, self.binding.initiator_generation)
            && has_generation(&self.binding.recipient, self.binding.recipient_generation)
            && self.invitees.contains(&self.binding.recipient)
            && self.invitees.iter().all(|invitee| {
                invitee != &self.binding.initiator
                    && distinct.insert(invitee)
                    && roster.iter().any(|member| &member.identity == invitee)
            })
    }

    pub(super) fn write(&self, mut b: ring_offer::Builder<'_>) -> Result<(), CodecError> {
        check_encode(self.checked())?;
        self.binding.write(b.reborrow().init_binding());
        b.set_kind(self.kind);
        set_text_list(
            b.reborrow().init_invitees(list_len(&self.invitees)?),
            &self.invitees,
        );
        let mut roster = b.init_roster(list_len(&self.roster)?);
        for (index, member) in (0u32..).zip(&self.roster) {
            let mut row = roster.reborrow().get(index);
            row.set_identity(&member.identity);
            row.set_membership_generation(&member.membership_generation);
        }
        Ok(())
    }

    pub(super) fn read(r: ring_offer::Reader<'_>) -> Result<Self, CodecError> {
        let roster = r.get_roster().map_err(|e| capnp_err(&e))?;
        let invitees = r.get_invitees().map_err(|e| capnp_err(&e))?;
        check_decode(
            (roster.len() as usize) <= MAX_MEMBERS
                && (invitees.len() as usize) <= MAX_RING_INVITEES,
        )?;
        let body = Self {
            binding: RingBinding::read(r.get_binding().map_err(|e| capnp_err(&e))?)?,
            kind: r.get_kind(),
            invitees: invitees
                .iter()
                .map(|key| public_key(key, "ring invitee"))
                .collect::<Result<_, _>>()?,
            roster: roster
                .iter()
                .map(|row| {
                    Ok(RingRosterMember {
                        identity: public_key(row.get_identity(), "ring roster identity")?,
                        membership_generation: fixed(
                            row.get_membership_generation(),
                            "ring roster generation",
                        )?,
                    })
                })
                .collect::<Result<_, CodecError>>()?,
        };
        check_decode(body.checked())?;
        Ok(body)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RingAck {
    pub binding: RingBinding,
    pub offer_seq: u64,
}

impl RingAck {
    fn checked(&self) -> bool {
        self.binding.checked() && self.offer_seq == self.binding.seq
    }

    pub(super) fn write(&self, mut b: ring_ack::Builder<'_>) -> Result<(), CodecError> {
        check_encode(self.checked())?;
        b.set_offer_seq(self.offer_seq);
        self.binding.write(b.init_binding());
        Ok(())
    }

    pub(super) fn read(r: ring_ack::Reader<'_>) -> Result<Self, CodecError> {
        let body = Self {
            binding: RingBinding::read(r.get_binding().map_err(|e| capnp_err(&e))?)?,
            offer_seq: r.get_offer_seq(),
        };
        check_decode(body.checked())?;
        Ok(body)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RingCancel {
    pub binding: RingBinding,
    pub terminal_seq: u64,
}

impl RingCancel {
    fn checked(&self) -> bool {
        self.binding.checked() && self.terminal_seq > self.binding.seq
    }

    pub(super) fn write(&self, mut b: ring_cancel::Builder<'_>) -> Result<(), CodecError> {
        check_encode(self.checked())?;
        b.set_terminal_seq(self.terminal_seq);
        self.binding.write(b.init_binding());
        Ok(())
    }

    pub(super) fn read(r: ring_cancel::Reader<'_>) -> Result<Self, CodecError> {
        let body = Self {
            binding: RingBinding::read(r.get_binding().map_err(|e| capnp_err(&e))?)?,
            terminal_seq: r.get_terminal_seq(),
        };
        check_decode(body.checked())?;
        Ok(body)
    }
}

fn check_encode(valid: bool) -> Result<(), CodecError> {
    valid
        .then_some(())
        .ok_or_else(|| CodecError::Serialization("invalid ring body".into()))
}

fn check_decode(valid: bool) -> Result<(), CodecError> {
    valid
        .then_some(())
        .ok_or_else(|| CodecError::Deserialization("invalid ring body".into()))
}
