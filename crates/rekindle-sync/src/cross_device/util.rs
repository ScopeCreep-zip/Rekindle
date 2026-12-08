//! Pure helpers shared by the cross-device sync paths.
//!
//! Centralises `generate_device_id` (pre-port duplicated across
//! `pairing.rs` + `record.rs`) and the `classify_remote_subkey`
//! decode dispatch the watch loop uses to map a raw subkey
//! plaintext into a typed payload.

use rand::Rng;
use rekindle_types::cross_device_sync::{
    DeviceList, ReadState, SyncManifest, SyncPreferences, SUBKEY_DEVICE_LIST, SUBKEY_MANIFEST,
    SUBKEY_PREFERENCES, SUBKEY_READ_STATE,
};

/// Generate a 16-byte random device ID (hex-encoded). Architecture
/// §28.4 — device IDs are opaque per-identity identifiers; the only
/// requirement is uniqueness across the user's paired devices.
#[must_use]
pub fn generate_device_id() -> String {
    let mut bytes = [0u8; 16];
    rand::rand_core::UnwrapErr(rand::rngs::SysRng).fill_bytes(&mut bytes);
    hex::encode(bytes)
}

/// Typed decode of a remote personal-sync-record subkey payload.
/// `apply_remote_subkey` in the watch loop dispatches on this; the
/// host applies the per-variant side effect (DB upsert for
/// ReadState, event emit for Preferences / Manifest / DeviceList).
#[derive(Debug, Clone)]
pub enum RemoteSubkeyDecoded {
    ReadState(ReadState),
    Preferences(SyncPreferences),
    Manifest(SyncManifest),
    DeviceList(DeviceList),
}

/// Decode one remote subkey payload. Returns `None` for unknown
/// subkeys or JSON-decode failures (the watch loop silently skips
/// them — pre-port behaviour preserved).
#[must_use]
pub fn classify_remote_subkey(subkey: u32, plaintext: &[u8]) -> Option<RemoteSubkeyDecoded> {
    match subkey {
        SUBKEY_READ_STATE => serde_json::from_slice::<ReadState>(plaintext)
            .ok()
            .map(RemoteSubkeyDecoded::ReadState),
        SUBKEY_PREFERENCES => serde_json::from_slice::<SyncPreferences>(plaintext)
            .ok()
            .map(RemoteSubkeyDecoded::Preferences),
        SUBKEY_MANIFEST => serde_json::from_slice::<SyncManifest>(plaintext)
            .ok()
            .map(RemoteSubkeyDecoded::Manifest),
        SUBKEY_DEVICE_LIST => serde_json::from_slice::<DeviceList>(plaintext)
            .ok()
            .map(RemoteSubkeyDecoded::DeviceList),
        _ => None,
    }
}

#[cfg(test)]
#[path = "util_tests.rs"]
mod tests;
