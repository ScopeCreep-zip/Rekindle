//! Personal sync record watch loop (architecture §28.4 line 3071).
//!
//! All paired devices `watch_dht_values` on every subkey of the
//! shared personal record. When a value change fires, the central
//! `dht_watch::handle_value_change` dispatcher delegates to
//! [`try_handle_personal_sync_change`] which decrypts the affected
//! subkey and merges it into local state.

use rekindle_records::port::OpenIntent;
use std::sync::Arc;

use rekindle_secrets::sync_key::{decrypt_subkey, SyncKey};
use rekindle_types::cross_device_sync::{OnboardingDone, SUBKEY_COUNT};

use super::record::{open_personal_sync_record, PersonalSyncRecordHandle};
use crate::db_helpers::db_fire;
use crate::state::AppState;
use crate::state_helpers;
use rekindle_db::Db;

/// Open the personal sync record (if one exists), request a watch over all
/// of it, and begin to share what is read. Idempotent.
pub async fn start_personal_sync_watch(state: &Arc<AppState>, pool: &Db) -> Result<(), String> {
    let Some(handle) = open_personal_sync_record(state, pool).await else {
        return Ok(());
    };
    // The watch rides a lease the session keeps (`personal_sync_lease`),
    // so a transaction's borrow and release never cancels it.
    if state.personal_sync_lease.lock().is_some() {
        return Ok(());
    }
    let record_pool = state_helpers::record_pool(state)?;
    let lease = record_pool
        .acquire(
            &handle.record_key,
            Some(&handle.owner_keypair_hex),
            OpenIntent::Hold,
        )
        .await
        .map_err(|e| format!("open personal sync record: {e}"))?;
    if let Err(e) = record_pool
        .watch(lease, &(0..u32::from(SUBKEY_COUNT)).collect::<Vec<u32>>())
        .await
    {
        record_pool.release(lease).await;
        return Err(format!("watch personal sync: {e}"));
    }
    let previous = state.personal_sync_lease.lock().replace(lease);
    if let Some(previous) = previous {
        // Another call began it meanwhile, and shares already.
        record_pool.release(previous).await;
        return Ok(());
    }
    let shared = Arc::clone(state);
    state_helpers::spawn_in_login_with_token(state, "share what is read", move |stop| {
        super::read_state::run(shared, handle, stop)
    });
    Ok(())
}

/// Returns `true` if `record_key` matches the local personal sync
/// record and the change was handled. Called from the central DHT
/// watch dispatcher.
pub async fn try_handle_personal_sync_change(
    state: &Arc<AppState>,
    pool: &Db,
    record_key: &str,
    subkeys: &[u32],
    inline_value: Option<&[u8]>,
) -> bool {
    let Some(handle) = open_personal_sync_record(state, pool).await else {
        return false;
    };
    if handle.record_key != record_key {
        return false;
    }
    let Some(master_secret) = crate::state_helpers::identity_secret(state) else {
        return false;
    };
    let sync_key = SyncKey::from_master_secret(&master_secret[..]);

    for &subkey in subkeys {
        if subkey >= u32::from(SUBKEY_COUNT) {
            continue;
        }
        let blob = if subkeys.first() == Some(&subkey) && inline_value.is_some() {
            inline_value.map_or_default(<[u8]>::to_vec)
        } else {
            let Ok(record_pool) = state_helpers::record_pool(state) else {
                return true;
            };
            match record_pool
                .read_once(&handle.record_key, subkey, true)
                .await
            {
                Ok(Some(v)) => v.data,
                Ok(None) | Err(_) => continue,
            }
        };
        let plaintext = match decrypt_subkey(&sync_key, subkey, &blob) {
            Ok(p) => p,
            Err(e) => {
                tracing::warn!(subkey, error = %e, "personal sync subkey decrypt failed");
                continue;
            }
        };
        apply_remote_subkey(state, pool, &handle, subkey, &plaintext).await;
    }
    true
}

async fn apply_remote_subkey(
    state: &Arc<AppState>,
    pool: &Db,
    handle: &PersonalSyncRecordHandle,
    subkey: u32,
    plaintext: &[u8],
) {
    // Pure decode via the crate; this function owns the per-variant
    // side effect. Unknown subkeys + JSON-decode failures yield `None`
    // and are skipped.
    //
    // What was read goes to the Host, which stores it and tells every
    // frontend what that leaves unread. Preferences, the manifest and
    // the device list are read on demand by the settings commands; applying
    // a remote change to the live preferences (merged against the local
    // ones) and announcing it is plan step E6 (`preferences-changed`). The
    // previous emit went to a channel no window listened on, merged against
    // defaults rather than local values.
    let Some(decoded) = rekindle_sync::classify_remote_subkey(subkey, plaintext) else {
        return;
    };
    match decoded {
        rekindle_sync::RemoteSubkeyDecoded::ReadPage(read) => {
            let Some(host) = state.host.current() else {
                return;
            };
            let host = host.friend_host();
            if let Err(e) = rekindle_transport::operations::reading::join(host.as_ref(), read).await
            {
                tracing::warn!(subkey, error = %e, "what another device read was not stored");
            }
        }
        rekindle_sync::RemoteSubkeyDecoded::Onboarding(done) => {
            finish_onboarding(pool, &handle.owner_key, done);
        }
        rekindle_sync::RemoteSubkeyDecoded::Preferences(_)
        | rekindle_sync::RemoteSubkeyDecoded::Manifest(_)
        | rekindle_sync::RemoteSubkeyDecoded::DeviceList(_) => {
            tracing::debug!(subkey, "remote personal-sync subkey changed");
        }
    }
}

/// Onboarding finished on another device is finished here. The per-community
/// pseudonym is deterministic per identity (architecture §28.4), so the same
/// member row exists on every paired device.
fn finish_onboarding(pool: &Db, owner_key: &str, done: OnboardingDone) {
    let owner_key = owner_key.to_string();
    db_fire(pool, "finish onboarding done elsewhere", move |conn| {
        let tx = conn.transaction()?;
        for community_id in &done.communities {
            rekindle_db::repo::members::set_my_onboarding_complete(&tx, &owner_key, community_id)?;
        }
        tx.commit()?;
        Ok(())
    });
}
