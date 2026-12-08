//! Phase 23.D.11 — rotator-initiated MEK rotation orchestration
//! ported from `src-tauri/services/community/mek_rotation_orchestrators.rs`.
//!
//! `rotate_text_mek_for_departure` runs the cascade-elected rotator's
//! full pipeline: cascade-slot wait → MEK generation → distribute via
//! `distribute_mek` → cache insert → MEKGenerationBump governance entry
//! → mesh broadcast of `MEKRotated`.
//!
//! Call media is not under a MEK: each participant keys its own
//! (`rekindle_secrets::media_sender_key`, plan C7.20).

use rekindle_codec::community::envelope::{CommunityEnvelope, ControlPayload};
use rekindle_crypto::group::media_key::MediaEncryptionKey;
use rekindle_types::channel_keys::KeyScope;
use rekindle_types::governance::GovernanceEntry;

use crate::deps::MekDistributeDeps;
use crate::distribute::distribute_mek;
use crate::election::{cascade_candidates, MAX_CASCADES};
use crate::error::MekRotationError;
use crate::{wait_for_rotation_slot, RotationRecipient};

use crate::pseudonym_hex::{pseudonym_from_hex, pseudonym_hex};
use rekindle_types::id::PseudonymKey;

/// The members who may be elected to rotate after `departed` leaves: the
/// online recipients and us, when the governance lets each rotate. The
/// departed member is never one, even when we are it: the kick's notice
/// reaches the kicked node too, and a rotator it elected would mint the
/// key that is meant to shut it out.
fn rotation_candidates(
    departed: &PseudonymKey,
    recipients: &[RotationRecipient],
    me: Option<PseudonymKey>,
    may_rotate: impl Fn(&PseudonymKey) -> bool,
) -> Vec<PseudonymKey> {
    let mut candidates = recipients
        .iter()
        .filter_map(|r| pseudonym_from_hex(&r.pseudonym_hex))
        .collect::<Vec<_>>();
    if let Some(me) = me {
        if !candidates.contains(&me) {
            candidates.push(me);
        }
    }
    candidates.retain(|candidate| candidate != departed && may_rotate(candidate));
    candidates
}

pub async fn rotate_text_mek_for_departure<D: MekDistributeDeps>(
    deps: &D,
    community_id: &str,
    departed_pseudonym: &str,
) -> Result<(), MekRotationError> {
    let departed = pseudonym_from_hex(departed_pseudonym)
        .ok_or_else(|| MekRotationError::InvalidInput("invalid departed pseudonym".to_string()))?;
    let recipients = deps
        .online_recipients(community_id, Some(departed_pseudonym))
        .await;
    // The rotator is elected only among members who may rotate (plan
    // D20) — every peer filters the same merged governance, so all agree
    // on the candidates. With none online, nobody rotates: the rotation
    // waits for an eligible member rather than falling to one readers
    // would refuse.
    let candidate_keys = rotation_candidates(
        &departed,
        &recipients,
        deps.my_pseudonym(community_id),
        |candidate| deps.may_rotate(community_id, candidate),
    );
    if candidate_keys.is_empty() {
        tracing::info!(community = %community_id, "departure rotation pending — no member who may rotate is online");
        return Ok(());
    }
    let candidates = cascade_candidates(&departed, &candidate_keys, MAX_CASCADES);

    let scope = KeyScope::Community;
    let initial_generation = deps.cache().current_generation(community_id, scope);
    let Some(cascade_skipped) =
        wait_for_rotation_slot(deps, community_id, scope, &candidates, initial_generation).await
    else {
        return Ok(());
    };

    let new_generation = initial_generation + 1;
    // Stamp the minter's deterministic election rank (blake3(departed||me) —
    // the same value `cascade_candidates` ranks by) so every peer converges on
    // the lowest-rank (= rightful primary rotator) key for this generation,
    // resolving same-generation split-brain. Context = `departed` to match the
    // election at the top of this fn.
    let mek = match deps.my_pseudonym(community_id) {
        Some(me) => {
            let rank = rekindle_secrets::rotator::election_hash(&departed.0, &me.0);
            MediaEncryptionKey::generate_with(new_generation, deps.rng().as_ref())
                .with_provenance(me.0, rank)
        }
        None => MediaEncryptionKey::generate_with(new_generation, deps.rng().as_ref()),
    };
    // Members the push did not reach ask for the key once the bump below
    // merges (plan E3.2 S7m item 1c); the rotation stands without them.
    distribute_mek(
        deps,
        community_id,
        scope,
        &mek,
        &recipients
            .iter()
            .map(|r| RotationRecipient {
                pseudonym_hex: r.pseudonym_hex.clone(),
                route_blob: r.route_blob.clone(),
            })
            .collect::<Vec<_>>(),
    )
    .await?;

    install_minted(deps, community_id, scope, &mek)?;

    deps.write_governance_entry(
        community_id,
        GovernanceEntry::MEKGenerationBump {
            generation: new_generation,
            trigger_departed: departed,
            cascade_skipped,
        },
    )
    .await?;

    deps.emit_rotation_received(community_id, scope, new_generation);
    let rotator_pseudonym = deps.my_pseudonym(community_id).map(|p| pseudonym_hex(&p));
    deps.send_to_mesh(
        community_id,
        &CommunityEnvelope::control(ControlPayload::MEKRotated {
            channel_id: scope.wire_channel(),
            new_generation,
            rotator_pseudonym,
        }),
    )?;
    Ok(())
}

