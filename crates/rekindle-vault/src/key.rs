//! Typed vault keys — the storage security boundary.
//!
//! Every value persisted to a [`crate::VaultStore`] is addressed by a
//! `VaultKey` variant rather than a raw `(namespace, key)` string pair. This
//! makes the set of storable secrets a closed, auditable enum: there is
//! deliberately no `Generic { namespace, key }` escape hatch, so a typo or an
//! attacker-influenced string can never address an arbitrary slot.
//!
//! Each variant maps to a `(namespace, key)` pair via
//! [`VaultKey::namespace`] and [`VaultKey::key`], and back via
//! [`VaultKey::parse`]. A key is its variant's tag followed by each field
//! as `:<byte length>:<value>` (plan D1), so no field value can be read as
//! another field and every stored key parses back to one variant.

use std::borrow::Cow;

/// A typed address for one entry in a [`crate::VaultStore`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VaultKey {
    /// Ed25519 signing private key — `("identity", "ed25519_private")`.
    IdentityEd25519,

    /// Community-level MEK — `("communities", "mek_{community}")`.
    CommunityMek {
        community: String,
    },
    /// Community-level MEK at a specific generation, kept so history
    /// written under a replaced key stays readable —
    /// `("communities", "community_mek_{community}_{generation}")`.
    CommunityMekGeneration {
        community: String,
        generation: u64,
    },
    /// Community-level MEK generations index —
    /// `("communities", "community_mek_generations_{community}")`.
    CommunityMekGenerationsIndex {
        community: String,
    },
    /// Per-channel latest MEK —
    /// `("communities", "mek_{community}_{channel}")`.
    ChannelMek {
        community: String,
        channel: String,
    },
    /// Per-channel MEK at a specific generation —
    /// `("communities", "mek_{community}_{channel}_{generation}")`.
    ChannelMekGeneration {
        community: String,
        channel: String,
        generation: u64,
    },
    /// Per-channel generations index —
    /// `("communities", "mek_generations_{community}_{channel}")`.
    ChannelMekGenerationsIndex {
        community: String,
        channel: String,
    },
    /// SMPL slot keypair — `("communities", "slot_keypair_{community}")`.
    SlotKeypair {
        community: String,
    },
    /// SMPL registry owner keypair —
    /// `("communities", "registry_keypair_{community}")`.
    RegistryKeypair {
        community: String,
    },
    /// SMPL slot seed (hex) — `("communities", "slot_seed_{community}")`.
    SlotSeed {
        community: String,
    },
    /// Our `MemberRecord` owner keypair `K_M` in a community (plan E3.2,
    /// ADR 0011) — `("communities", "member_record_owner_{community}")`.
    MemberRecordOwner {
        community: String,
    },
    /// Owner keypair of a community invite's durable join inbox.
    JoinInboxOwnerKeypair {
        invite_id: String,
    },
    /// Our member card's X25519 HPKE secret in a community (plan E3.2, the
    /// card's `hpkeKey`) — `("communities", "member_hpke_secret_{community}")`.
    MemberHpkeSecret {
        community: String,
    },

    /// The random 32-byte key of this identity's device vault on this
    /// device (plan E3.2 S7d-keys.7) — `("identity", "device_vault_key")`.
    /// Held here so one Argon2 unlock opens both vaults.
    DeviceVaultSecret,
    /// Device vault only: our governance device key in a community, its
    /// member record's owner `K_M(p,d)` and our seq head (ADR 0022 rules 1,
    /// 3, 4) — `("device", "device_op_key_{community}")`. Never exported.
    DeviceOpKey {
        community: String,
    },
    /// Old record and owner retained in the device vault until the
    /// re-enrolment outbox lands its retirement locator.
    PendingRetirementOwner {
        community: String,
        device: String,
    },
    /// A committed re-enrolment waiting for its unlock barriers.
    PendingDeviceReEnrol,

    /// Audit chain MAC key — `("audit", "mac_key")`.
    AuditMacKey,
    /// Audit chain tail anchor — `("audit", "tail")`.
    AuditTail,

    /// The identity's DHT records' owner keypairs (plan D1, moved from the
    /// `identity` table): profile, friend list, account, personal sync,
    /// and the prekey record (plan E2.4).
    ProfileOwnerKeypair,
    FriendListOwnerKeypair,
    AccountOwnerKeypair,
    PersonalSyncOwnerKeypair,
    PrekeyRecordOwnerKeypair,
    /// A replacement record whose identity row may still be committing.
    PendingPrekeyOwner,
    /// A friend invite's request inbox: its record key and owner keypair
    /// (plan E2.5, D17), one entry per open invite.
    RequestInboxOwnerKeypair {
        record: String,
    },
    /// Our dm participant record's owner keypair for one conversation
    /// (plan E2.5, MSR): the record whose chain holds our stream to that
    /// peer. Written before the record key is stored.
    DmParticipantOwner {
        conversation: String,
    },
    /// A group DM we created: its rendezvous record's eight one-time
    /// writers (plan decision 67 item 3), each member given only its own.
    GroupRendezvousWriters {
        group: String,
    },

    /// Our identity rotation in flight (audit 2026-10-20 R-2): the new
    /// secret and its prekey set's mint seed, journalled before the first
    /// `IdentityRotated` notice and gone with the old vault once the
    /// registry names the new key — `("identity", "pending_rotation")`.
    PendingRotation,

    /// The generation of the vault's header last seen, so that an older one
    /// put back is refused — `("keyslots", "header_generation")`.
    HeaderGeneration,
    /// The vault's sealing key, with which a master key is sealed to each
    /// keyslot (X25519) — `("keyslots", "sealing_key")`.
    KeyslotSealingKey,
    /// The key this device's vault is being moved to, while the identity
    /// vault's master key is replaced — `("identity", "device_vault_key_next")`.
    DeviceVaultSecretNext,
    /// The public key of an SSH key that opens this vault, by its id (hex) in
    /// the header — `("keyslots", "ssh_key:<len>:<id>")`.
    SshKeyName {
        id: String,
    },

    /// A bus client's registered static public key (hex) and its clearance
    /// (plan D1) — `("clients", "client:<len>:<key>")`.
    /// Local authorization never travels with an identity export.
    ClientKey {
        public_key: String,
    },
}

