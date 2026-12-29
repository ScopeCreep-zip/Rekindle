//! Phase 22.e-REDO — pure CRDT merge rules for the personal sync
//! record.
//!
//! Architecture §28.4 line 3074 prescribes the conflict-resolution
//! contract:
//!
//! - **What was read**: [`super::read_pages`].
//! - **Preferences**: the later change wins, whole (LWW).
//! - **Manifest**: union of communities, latest `joined_at` wins
//!   per `community_id`.
//! - **Device list**: union; if the same `device_id` shows up with
//!   both `unpaired_at = None` and `unpaired_at = Some(_)`, the
//!   unpaired wins (cannot un-unpair without explicit re-pair).
//!
//! Lifted from `src-tauri/services/cross_device_sync/merge.rs`
//! verbatim — these were already pure functions; this is the
//! mechanical port under Invariant 7 (every CRDT decision lives in
//! the crate).

use std::collections::HashMap;

use rekindle_types::cross_device_sync::{
    DeviceList, DeviceListEntry, SyncCommunityRef, SyncManifest, SyncPreferences,
};

#[must_use]
pub fn merge_preferences(local: SyncPreferences, remote: SyncPreferences) -> SyncPreferences {
    if remote.changed_at > local.changed_at {
        remote
    } else {
        local
    }
}

#[must_use]
pub fn merge_manifest(local: SyncManifest, remote: SyncManifest) -> SyncManifest {
    let mut by_id: HashMap<String, SyncCommunityRef> = HashMap::new();
    for entry in local.communities.into_iter().chain(remote.communities) {
        by_id
            .entry(entry.community_id.clone())
            .and_modify(|e| {
                if entry.joined_at > e.joined_at {
                    *e = entry.clone();
                }
            })
            .or_insert(entry);
    }
    let mut communities: Vec<SyncCommunityRef> = by_id.into_values().collect();
    communities.sort_by(|a, b| a.community_id.cmp(&b.community_id));
    SyncManifest { communities }
}

#[must_use]
pub fn merge_device_list(local: DeviceList, remote: DeviceList) -> DeviceList {
    let mut by_id: HashMap<String, DeviceListEntry> = HashMap::new();
    for entry in local.devices.into_iter().chain(remote.devices) {
        by_id
            .entry(entry.device_id.clone())
            .and_modify(|e| {
                // Unpaired wins — see module doc.
                if entry.unpaired_at.is_some() && e.unpaired_at.is_none() {
                    *e = entry.clone();
                } else if entry.paired_at > e.paired_at && entry.unpaired_at.is_none() {
                    e.display_name.clone_from(&entry.display_name);
                    e.paired_at = entry.paired_at;
                }
            })
            .or_insert(entry);
    }
    let mut devices: Vec<DeviceListEntry> = by_id.into_values().collect();
    devices.sort_by(|a, b| a.device_id.cmp(&b.device_id));
    DeviceList { devices }
}

#[cfg(test)]
#[path = "merge_tests.rs"]
mod tests;
