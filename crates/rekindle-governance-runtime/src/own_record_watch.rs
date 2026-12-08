//! Our own op record's watch (ADR 0022 rule 4, plan E3.2 S7d-keys.9): each
//! device watches its own `M(p,d)`/2 in every community, since the ring
//! watches only successors and a copy of this data root writes there under
//! our key before any of its ops reach a peer. On each `ValueChange` the
//! entries above our signed head are read from the log, received as any
//! read op is (`op_receive::store_received_op`), merged, and the merged
//! device set is checked for a `DeviceRetired` of our own key
//! (`OpSigner::checked`, the check made before each sign), so signing stops
//! at the change, not at the next write.

use crate::deps::GovernanceRuntimeDeps;
use crate::device_signer::{device_op_key, OpSigner};
use crate::error::GovernanceRuntimeError;
use crate::unlock_barrier::RestoreDetected;

/// Our op record `record` of `community_id` changed: receive the entries
/// above this device's signed head, rebuild when one was stored, and check
/// the merged state for a retirement of our key. An authenticated advance
/// beyond our locally signed head also detects a restore after unlock.
///
/// # Errors
/// [`GovernanceRuntimeError::OwnKeyRetired`] when the merged device set
/// retires our key (its text is the user's notice), or the read, the store
/// or the key lookup failed.
pub async fn own_record_changed<D: GovernanceRuntimeDeps>(
    deps: &D,
    community_id: &str,
    record: &str,
) -> Result<Option<RestoreDetected>, GovernanceRuntimeError> {
    let key = device_op_key(deps, community_id, false)?
        .verifying_key()
        .to_bytes();
    let head = deps.op_store().signed_here_head(community_id, &key).await?;
    let port = deps.record_port()?;
    let (read, pointer) =
        rekindle_records::chain::read_log_with_retirement(&*port, record, head.unwrap_or(0))
            .await
            .map_err(|e| GovernanceRuntimeError::Adapter(format!("own op log: {e}")))?;
    let mut stored = false;
    let mut ahead = None;
    for entry in read.entries {
        if let Ok(decoded) = rekindle_codec::governance_op::decode_op(&entry.ciphertext) {
            if decoded.op.device_key == key
                && rekindle_governance::op::op_signature_holds(
                    community_id,
                    &key,
                    &decoded.unsigned,
                    &decoded.op.sig,
                )
            {
                ahead = ahead.max(Some(decoded.op.seq));
            }
        }
        let received =
            crate::op_receive::store_received_op(deps, community_id, entry.ciphertext).await?;
        stored |= received.is_some();
    }
    if let Some(pointer) = pointer {
        stored |=
            crate::retirement_pointer::receive(deps, &*port, community_id, record, &key, pointer)
                .await?;
    }
    if stored {
        crate::dht_hydration::rebuild_governance(deps, community_id).await;
    }
    let state = deps.governance_state(community_id).unwrap_or_default();
    let me = crate::op_log::own_member(deps, community_id, &state)?;
    // A local cutover may have installed a new key during the network read.
    let device = device_op_key(deps, community_id, false)?;
    OpSigner::checked(community_id, &state, me.pseudonym, &device)?;
    let Some(last_seq) = ahead else {
        return Ok(None);
    };
    // An append of our own may have landed after the read began.
    let local_head = deps.op_store().signed_here_head(community_id, &key).await?;
    let current = device_op_key(deps, community_id, false)?
        .verifying_key()
        .to_bytes();
    Ok(
        (key == current && Some(last_seq) > local_head).then_some(RestoreDetected {
            last_seq,
            local_head,
        }),
    )
}
