//! Our channel outbox (`M`/4, plan E3.3) as the governance adapter knows
//! it: who writes it (our member record, its owner `K_M(p)` from the vault,
//! our community pseudonym) and the author's own `HeadAdvanced` for subkey
//! 4 after a drain lands, so readers diff it after one DHT set and one
//! gossip round (the plan's fast path), not after a watch and a relay.

use rekindle_codec::community::envelope::{CommunityEnvelope, ControlPayload};
use rekindle_codec::member_record::head_advanced::HeadAdvanced;
use rekindle_crypto::group::pseudonym::derive_community_pseudonym;
use rekindle_secrets::ed25519_dalek::SigningKey;
use rekindle_types::dht_layout::member_record::OUTBOX;

use super::HostGovernance;

/// Who appends to our channel outbox in one community.
pub(crate) struct OwnOutbox {
    pub member_record: String,
    pub owner: zeroize::Zeroizing<String>,
    pub author: SigningKey,
    /// Whether this device is the outbox's only writer ever
    /// ([`HostGovernance::reads_outbox_locally`]): the drain then reads its
    /// head from our own copy.
    pub sole_writer: bool,
}

impl HostGovernance {
    /// Our outbox writer of `community_id`.
    ///
    /// # Errors
    /// No identity is unlocked, or we hold no member record there.
    pub(crate) fn own_outbox(&self, community_id: &str) -> Result<OwnOutbox, String> {
        let secret = self
            .identity_secret_impl()
            .ok_or("no identity is unlocked")?;
        let member_record = self
            .own_member_record(community_id)
            .ok_or("we hold no member record in this community")?;
        Ok(OwnOutbox {
            sole_writer: self.reads_outbox_locally(community_id, &member_record),
            owner: self.member_record_writer(community_id)?,
            author: derive_community_pseudonym(&secret, community_id),
            member_record,
        })
    }

    /// Whether `member_record`'s channel outbox in `community_id` is read
    /// from this device's local copy, never the network (163): only our own
    /// member record, and only while this device is the only one our
    /// pseudonym has ever endorsed there
    /// ([`rekindle_governance::device_judge::MemberDevices::sole_device`]).
    /// Every device of ours appends to the same `M(p)`/4, so with any other
    /// device ever endorsed (a restore onto this identity, a re-enrolment)
    /// the outbox is read from the network like any author's, as is every
    /// case in doubt (no state loaded, no device key held). A network read of
    /// our own head that has no value yet runs the get's fanout to its
    /// timeout under Veilid's subkey lock, and our first post's head write
    /// waited behind it. Until this device merges another device's
    /// endorsement it still reads locally: that device's appends are read on
    /// the first catch-up or hint after the merge, never lost.
    pub(crate) fn reads_outbox_locally(&self, community_id: &str, member_record: &str) -> bool {
        if self.own_member_record(community_id).as_deref() != Some(member_record) {
            return false;
        }
        let Ok(Some(device)) = self.device_op_key_impl(community_id) else {
            return false;
        };
        let device = SigningKey::from_bytes(&device).verifying_key().to_bytes();
        let map = self.ctx.communities.map().read();
        map.get(community_id).is_some_and(|c| {
            let me = (c.my_pseudonym_key.as_deref()).and_then(super::ops::pseudonym_of);
            match (me, c.governance_state.as_ref()) {
                (Some(me), Some(state)) => {
                    (state.devices.member(&me)).is_some_and(|d| d.sole_device(&device))
                }
                _ => false,
            }
        })
    }

    /// A drain landed on our outbox: gossip our own hint for subkey 4 at
    /// the seq of the head value we wrote.
    pub(crate) async fn hint_own_outbox(&self, community_id: &str, own: &OwnOutbox) {
        let pool = self
            .transport()
            .map_err(|e| e.to_string())
            .and_then(|t| t.require_records().map_err(|e| e.to_string()));
        let Ok(pool) = pool else {
            return;
        };
        let seq = match pool.read_once(&own.member_record, OUTBOX, false).await {
            Ok(Some(value)) => u64::from(value.seq),
            Ok(None) => return,
            Err(error) => {
                tracing::debug!(community_id, %error, "own outbox head not read for its hint");
                return;
            }
        };
        let hint = HeadAdvanced {
            author: own.author.verifying_key().to_bytes(),
            member_record: own.member_record.clone(),
            subkey: OUTBOX,
            seq,
        };
        match hint.encode(community_id, &own.author) {
            Ok(hint) => self.send_to_mesh_impl(
                community_id,
                &CommunityEnvelope::control(ControlPayload::HeadAdvanced { hint }),
            ),
            Err(error) => tracing::debug!(community_id, %error, "own outbox hint not encoded"),
        }
    }
}
