//! The writes that seed the anchor, registry and creator's governance log.

use rekindle_codec::capnp_codec::chain::{self, ChainHead, ChainPage, PagePointer};
use rekindle_codec::governance_op::genesis;
use rekindle_crypto::keypair_text;
use rekindle_governance::genesis::genesis_signing_bytes;
use rekindle_records::lease::LeaseId;
use rekindle_records::port::{RecordPort, SetOutcome};
use rekindle_records::schema;
use rekindle_secrets::ed25519_dalek::{Signer, SigningKey};
use rekindle_types::dht_layout::{community_anchor, member_record};
use rekindle_types::governance::GenesisCert;
use zeroize::Zeroizing;

use crate::deps::DhtRecordInfo;
use crate::error::GovernanceRuntimeError;

/// Parse a created record's owner keypair text into its signing key.
pub(super) fn owner_signing_key(
    info: &DhtRecordInfo,
    what: &str,
) -> Result<(Zeroizing<String>, SigningKey), GovernanceRuntimeError> {
    let text = info.owner_keypair.clone().ok_or_else(|| {
        GovernanceRuntimeError::Adapter(format!("origin: the {what} has no owner keypair"))
    })?;
    let (_, secret) = keypair_text::parse_keypair_text(&text)
        .map_err(|e| GovernanceRuntimeError::Crypto(format!("{what} owner: {e}")))?;
    let secret = Zeroizing::new(secret);
    Ok((text, SigningKey::from_bytes(&secret)))
}

/// Sign and write the `GenesisCert` to `A`/0 with `K_A`, then release `A`
/// and drop `K_A` (zeroized; never persisted). Returns the cert and its
/// stored bytes.
pub(super) async fn write_genesis(
    port: &dyn RecordPort,
    anchor: DhtRecordInfo,
    cert: GenesisCert,
    pseudonym: &SigningKey,
) -> Result<(GenesisCert, Vec<u8>), GovernanceRuntimeError> {
    let (k_a_text, k_a) = owner_signing_key(&anchor, "anchor")?;
    let anchor_owner = k_a.verifying_key().to_bytes();
    let unsigned = genesis::genesis_unsigned_bytes(&cert, &anchor_owner)?;
    let message = genesis_signing_bytes(&anchor.record_key, &unsigned);
    let signed = genesis::SignedGenesis {
        anchor_sig: k_a.sign(&message).to_bytes(),
        creator_sig: pseudonym.sign(&message).to_bytes(),
        cert,
        anchor_owner,
    };
    drop(k_a);
    let bytes = genesis::encode_genesis(&signed)
        .map_err(|e| GovernanceRuntimeError::Encoding(format!("genesis cert: {e}")))?;
    write(
        port,
        anchor.lease,
        community_anchor::GENESIS_CERT,
        bytes.clone(),
        None,
        false,
    )
    .await?;
    port.release(anchor.lease).await;
    drop(k_a_text);
    drop(anchor);
    Ok((signed.cert, bytes))
}

pub(super) async fn write(
    port: &dyn RecordPort,
    lease: LeaseId,
    subkey: u32,
    data: Vec<u8>,
    writer: Option<&str>,
    republish: bool,
) -> Result<(), GovernanceRuntimeError> {
    let outcome = port
        .set_and_wait(lease, subkey, data, writer, republish)
        .await
        .map_err(|e| {
            GovernanceRuntimeError::Adapter(format!("origin: write subkey {subkey}: {e}"))
        })?;
    match outcome {
        SetOutcome::Superseded(stale) => {
            Err(GovernanceRuntimeError::WriteConflict(stale.data.len()))
        }
        other => other
            .require_stored(subkey)
            .map_err(|e| GovernanceRuntimeError::Adapter(format!("origin: {e}"))),
    }
}

/// Seed the fresh log from its already stored signed op rows. Its head
/// names only settled pages. No outbox work survives a failed creation.
/// The in-progress page's lease belongs to the enclosing create, so a
/// deadline can cancel the wait and still release the one-time writer.
pub(super) async fn write_log(
    port: &dyn RecordPort,
    member: LeaseId,
    pending_page: &mut Option<LeaseId>,
    entries: &[Vec<u8>],
) -> Result<Vec<PagePointer>, String> {
    let runs = rekindle_records::chain::page_runs(entries).map_err(|e| e.to_string())?;
    let mut pages: Vec<PagePointer> = Vec::with_capacity(runs.len());
    for run in runs {
        let prev = pages.last().cloned();
        let first_seq = prev.as_ref().map_or(1, |p| p.last_seq + 1);
        let bytes = chain::encode_chain_page(&ChainPage {
            prev,
            first_seq,
            entries: run.to_vec(),
        })
        .map_err(|e| e.to_string())?;
        let (lease, page_key, owner) = port
            .create(&schema::single(), None)
            .await
            .map_err(|e| e.to_string())?;
        *pending_page = Some(lease);
        write(port, lease, 0, bytes, None, false)
            .await
            .map_err(|e| e.to_string())?;
        port.release(lease).await;
        drop(owner);
        *pending_page = None;
        pages.push(PagePointer {
            page_key,
            first_seq,
            last_seq: first_seq + run.len() as u64 - 1,
        });
    }
    let newest = pages.last().cloned().ok_or("genesis op log is empty")?;
    let head = chain::encode_chain_head(&ChainHead {
        newest,
        retired_through: 0,
    })
    .map_err(|e| e.to_string())?;
    write(port, member, member_record::GOV_HEAD, head, None, true)
        .await
        .map_err(|e| e.to_string())?;
    Ok(pages)
}