impl VaultKey {
    /// The storage namespace — the first column of the `entries` table.
    #[must_use]
    pub fn namespace(&self) -> &'static str {
        match self {
            Self::IdentityEd25519
            | Self::ProfileOwnerKeypair
            | Self::FriendListOwnerKeypair
            | Self::AccountOwnerKeypair
            | Self::PersonalSyncOwnerKeypair
            | Self::PrekeyRecordOwnerKeypair
            | Self::PendingPrekeyOwner
            | Self::DeviceVaultSecret
            | Self::DeviceVaultSecretNext
            | Self::RequestInboxOwnerKeypair { .. }
            | Self::DmParticipantOwner { .. }
            | Self::GroupRendezvousWriters { .. }
            | Self::PendingRotation => "identity",
            Self::CommunityMek { .. }
            | Self::CommunityMekGeneration { .. }
            | Self::CommunityMekGenerationsIndex { .. }
            | Self::ChannelMek { .. }
            | Self::ChannelMekGeneration { .. }
            | Self::ChannelMekGenerationsIndex { .. }
            | Self::SlotKeypair { .. }
            | Self::RegistryKeypair { .. }
            | Self::SlotSeed { .. }
            | Self::MemberRecordOwner { .. }
            | Self::MemberHpkeSecret { .. } => "communities",
            Self::AuditMacKey | Self::AuditTail => "audit",
            Self::DeviceOpKey { .. }
            | Self::JoinInboxOwnerKeypair { .. }
            | Self::PendingRetirementOwner { .. }
            | Self::PendingDeviceReEnrol => "device",
            Self::HeaderGeneration | Self::KeyslotSealingKey | Self::SshKeyName { .. } => {
                "keyslots"
            }
            Self::ClientKey { .. } => "clients",
        }
    }

    /// Whether this entry belongs to this device only, so an identity export
    /// never carries it (ADR 0022 rule 4: a device key never travels with an
    /// export). The identity vault holds `DeviceVaultSecret` and staged
    /// `PendingPrekeyOwner` locally. `DeviceOpKey` lives in the device vault,
    /// which export never reads.
    #[must_use]
    pub fn is_device_scoped(&self) -> bool {
        matches!(
            self,
            Self::DeviceVaultSecret
                | Self::DeviceVaultSecretNext
                | Self::DeviceOpKey { .. }
                | Self::JoinInboxOwnerKeypair { .. }
                | Self::PendingRetirementOwner { .. }
                | Self::PendingDeviceReEnrol
                | Self::PendingPrekeyOwner
                | Self::SshKeyName { .. }
                | Self::ClientKey { .. }
        )
    }

    /// The variant's tag and its fields, in order.
    fn parts(&self) -> (&'static str, Vec<Cow<'_, str>>) {
        let s = |v: &str| Cow::Owned(v.to_owned());
        let n = |v: u64| Cow::Owned(v.to_string());
        match self {
            Self::IdentityEd25519 => ("ed25519_private", vec![]),
            Self::ProfileOwnerKeypair => ("profile_owner_keypair", vec![]),
            Self::FriendListOwnerKeypair => ("friend_list_owner_keypair", vec![]),
            Self::AccountOwnerKeypair => ("account_owner_keypair", vec![]),
            Self::PersonalSyncOwnerKeypair => ("personal_sync_owner_keypair", vec![]),
            Self::PrekeyRecordOwnerKeypair => ("prekey_record_owner_keypair", vec![]),
            Self::PendingPrekeyOwner => ("pending_prekey_owner", vec![]),
            Self::RequestInboxOwnerKeypair { record } => {
                ("request_inbox_owner_keypair", vec![s(record)])
            }
            Self::DmParticipantOwner { conversation } => {
                ("dm_participant_owner", vec![s(conversation)])
            }
            Self::GroupRendezvousWriters { group } => ("group_rendezvous_writers", vec![s(group)]),
            Self::PendingRotation => ("pending_rotation", vec![]),
            Self::CommunityMek { community } => ("community_mek", vec![s(community)]),
            Self::CommunityMekGeneration {
                community,
                generation,
            } => (
                "community_mek_generation",
                vec![s(community), n(*generation)],
            ),
            Self::CommunityMekGenerationsIndex { community } => {
                ("community_mek_generations", vec![s(community)])
            }
            Self::ChannelMek { community, channel } => {
                ("channel_mek", vec![s(community), s(channel)])
            }
            Self::ChannelMekGeneration {
                community,
                channel,
                generation,
            } => (
                "channel_mek_generation",
                vec![s(community), s(channel), n(*generation)],
            ),
            Self::ChannelMekGenerationsIndex { community, channel } => {
                ("channel_mek_generations", vec![s(community), s(channel)])
            }
            Self::SlotKeypair { community } => ("slot_keypair", vec![s(community)]),
            Self::RegistryKeypair { community } => ("registry_keypair", vec![s(community)]),
            Self::SlotSeed { community } => ("slot_seed", vec![s(community)]),
            Self::MemberRecordOwner { community } => ("member_record_owner", vec![s(community)]),
            Self::JoinInboxOwnerKeypair { invite_id } => {
                ("join_inbox_owner_keypair", vec![s(invite_id)])
            }
            Self::MemberHpkeSecret { community } => ("member_hpke_secret", vec![s(community)]),
            Self::DeviceVaultSecret => ("device_vault_key", vec![]),
            Self::DeviceOpKey { community } => ("device_op_key", vec![s(community)]),
            Self::PendingRetirementOwner { community, device } => {
                ("pending_retirement_owner", vec![s(community), s(device)])
            }
            Self::PendingDeviceReEnrol => ("pending_device_re_enrol", vec![]),
            Self::AuditMacKey => ("mac_key", vec![]),
            Self::AuditTail => ("tail", vec![]),
            Self::HeaderGeneration => ("header_generation", vec![]),
            Self::KeyslotSealingKey => ("sealing_key", vec![]),
            Self::DeviceVaultSecretNext => ("device_vault_key_next", vec![]),
            Self::SshKeyName { id } => ("ssh_key", vec![s(id)]),
            Self::ClientKey { public_key } => ("client", vec![s(public_key)]),
        }
    }

    /// The storage key — the second column of the `entries` table: the
    /// tag, then each field as `:<byte length>:<value>`.
    #[must_use]
    pub fn key(&self) -> Cow<'static, str> {
        let (tag, fields) = self.parts();
        if fields.is_empty() {
            return Cow::Borrowed(tag);
        }
        let mut out = tag.to_owned();
        for field in fields {
            out.push(':');
            out.push_str(&field.len().to_string());
            out.push(':');
            out.push_str(&field);
        }
        Cow::Owned(out)
    }

    /// The variant stored under `(namespace, key)`, or `None` when the pair
    /// names none.
    #[must_use]
    pub fn parse(namespace: &str, key: &str) -> Option<Self> {
        let (tag, fields) = split_fields(key)?;
        let parsed = match (tag, fields.as_slice()) {
            ("ed25519_private", []) => Self::IdentityEd25519,
            ("profile_owner_keypair", []) => Self::ProfileOwnerKeypair,
            ("friend_list_owner_keypair", []) => Self::FriendListOwnerKeypair,
            ("account_owner_keypair", []) => Self::AccountOwnerKeypair,
            ("personal_sync_owner_keypair", []) => Self::PersonalSyncOwnerKeypair,
            ("prekey_record_owner_keypair", []) => Self::PrekeyRecordOwnerKeypair,
            ("pending_prekey_owner", []) => Self::PendingPrekeyOwner,
            ("request_inbox_owner_keypair", [r]) => {
                Self::RequestInboxOwnerKeypair { record: r.clone() }
            }
            ("dm_participant_owner", [c]) => Self::DmParticipantOwner {
                conversation: c.clone(),
            },
            ("group_rendezvous_writers", [g]) => Self::GroupRendezvousWriters { group: g.clone() },
            ("pending_rotation", []) => Self::PendingRotation,
            ("community_mek", [c]) => Self::CommunityMek {
                community: c.clone(),
            },
            ("community_mek_generation", [c, g]) => Self::CommunityMekGeneration {
                community: c.clone(),
                generation: g.parse().ok()?,
            },
            ("community_mek_generations", [c]) => Self::CommunityMekGenerationsIndex {
                community: c.clone(),
            },
            ("channel_mek", [c, ch]) => Self::ChannelMek {
                community: c.clone(),
                channel: ch.clone(),
            },
            ("channel_mek_generation", [c, ch, g]) => Self::ChannelMekGeneration {
                community: c.clone(),
                channel: ch.clone(),
                generation: g.parse().ok()?,
            },
            ("channel_mek_generations", [c, ch]) => Self::ChannelMekGenerationsIndex {
                community: c.clone(),
                channel: ch.clone(),
            },
            ("slot_keypair", [c]) => Self::SlotKeypair {
                community: c.clone(),
            },
            ("registry_keypair", [c]) => Self::RegistryKeypair {
                community: c.clone(),
            },
            ("slot_seed", [c]) => Self::SlotSeed {
                community: c.clone(),
            },
            ("join_inbox_owner_keypair", [id]) => Self::JoinInboxOwnerKeypair {
                invite_id: id.clone(),
            },
            ("member_record_owner", [c]) => Self::MemberRecordOwner {
                community: c.clone(),
            },
            ("member_hpke_secret", [c]) => Self::MemberHpkeSecret {
                community: c.clone(),
            },
            ("device_vault_key", []) => Self::DeviceVaultSecret,
            ("device_op_key", [c]) => Self::DeviceOpKey {
                community: c.clone(),
            },
            ("pending_retirement_owner", [c, d]) => Self::PendingRetirementOwner {
                community: c.clone(),
                device: d.clone(),
            },
            ("pending_device_re_enrol", []) => Self::PendingDeviceReEnrol,
            ("mac_key", []) => Self::AuditMacKey,
            ("tail", []) => Self::AuditTail,
            ("header_generation", []) => Self::HeaderGeneration,
            ("sealing_key", []) => Self::KeyslotSealingKey,
            ("device_vault_key_next", []) => Self::DeviceVaultSecretNext,
            ("ssh_key", [id]) => Self::SshKeyName { id: id.clone() },
            ("client", [k]) => Self::ClientKey {
                public_key: k.clone(),
            },
            _ => return None,
        };
        (parsed.namespace() == namespace).then_some(parsed)
    }
}

/// A key's tag and its length-prefixed fields.
fn split_fields(key: &str) -> Option<(&str, Vec<String>)> {
    let Some((tag, mut rest)) = key.split_once(':') else {
        return Some((key, Vec::new()));
    };
    let mut fields = Vec::new();
    loop {
        let (len, after) = rest.split_once(':')?;
        let len: usize = len.parse().ok()?;
        let value = after.get(..len)?;
        fields.push(value.to_owned());
        let tail = &after[len..];
        if tail.is_empty() {
            return Some((tag, fields));
        }
        rest = tail.strip_prefix(':')?;
    }
}

#[cfg(test)]
#[path = "key_tests.rs"]
mod tests;
