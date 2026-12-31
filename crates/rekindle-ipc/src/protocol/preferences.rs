//! The identity's preferences the Host acts on, carried as
//! `IpcRequest::Preferences`. Each change answers the preferences as they
//! now are.
//!
//! Whether we tell friends what we read or play, scan for games, turn Away or
//! keep a log is the user's own, so no agent changes any of them.

use rekindle_types::preferences::{MediaDeviceChoice, Preferences};

use super::request::{domain, request};

request! {
    /// Turn DM read receipts on or off (plan E2.5, r10):
    /// `Preferences.read_receipts_enabled`.
    #[derive(Debug)]
    SetReadReceiptsEnabled { enabled: bool },
    "SetReadReceiptsEnabled", Write, Authenticated, None => Preferences
}

request! {
    /// Share our game totals with friends, or stop (plan E7.2):
    /// `Preferences.share_game_totals`; turning it on sends them to every
    /// accepted friend.
    #[derive(Debug)]
    SetShareGameTotals { enabled: bool },
    "SetShareGameTotals", Write, Authenticated, None => Preferences
}

request! {
    /// Scan for games or stop (plan E7.2):
    /// `Preferences.game_detection_enabled`, local only. Off, no process is
    /// scanned; the change takes effect at once.
    #[derive(Debug)]
    SetGameDetection { enabled: bool },
    "SetGameDetection", Write, Authenticated, None => Preferences
}

request! {
    /// Auto-away's idle threshold, minutes, 0 off (plan E7.4):
    /// `Preferences.auto_away_minutes`, local only, applied at once: an
    /// auto-away whose reason went (off, or a threshold above our idle time)
    /// restores the status it replaced; a status the user picked stays.
    #[derive(Debug)]
    SetAutoAway { minutes: u32 },
    "SetAutoAway", Write, Authenticated, None => Preferences
}

request! {
    /// Show friends the game we play, or stop (plan E7.2):
    /// `Preferences.share_current_game`, split from detection, off by
    /// default; a hidden game is never shown.
    #[derive(Debug)]
    SetShareCurrentGame { enabled: bool },
    "SetShareCurrentGame", Write, Authenticated, None => Preferences
}

request! {
    /// Keep the local activity feed or stop (plan E7.15, Infoview design
    /// §3.3): `Preferences.keep_activity_log`, on by default, local only.
    /// Off clears the feed and no entry is written until it is turned on
    /// again.
    #[derive(Debug)]
    SetKeepActivityLog { enabled: bool },
    "SetKeepActivityLog", Write, Authenticated, None => Preferences
}

request! {
    /// Read the saved media device selections.
    #[derive(Debug)]
    MediaDevicesGet,
    "MediaDevicesGet", Query, Authenticated, None => Preferences
}

request! {
    /// Set one local capture or playback preference.
    SetMediaDevice { choice: MediaDeviceChoice },
    "SetMediaDevice", Write, Authenticated, None => Preferences
}

/// A device's name can name its owner.
impl std::fmt::Debug for SetMediaDevice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SetMediaDevice").finish_non_exhaustive()
    }
}

domain! {
    /// A request about the preferences. The order is the wire: a request is
    /// added at the end.
    PreferencesRequest in Preferences {
        SetReadReceiptsEnabled,
        SetShareGameTotals,
        SetGameDetection,
        SetAutoAway,
        SetShareCurrentGame,
        SetKeepActivityLog,
        MediaDevicesGet,
        SetMediaDevice,
    }
}
