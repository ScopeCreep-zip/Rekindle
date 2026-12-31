//! The user's preferences (plan D1): per identity, in its database
//! (`app_settings`, `app_input_channels`), so they reset with it (D9).
//! Launch-at-login is not here: it is the OS login item's state, which the
//! desktop shell reads from its autostart plugin.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// One local capture or playback preference. Null selects the system
/// default. The bus uses postcard, which requires external tagging.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MediaDeviceChoice {
    Input {
        id: Option<String>,
    },
    Output {
        id: Option<String>,
    },
    Camera {
        id: Option<String>,
        label: Option<String>,
    },
}

impl MediaDeviceChoice {
    /// Put the choice in `prefs`.
    pub fn apply(self, prefs: &mut Preferences) {
        match self {
            Self::Input { id } => prefs.input_device = id,
            Self::Output { id } => prefs.output_device = id,
            Self::Camera { id, label } => {
                prefs.video_device_id = id;
                prefs.video_device_label = label;
            }
        }
    }
}

/// Every preference a host keeps for the identity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preferences {
    pub notifications_enabled: bool,
    pub notification_sound: bool,
    pub start_minimized: bool,
    /// Scan the process table for games, for the local game-time history
    /// (plan E7.2). Changed only by `SetGameDetection`, which starts or
    /// stops the scanner at once.
    pub game_detection_enabled: bool,
    /// Seconds between game scans, 1–3600.
    pub game_scan_interval_secs: u32,
    /// Selected input device name (`None` = system default).
    pub input_device: Option<String>,
    /// Selected output device name (`None` = system default).
    pub output_device: Option<String>,
    /// Selected camera deviceId (WebView MediaDevices; `None` = default).
    pub video_device_id: Option<String>,
    /// Selected camera label: WebKit deviceIds are origin/data-store salted
    /// and rotate across reinstalls, so the label is the stable key.
    /// Selection resolves id first, then label, then the default.
    pub video_device_label: Option<String>,
    /// Input volume multiplier, 0.0–1.0.
    pub input_volume: f32,
    /// Input-channel choice per input device name, 0-based (plan C7.24b,
    /// Mumble's input channel mask). A device without an entry averages
    /// all its channels.
    pub input_channels: BTreeMap<String, Vec<u16>>,
    /// Output volume multiplier, 0.0–1.0.
    pub output_volume: f32,
    pub noise_suppression: bool,
    pub echo_cancellation: bool,
    /// Minutes of inactivity before auto-away, 0 (off) to 1440.
    pub auto_away_minutes: u32,
    /// Accepting a friend request also volunteers a Strand Relay route for
    /// that friend. Off by default: explicit consent, per friend, never
    /// network-wide (W11.3).
    pub auto_volunteer_relay_for_new_friends: bool,
    /// The synthesized ring and ringback, independent of message sounds.
    pub ringtone_enabled: bool,
    /// Ringtone volume, 0.0–1.0.
    pub ringtone_volume: f32,
    /// Silence OS notifications and message sounds during a call.
    pub in_call_dnd_auto_enable: bool,
    /// Send and honor DM read receipts (plan E2.5, r10): reciprocal, off
    /// by default, never sent while Invisible. Changed only by the
    /// trust-changing `SetReadReceiptsEnabled`.
    pub read_receipts_enabled: bool,
    /// Send our game totals to friends (plan E7.2): opt-in, off by
    /// default. Changed only by the trust-changing `SetShareGameTotals`.
    pub share_game_totals: bool,
    /// Show friends the game we are playing (plan E7.2): split from
    /// detection, off by default. Changed only by the trust-changing
    /// `SetShareCurrentGame`; a game on the hide list is never shown.
    pub share_current_game: bool,
    /// Keep the local activity feed (plan E7.15, Infoview design §3.3): on
    /// by default, local only. Changed only by `SetKeepActivityLog`, which
    /// clears the feed when it turns it off.
    pub keep_activity_log: bool,
    /// What an OS notification shows (prod research batch 7, Signal's
    /// "Show: name and message / name only / no name or message").
    pub notification_content: NotificationContent,
}

/// What an OS notification shows of who wrote and what they wrote. A
/// "name" is a sender, a contact, or a channel and community (a community
/// message is titled by its channel); "content" is what someone wrote: a
/// message's text and an event's title. The default is [`Self::NameOnly`]
/// (decided from research 2026-10-24: the threat model's vulnerable users
/// and prod research batch 7 N1, whose conservative choice is name only
/// or nothing; Signal also hides content while locked).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NotificationContent {
    /// The name and the content.
    NameAndMessage,
    /// The name (sender, contact, or channel), no content: no message text
    /// and no event title.
    #[default]
    NameOnly,
    /// Neither: only that something arrived.
    Nothing,
}

impl NotificationContent {
    /// Its `app_settings.notification_content` value.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NameAndMessage => "name_and_message",
            Self::NameOnly => "name_only",
            Self::Nothing => "nothing",
        }
    }

    /// The value [`Self::as_str`] stored, `None` for any other text.
    #[must_use]
    pub fn from_stored(text: &str) -> Option<Self> {
        [Self::NameAndMessage, Self::NameOnly, Self::Nothing]
            .into_iter()
            .find(|content| content.as_str() == text)
    }
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            notifications_enabled: true,
            notification_sound: true,
            start_minimized: false,
            game_detection_enabled: true,
            game_scan_interval_secs: 15,
            input_device: None,
            output_device: None,
            video_device_id: None,
            video_device_label: None,
            input_volume: 1.0,
            input_channels: BTreeMap::new(),
            output_volume: 1.0,
            noise_suppression: true,
            echo_cancellation: true,
            auto_away_minutes: 10,
            auto_volunteer_relay_for_new_friends: false,
            ringtone_enabled: true,
            ringtone_volume: 0.4,
            in_call_dnd_auto_enable: true,
            read_receipts_enabled: false,
            share_game_totals: false,
            share_current_game: false,
            keep_activity_log: true,
            notification_content: NotificationContent::NameOnly,
        }
    }
}
