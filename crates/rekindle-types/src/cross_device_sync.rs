//! Architecture §28.4 — cross-device sync types.
//!
//! Each user owns one personal DFLT record at a stable key derived from
//! their master identity. The record holds 4 well-known subkeys, each
//! storing one CRDT-merged document type, then the pages of what was read.
//! All payloads on-the-wire are AES-256-GCM encrypted with a sync key derived
//! from the master identity (see `rekindle-secrets::sync_key`).

use std::collections::BTreeSet;
use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::hybrid_time::HybridTime;
use crate::read_position::ReadPosition;
use crate::subscription_events::ConversationRef;

pub const SUBKEY_MANIFEST: u32 = 0;
pub const SUBKEY_ONBOARDING: u32 = 1;
pub const SUBKEY_PREFERENCES: u32 = 2;
pub const SUBKEY_DEVICE_LIST: u32 = 3;
/// The pages of what was read. Which page a conversation is on never changes,
/// so two devices always join it in one place.
pub const READ_PAGES: Range<u32> = 4..32;
/// As many as each hold a whole value: Veilid gives a record 1 MiB, and a
/// subkey its share of that, 32 KiB at most.
pub const SUBKEY_COUNT: u16 = 32;

/// Subkey 0 — top-level record listing the communities this identity
/// participates in. Two devices' lists are joined, and of one community the
/// later joining stands.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncManifest {
    pub communities: Vec<SyncCommunityRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncCommunityRef {
    pub community_id: String,
    pub joined_at: u64,
    pub display_name: String,
}

/// Subkey 1: the communities whose onboarding was finished on one of the
/// devices, so that the others skip it. A community is only ever added:
/// leaving and joining again resets the local copy.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnboardingDone {
    pub communities: BTreeSet<String>,
}

/// What this identity has read of one conversation, on a page of
/// [`READ_PAGES`]. Two devices' entries are joined ([`ReadPosition::join`]), so
/// neither claims a message that nobody saw, and marking unread on one device
/// holds on all.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadStateEntry {
    pub conversation: ConversationRef,
    pub position: ReadPosition,
}

/// Subkey 2 — UI / notification preferences. The later change replaces them
/// whole.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncPreferences {
    pub notification_default_level: Option<u32>,
    pub theme: Option<String>,
    pub language: Option<String>,
    pub quiet_hours_start: Option<String>,
    pub quiet_hours_end: Option<String>,
    /// From the node that wrote them, whatever a window sends here.
    #[serde(default)]
    pub changed_at: HybridTime,
}

/// Subkey 3 — registered devices. Each device adds itself when paired,
/// and an `unpaired_at` field is set when one is removed (kept around
/// so other devices learn about the removal even after the entry is
/// replaced).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceList {
    pub devices: Vec<DeviceListEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceListEntry {
    pub device_id: String,
    pub device_public_key: String,
    pub display_name: String,
    pub paired_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unpaired_at: Option<u64>,
}

/// Wire payload sent device-to-device during the pairing handshake.
/// `wrapped_master_secret` is AES-256-GCM(`derived_pairing_key`,
/// nonce, master_identity_secret_bytes); `pairing_salt` accompanies
/// the pairing code so the receiver can re-derive the wrapping key.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingPayload {
    pub wrapped_master_secret: Vec<u8>,
    pub nonce: Vec<u8>,
    pub pairing_salt: Vec<u8>,
    pub display_name: String,
}

/// Wire payload an existing device sends back to confirm pairing
/// success and share the personal DFLT record key the new device
/// should start watching.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingAccept {
    pub personal_record_key: String,
    pub assigned_device_id: String,
}

/// `app_call` envelope for the cross-device sync subsystem. Carries
/// its own `type` discriminant so the central app_call dispatcher in
/// `services/veilid/network.rs` can distinguish sync traffic from
/// `CommunityEnvelope` traffic without ambiguity.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "data")]
pub enum SyncEnvelope {
    PairingRequest(PairingPayload),
}
