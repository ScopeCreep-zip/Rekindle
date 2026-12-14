use rekindle_codec::capnp_codec::direct::{
    GroupId, RingBinding, RingOffer, RingRosterMember, MAX_RING_INVITEES,
};
use rekindle_types::group_dm::{group_call_refused, GroupCallRoster, GroupDmRosterMember};

use crate::CallError;

/// A selected set of invitees checked against the held group.
///
/// # Errors
/// The group cannot call, an invitee is not a member, or more than three
/// members were selected.
pub fn check_selection(
    roster: GroupCallRoster,
    owner: &str,
    selected: Vec<String>,
) -> Result<(Vec<GroupDmRosterMember>, Vec<String>), CallError> {
    if let Some(reason) = group_call_refused(&roster, owner) {
        return Err(CallError::GroupCallRefused(reason));
    }
    let GroupCallRoster::Held(roster) = roster else {
        return Err(CallError::NotInGroup("the group is unavailable".into()));
    };
    let mut invitees = Vec::new();
    for member in selected {
        if !roster.iter().any(|row| row.identity == member) {
            return Err(CallError::NotInGroup(
                "an invitee is not in the group".into(),
            ));
        }
        if member != owner && !invitees.contains(&member) {
            invitees.push(member);
        }
    }
    if invitees.len() > MAX_RING_INVITEES {
        return Err(CallError::GroupRingCapacity);
    }
    if invitees.is_empty() {
        return Err(CallError::GroupCallRefused("select an invitee".into()));
    }
    Ok((roster, invitees))
}

/// The wire roster without local presentation fields.
#[must_use]
pub fn canonical_roster(roster: &[GroupDmRosterMember]) -> Vec<RingRosterMember> {
    let mut canonical: Vec<_> = roster
        .iter()
        .map(|row| RingRosterMember {
            identity: row.identity.clone(),
            membership_generation: row.membership_generation,
        })
        .collect();
    canonical.sort_unstable_by(|a, b| a.identity.cmp(&b.identity));
    canonical
}

/// The offer's scope as checked against the current local roster.
#[derive(Debug, PartialEq, Eq)]
pub enum OfferCheck {
    Current,
    Scope,
    Expired,
}

/// Verify roles, the exact held roster and the original time window.
#[must_use]
pub fn check_offer(
    offer: &RingOffer,
    roster: &[GroupDmRosterMember],
    sender: &str,
    owner: &str,
    now: i64,
) -> OfferCheck {
    let binding = &offer.binding;
    if sender != binding.initiator
        || owner != binding.recipient
        || !current_binding(binding, roster)
        || offer.roster != canonical_roster(roster)
    {
        return OfferCheck::Scope;
    }
    if binding.expires_at_ms <= now || binding.expires_at_ms > now.saturating_add(60_000) {
        return OfferCheck::Expired;
    }
    OfferCheck::Current
}

/// Both endpoints still hold the admissions named by the binding.
#[must_use]
pub fn current_binding(binding: &RingBinding, roster: &[GroupDmRosterMember]) -> bool {
    let has = |identity: &str, generation| {
        roster
            .iter()
            .any(|row| row.identity == identity && row.membership_generation == generation)
    };
    has(&binding.initiator, binding.initiator_generation)
        && has(&binding.recipient, binding.recipient_generation)
}

/// One caller's selected group ring, before a recipient-specific offer is built.
pub struct RingStart {
    pub group: GroupId,
    pub initiator: String,
    pub nonce: [u8; 16],
    pub expires: i64,
    pub kind: u8,
    pub invitees: Vec<String>,
    pub roster: Vec<RingRosterMember>,
}

impl RingStart {
    /// Build the immutable binding for one selected leg.
    ///
    /// # Errors
    /// The selected identities do not belong to the held roster.
    pub fn offer(&self, index: usize) -> Result<RingOffer, CallError> {
        let recipient = self
            .invitees
            .get(index)
            .ok_or_else(|| CallError::invalid("invalid ring leg"))?;
        let generation = |peer: &str| {
            self.roster
                .iter()
                .find(|row| row.identity == peer)
                .map(|row| row.membership_generation)
                .ok_or_else(|| CallError::NotInGroup("a participant is not in the group".into()))
        };
        let seq = u64::try_from(index + 1).map_err(|_| CallError::invalid("invalid ring leg"))?;
        Ok(RingOffer {
            binding: RingBinding {
                group_id: self.group,
                call_id: RingBinding::committed_call_id(
                    &self.nonce,
                    self.expires,
                    &self.group,
                    &self.initiator,
                ),
                initiator: self.initiator.clone(),
                recipient: recipient.clone(),
                initiator_generation: generation(&self.initiator)?,
                recipient_generation: generation(recipient)?,
                expires_at_ms: self.expires,
                seq,
                call_nonce: self.nonce,
            },
            kind: self.kind,
            invitees: self.invitees.clone(),
            roster: self.roster.clone(),
        })
    }
}