/// Replace a MEK because an operator asked, not because somebody left.
///
/// `scope` is the community key or one channel's.
///
/// [`rotate_text_mek_for_departure`] cannot serve this: it elects a
/// rotator from `blake3(departed || candidate)` and there is no departed
/// member to seed that with. The request names *this* node, so it
/// rotates and distributes directly, with no cascade wait.
///
/// Both shells drive this. The desktop's `rotate_mek_local` and the
/// daemon's `governance_rpc::rekey` each did it their own way, and both
/// did it by publishing wrapped copies into the registry's MEK vault
/// subkey — a write `o_cnt: 0` grants nobody a credential for, of a key
/// `communities-channels.md` says is *"**never** written to DHT"*. The
/// desktop's even required a `registry_owner_keypair` and refused
/// without one, which is the coordinator in miniature. Delivery here is
/// per-recipient `app_call`, the same path a departure rotation uses.
///
/// Only a member who may rotate (KICK, BAN or MANAGE_COMMUNITY) may do
/// this; honest peers accept the resulting `MEKGenerationBump` only from
/// such a member and only as `current + 1` (plan D20).
pub async fn rotate_mek_on_request<D: MekDistributeDeps>(
    deps: &D,
    community_id: &str,
    scope: KeyScope,
) -> Result<(), MekRotationError> {
    let rotation = prepare_manual_rotation(deps, community_id, scope)?;
    rotation.distribute(deps, community_id).await?;
    rotation.install(deps, community_id).await?;
    rotation.announce(deps, community_id)
}

/// A manual rotation ready to install locally and distribute to members.
pub struct ManualRotation {
    author: rekindle_types::id::PseudonymKey,
    scope: KeyScope,
    key: MediaEncryptionKey,
}

/// Validate the initiator and mint the next generation without network I/O.
///
/// # Errors
/// The community has no local pseudonym or the initiator lacks permission.
pub fn prepare_manual_rotation<D: MekDistributeDeps>(
    deps: &D,
    community_id: &str,
    scope: KeyScope,
) -> Result<ManualRotation, MekRotationError> {
    // Resolved before any work: the bump entry has to name a real
    // pseudonym, and a placeholder would merge as though an unrelated
    // member had departed.
    let me = deps
        .my_pseudonym(community_id)
        .ok_or_else(|| MekRotationError::PseudonymMissing(community_id.to_string()))?;
    // An operator rotation is the same act as a departure rotation, so it
    // takes the same permission (plan D20) — readers would refuse the
    // bump otherwise.
    if !deps.may_rotate(community_id, &me) {
        return Err(MekRotationError::NotPermitted);
    }
    let new_generation = deps.cache().current_generation(community_id, scope) + 1;

    // Provenance is what makes two admins rotating at the same
    // generation converge: `convergence::incoming_wins_same_generation`
    // breaks the tie on the lowest election rank, and every peer
    // computes the same answer. Without it the two keys are
    // indistinguishable and peers split into two decryptable halves.
    // A manual rotation has no trigger member, so the rank is taken
    // against a zero context — a stable per-minter tiebreak.
    let rank = rekindle_secrets::rotator::election_hash(&[0u8; 32], &me.0);
    let new_mek = MediaEncryptionKey::generate_with(new_generation, deps.rng().as_ref())
        .with_provenance(me.0, rank);

    Ok(ManualRotation {
        author: me,
        scope,
        key: new_mek,
    })
}

impl ManualRotation {
    /// Install the local key and queue its community generation bump.
    ///
    /// # Errors
    /// The key could not be installed or the bump could not be queued.
    pub async fn install<D: MekDistributeDeps>(
        &self,
        deps: &D,
        community_id: &str,
    ) -> Result<(), MekRotationError> {
        install_minted(deps, community_id, self.scope, &self.key)?;
        if self.scope == KeyScope::Community {
            deps.write_governance_entry(
                community_id,
                GovernanceEntry::MEKGenerationBump {
                    generation: self.key.generation(),
                    // A manual rotation names its author in the trigger field.
                    trigger_departed: self.author.clone(),
                    cascade_skipped: Vec::new(),
                },
            )
            .await?;
        }
        Ok(())
    }

    /// Push the key to each reachable member.
    ///
    /// # Errors
    /// The signing identity or transfer payload could not be obtained.
    pub async fn distribute<D: MekDistributeDeps>(
        &self,
        deps: &D,
        community_id: &str,
    ) -> Result<(), MekRotationError> {
        let recipients = deps.online_recipients(community_id, None).await;
        distribute_mek(deps, community_id, self.scope, &self.key, &recipients).await?;
        Ok(())
    }

    /// Announce the new generation on the mesh.
    ///
    /// # Errors
    /// The transport could not queue the announcement.
    pub fn announce<D: MekDistributeDeps>(
        &self,
        deps: &D,
        community_id: &str,
    ) -> Result<(), MekRotationError> {
        deps.send_to_mesh(
            community_id,
            &CommunityEnvelope::control(ControlPayload::MEKRotated {
                channel_id: self.scope.wire_channel(),
                new_generation: self.key.generation(),
                rotator_pseudonym: Some(pseudonym_hex(&self.author)),
            }),
        )
    }
}

/// Install and persist a key this node just minted and distributed. A
/// refusal means a competing key won the same-generation tiebreak while we
/// were distributing; announcing ours after that would split the scope.
fn install_minted<D: MekDistributeDeps>(
    deps: &D,
    community_id: &str,
    scope: KeyScope,
    mek: &MediaEncryptionKey,
) -> Result<(), MekRotationError> {
    if !deps.apply_received_mek_to_state(community_id, scope, mek) {
        return Err(MekRotationError::InvalidInput(format!(
            "minted {scope} generation {} lost to a competing key",
            mek.generation()
        )));
    }
    deps.persist_received_mek(community_id, scope, mek);
    Ok(())
}

#[cfg(test)]
#[path = "rotate_tests.rs"]
mod tests;
