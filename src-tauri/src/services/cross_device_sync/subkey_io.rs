//! Read / write the subkeys of the personal sync record.
//!
//! Each subkey value on the wire is `nonce || AES-GCM-ciphertext`,
//! produced by `rekindle_secrets::sync_key::encrypt_subkey` with the
//! subkey index bound into the AAD. A [`SyncDocument`] is read and written in
//! one way, whichever it is: a write joins it with what the record holds.

use rekindle_records::port::OpenIntent;
use std::sync::Arc;

use rekindle_node::host::Host;
use rekindle_records::lease::LeaseId;
use rekindle_records::port::RecordPort;
use rekindle_secrets::sync_key::{decrypt_subkey, encrypt_subkey, SyncKey};
use rekindle_sync::{merge_device_list, merge_manifest, merge_preferences};
use rekindle_types::cross_device_sync::{
    DeviceList, OnboardingDone, SyncManifest, SyncPreferences, SUBKEY_DEVICE_LIST, SUBKEY_MANIFEST,
    SUBKEY_ONBOARDING, SUBKEY_PREFERENCES,
};
use rekindle_types::hybrid_time::ReceivedTime;
use serde::de::DeserializeOwned;
use serde::Serialize;

use super::record::PersonalSyncRecordHandle;
use crate::state::AppState;
use crate::state_helpers;

/// What one subkey of the record holds, whole.
pub trait SyncDocument: Serialize + DeserializeOwned + Default + Send {
    const SUBKEY: u32;

    /// This change of ours, joined with what the record holds.
    #[must_use]
    fn joined(self, held: Self, host: &Host) -> Self;
}

impl SyncDocument for SyncManifest {
    const SUBKEY: u32 = SUBKEY_MANIFEST;

    fn joined(self, held: Self, _host: &Host) -> Self {
        merge_manifest(self, held)
    }
}

impl SyncDocument for OnboardingDone {
    const SUBKEY: u32 = SUBKEY_ONBOARDING;

    fn joined(mut self, held: Self, _host: &Host) -> Self {
        self.communities.extend(held.communities);
        self
    }
}

impl SyncDocument for SyncPreferences {
    const SUBKEY: u32 = SUBKEY_PREFERENCES;

    fn joined(mut self, held: Self, host: &Host) -> Self {
        // What was held opened under this identity's own key.
        self.changed_at = host.stamp_after(ReceivedTime::of_verified(held.changed_at));
        merge_preferences(self, held)
    }
}

impl SyncDocument for DeviceList {
    const SUBKEY: u32 = SUBKEY_DEVICE_LIST;

    fn joined(self, held: Self, _host: &Host) -> Self {
        merge_device_list(self, held)
    }
}

/// The document as the record holds it; an empty one before the first write.
///
/// # Errors
/// The record could not be read, or holds something else.
pub async fn read_document<D: SyncDocument>(
    state: &Arc<AppState>,
    handle: &PersonalSyncRecordHandle,
    sync_key: &SyncKey,
) -> Result<D, String> {
    Ok(read_json(state, handle, D::SUBKEY, sync_key)
        .await?
        .unwrap_or_default())
}

/// Join `ours` with what the record holds, write it, and return it.
///
/// # Errors
/// The record could not be read or written: what was not read is not
/// replaced.
pub async fn write_document<D: SyncDocument>(
    state: &Arc<AppState>,
    handle: &PersonalSyncRecordHandle,
    sync_key: &SyncKey,
    ours: D,
) -> Result<D, String> {
    let held = read_document(state, handle, sync_key).await?;
    let host = state.host.current().ok_or("the host is not running")?;
    let joined = ours.joined(held, &host);
    let encoded = serde_json::to_vec(&joined).map_err(|e| format!("sync document encode: {e}"))?;
    write_subkey(state, handle, D::SUBKEY, sync_key, &encoded).await?;
    Ok(joined)
}

/// Borrow the personal sync record (writable with its owner key) for one
/// read or write, then release it. The release closes the record only when
/// nothing else holds it, so the session's watch lease survives (the old
/// `close_dht_record` here cancelled that watch node-wide).
async fn borrow(
    state: &Arc<AppState>,
    handle: &PersonalSyncRecordHandle,
) -> Result<(Arc<dyn RecordPort>, LeaseId), String> {
    let pool = state_helpers::record_pool(state)?;
    let lease = pool
        .acquire(
            &handle.record_key,
            Some(&handle.owner_keypair_hex),
            OpenIntent::Hold,
        )
        .await
        .map_err(|e| format!("open personal sync record: {e}"))?;
    Ok((pool, lease))
}

/// What one subkey holds, on a borrow of its own; `None` when it was never
/// written.
pub(super) async fn read_json<T: DeserializeOwned>(
    state: &Arc<AppState>,
    handle: &PersonalSyncRecordHandle,
    subkey: u32,
    sync_key: &SyncKey,
) -> Result<Option<T>, String> {
    let (pool, lease) = borrow(state, handle).await?;
    let read = pool.get(lease, subkey, true).await;
    pool.release(lease).await;
    let Some(value) = read.map_err(|e| format!("get_dht_value: {e}"))? else {
        return Ok(None);
    };
    let plaintext = decrypt_subkey(sync_key, subkey, &value.data)?;
    serde_json::from_slice(&plaintext)
        .map(Some)
        .map_err(|e| format!("sync subkey {subkey} decode: {e}"))
}

/// Encrypt and write one subkey, on a borrow of its own.
pub(super) async fn write_subkey(
    state: &Arc<AppState>,
    handle: &PersonalSyncRecordHandle,
    subkey: u32,
    sync_key: &SyncKey,
    plaintext: &[u8],
) -> Result<(), String> {
    let blob = encrypt_subkey(sync_key, subkey, plaintext)?;
    let (pool, lease) = borrow(state, handle).await?;
    let written = pool.set(lease, subkey, blob, None).await;
    pool.release(lease).await;
    let outcome = written.map_err(|e| format!("set_dht_value: {e}"))?;
    if outcome.missed() {
        return Err(format!("sync subkey {subkey} not stored ({outcome:?})"));
    }
    Ok(())
}
