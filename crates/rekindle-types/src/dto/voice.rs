//! Results for actions on the Host's voice session.

use serde::{Deserialize, Serialize};

use crate::subscription_events::VoiceScope;

/// A community voice session the Host is holding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceJoined {
    pub joined: bool,
    pub community: String,
    pub channel: String,
    pub muted: bool,
    pub deafened: bool,
}

/// A community voice session the Host has ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceLeft {
    pub left: bool,
    pub community: String,
    pub channel: String,
}

/// The controls of the live session after applying the requested change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceControls {
    pub muted: bool,
    pub deafened: bool,
}

/// One audio device the Host can enumerate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceDevice {
    pub id: String,
    pub name: String,
    pub is_default: bool,
    /// The number of selectable input channels. Zero for output devices.
    pub channels: u16,
}

/// The Host's audio device inventory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceDevices {
    pub input_devices: Vec<VoiceDevice>,
    pub output_devices: Vec<VoiceDevice>,
}

/// Saved device IDs. A null ID selects the system default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceDeviceSelection {
    pub input_device: Option<String>,
    pub output_device: Option<String>,
}

/// The session's actual audio endpoint. The external tag works with postcard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum VoiceEndState {
    Device {
        id: String,
        name: String,
        stands_in_for: Option<String>,
    },
    Unavailable {
        reason: String,
    },
    Headless,
    Idle,
}

/// The current local voice session and its display notices.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceStatus {
    pub session: Option<VoiceScope>,
    pub start_refusal: Option<String>,
    pub muted: bool,
    pub deafened: bool,
    pub input: VoiceEndState,
    pub output: VoiceEndState,
    pub notice: String,
}
