//! What a voice session tells whoever shows it: who joined, left, speaks or
//! muted, and how the link is doing. The session's loops emit these through
//! [`crate::session_deps::VoiceSessionDeps::emit_voice_event`].

/// What the send loop learned about our outbound stream this window,
/// from the worst-off peer's receiver reports.
///
/// Carries the measurement types themselves rather than a flattened
/// copy, so the send loop and this event cannot disagree about what a
/// number means. The Tier-1 event projects it to plain scalars at the
/// adapter boundary, which is where a crossing has to be flat.
#[derive(Debug, Clone, Copy)]
pub struct SendLinkStats {
    /// The far end's reception model — loss and discard kept apart,
    /// jitter, and the burst/gap split.
    pub metrics: rekindle_media_stats::ReceptionMetrics,
    /// G.107 R factor and MOS derived from it, plus the link state.
    pub score: rekindle_media_stats::QualityScore,
    /// Round trip, when the report's LSR/DLSR echo yielded a believable
    /// one.
    pub rtt_ms: Option<u32>,
    /// Route one-way delay and mouth-to-ear estimate from the newest
    /// report with a round trip (plan E4.3.0).
    pub route: Option<rekindle_media_stats::RouteEstimate>,
    /// The Opus bitrate this window's measurement led us to set — the
    /// action taken, recorded alongside the reason for it.
    pub bitrate_bps: u32,
}

/// Voice-side events the session/loop modules emit. Mirrors the
/// existing `VoiceEvent` shape but lives in the crate so the trait
/// surface is self-contained.
#[derive(Debug, Clone)]
pub enum VoiceSessionEvent {
    /// A new participant joined the voice channel.
    UserJoined { peer_pubkey: String },
    /// A participant left.
    UserLeft { peer_pubkey: String },
    /// A participant started/stopped speaking (VAD edge).
    UserSpeaking { peer_pubkey: String, speaking: bool },
    /// How loud a participant who speaks is now, 0 to 4
    /// ([`crate::level::LevelMeter`]). Not told when they stop speaking.
    UserLevel { peer_pubkey: String, level: u8 },
    /// A participant muted/unmuted themselves.
    UserMuted { peer_pubkey: String, muted: bool },
    /// Audio device changed (hot-swap).
    DeviceChanged { device_type: String, reason: String },
    /// Packet drops counter (telemetry — W14.4).
    PacketsDropped { count: u64 },
    /// Connection quality summary (every 5 s from send_loop). Quality
    /// is `"good"` / `"fair"` / `"poor"` based on packet loss %.
    ConnectionQuality {
        quality: String,
        /// What the far end measured, from its RFC 3550 receiver
        /// reports. `None` until a report arrives, in which case
        /// `quality` fell back to local send-failure counts — which
        /// cannot see network loss at all.
        link: Option<SendLinkStats>,
    },
    /// Receive-side health (every 5 s from receive_loop): jitter-buffer
    /// drop counters summed across participants since the last report.
    /// Complements `ConnectionQuality` (a SEND-side loss signal) so the
    /// UI can attribute dropouts to the right side of the pipe.
    ReceiveStats {
        rx_overflow_drops: u64,
        rx_late_drops: u64,
        /// Packets dropped because the sender's media key at the
        /// packet's index was missing or failed to decrypt — the visible
        /// signal for a key-distribution race (silence is not an option
        /// for a security-relevant drop).
        rx_key_drops: u64,
    },
}
