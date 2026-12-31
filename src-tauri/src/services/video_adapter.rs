//! Phase 16 — Community video adapter.
//!
//! Implements `rekindle_video::VideoDeps` against the live `AppState`
//! + `tauri::AppHandle`. The crate's send + receive pipelines
//! parameterise over this trait so the protocol logic stays free of
//! Tauri/Veilid concerns (Invariant 2).

use std::sync::Arc;

use rekindle_codec::community::envelope::CommunityEnvelope;
use rekindle_secrets::ed25519_dalek::SigningKey;
use rekindle_types::hybrid_time::{HybridTime, ReceivedTime};
use rekindle_types::key_format::{pseudonym_hex, KeyFormatError};
use rekindle_video::{VideoDeps, VideoError, VideoEvent};

use crate::channels::{CommunityEvent, VideoCodecIncompatibleEvent, VideoCodecIncompatiblePeer};
use crate::state::AppState;
use crate::state_helpers;

pub struct VideoAdapter {
    pub(crate) state: Arc<AppState>,
    pub(crate) app_handle: tauri::AppHandle,
}

impl VideoAdapter {
    #[must_use]
    pub fn new(state: Arc<AppState>, app_handle: tauri::AppHandle) -> Arc<Self> {
        Arc::new(Self { state, app_handle })
    }
}

/// The Host, whose time authority orders relay changes.
fn running_host(state: &AppState) -> Result<Arc<rekindle_node::host::Host>, VideoError> {
    (state.host.current()).ok_or_else(|| VideoError::Transport("host not started".into()))
}

/// Phase F — the frontend's `CommunityEvent::VideoEnvelopeRejected` for a
/// channel-media envelope that failed `verify_envelope`, built outside the
/// receive pipeline by the gossip ingest core (`services/veilid/app_message`,
/// plan GI4), which returns it for its caller to emit; `map_video_event`
/// maps the pipeline's own `VideoEvent::EnvelopeRejected` through it.
#[must_use]
pub fn rejection_event(
    state: &AppState,
    community_id: String,
    sender_pseudonym: String,
    reason: String,
) -> Option<CommunityEvent> {
    let host = state_helpers::host_governance(state).ok()?;
    pseudonym_hex(&sender_pseudonym).ok()?;
    let display_name = host.member_shown_name(&community_id, &sender_pseudonym);
    Some(CommunityEvent::VideoEnvelopeRejected(
        crate::channels::VideoEnvelopeRejectedEvent {
            community_id,
            sender_pseudonym,
            display_name,
            reason,
        },
    ))
}

/// Build the incompatibility event with the names served by the community.
pub(crate) fn incompatible_event(
    state: &AppState,
    community_id: &str,
    channel_id: &str,
    peers: Vec<String>,
) -> Option<CommunityEvent> {
    let host = state_helpers::host_governance(state).ok()?;
    let peers = peers
        .into_iter()
        .map(|pseudonym_key| {
            pseudonym_hex(&pseudonym_key)?;
            Ok(VideoCodecIncompatiblePeer {
                display_name: host.member_shown_name(community_id, &pseudonym_key),
                pseudonym_key,
            })
        })
        .collect::<Result<_, KeyFormatError>>();
    match peers {
        Ok(peers) => Some(CommunityEvent::VideoCodecIncompatible(
            VideoCodecIncompatibleEvent {
                community_id: community_id.to_owned(),
                channel_id: channel_id.to_owned(),
                peers,
            },
        )),
        Err(error) => {
            tracing::warn!(%error, "invalid video capability peer");
            None
        }
    }
}

impl VideoDeps for VideoAdapter {
    fn channel_sender_keys(
        &self,
        community_id: &str,
        channel_id: &str,
    ) -> std::sync::Arc<rekindle_secrets::media_sender_key::keyring::ChannelSenderKeys> {
        self.state.voice_sender_keys.keys(community_id, channel_id)
    }

    fn community_signing_key(&self, community_id: &str) -> Option<SigningKey> {
        let secret = crate::state_helpers::identity_secret(&self.state)?;
        Some(rekindle_crypto::group::pseudonym::derive_community_pseudonym(&secret, community_id))
    }

    fn send_to_channel(
        &self,
        community_id: &str,
        channel_id: &str,
        envelope: &CommunityEnvelope,
    ) -> Result<(), rekindle_video::VideoError> {
        crate::services::voice_adapter::media_egress::send_video_envelope(
            &self.state,
            community_id,
            channel_id,
            envelope,
        )
        .map_err(rekindle_video::VideoError::Transport)
    }

    fn local_active_channel(&self, community_id: &str) -> Option<String> {
        let ve = self.state.voice_engine.lock();
        let handle = ve.as_ref()?;
        (handle.community_id.as_deref() == Some(community_id)).then(|| handle.channel_id.clone())
    }

    fn request_media_key(&self, community_id: &str, channel_id: &str, sender: &str, index: u64) {
        crate::services::voice_adapter::media_keys::request_media_key(
            &self.state,
            community_id,
            channel_id,
            sender,
            index,
        );
    }

    fn stamp(&self, community_id: &str) -> Result<HybridTime, VideoError> {
        Ok(running_host(&self.state)?.stamp_in(community_id))
    }

    fn place(&self, community_id: &str, received: ReceivedTime) -> Result<HybridTime, VideoError> {
        Ok(running_host(&self.state)?.place_in(community_id, received))
    }

    fn emit_event(&self, event: VideoEvent) {
        // Phase 11 Tier 1 — high-throughput reassembled frames bypass the
        // `community-event` bus and go straight to the per-community
        // `ipc::Channel` the video panel registered. The low-rate control
        // events (acks, keyframe requests, topology, capabilities) stay on
        // the event bus.
        if let VideoEvent::FrameReady {
            community_id,
            sender_pseudonym,
            stream_id,
            frame_seq,
            keyframe,
            codec,
            timestamp,
            payload,
        } = event
        {
            use base64::Engine as _;
            self.state.video_channels.send_community(
                &community_id,
                crate::video_channels::CommunityVideoFrameMsg {
                    community_id: community_id.clone(),
                    sender_pseudonym,
                    stream_id: hex::encode(stream_id),
                    frame_seq,
                    keyframe,
                    codec: codec.wire_str().to_string(),
                    timestamp,
                    payload_b64: base64::engine::general_purpose::STANDARD.encode(&payload),
                },
            );
            return;
        }
        // Phase B — feed a gossiped MediaCapabilities into the per-call
        // video session aggregator BEFORE forwarding the raw advertisement
        // to the frontend, so the frontend store sees the policy
        // re-emission (`CommunityEvent::VideoSessionConfig`) in the same
        // event stream as the cap update that produced it. The aggregator
        // emit and the raw cap emit both ride the existing dispatch queue
        // — order is preserved.
        if let VideoEvent::MediaCapabilities {
            community_id,
            sender_pseudonym,
            channel_id,
            max_pixel_count,
            max_fps,
            encode_codecs,
            decode_codecs,
            supports_optimize_for_latency,
            supported_scalability_modes,
        } = &event
        {
            let caps = rekindle_video::MediaCapabilities {
                max_pixel_count: *max_pixel_count,
                max_fps: *max_fps,
                encode_codecs: encode_codecs.clone(),
                decode_codecs: decode_codecs.clone(),
                supports_optimize_for_latency: *supports_optimize_for_latency,
                supported_scalability_modes: supported_scalability_modes.clone(),
            };
            if let Err(e) = crate::services::community::video_session::on_peer_caps_received(
                &self.state,
                community_id,
                channel_id,
                sender_pseudonym,
                caps,
            ) {
                tracing::warn!(error = %e, "video_session::on_peer_caps_received failed");
            }
        }
        // Native-owned streams answer keyframe requests in the backend
        // (force-key-unit into vp8enc); the event still flows to the
        // frontend, where forceKeyframe is a no-op for stream ids the
        // webview sender doesn't own.
        if let VideoEvent::KeyframeRequest { stream_id, .. } = &event {
            let _ = crate::services::native_video::on_keyframe_request(&self.state, stream_id);
        }
        // `None` for receiver feedback the backend consumed above
        // (`on_peer_caps_received`). See `map_video_event`.
        if let Some(mapped) = map_video_event(&self.state, event) {
            crate::event_dispatch::emit_community(&self.app_handle, mapped);
        }
    }

    fn note_frame_completed(
        &self,
        stream_id: [u8; 16],
        sender: &str,
        frame_seq: u32,
        recovered_via_fec: bool,
    ) {
        if let Some(media) = crate::state_helpers::voice_media(&self.state) {
            media.quality().note_frame_completed(
                &hex::encode(stream_id),
                sender,
                frame_seq,
                recovered_via_fec,
            );
        }
    }
}

/// Translate a `VideoEvent` into the frontend payload, or `None` when
/// the frontend has no use for it.
///
/// `MediaCapabilities` returns `None`: it is receiver feedback the backend
/// consumes itself, in `video_session::on_peer_caps_received`, which runs
/// in `emit_event` before this mapper.
///
/// This is the rule the architecture already applies to audio: feedback
/// plumbing stays inside whichever process owns the codec. See
/// `docs/plans/video-media-engine.md`.
fn map_video_event(state: &AppState, event: VideoEvent) -> Option<CommunityEvent> {
    Some(match event {
        // Phase 11 Tier 1 — frames are routed to the per-community
        // `ipc::Channel` in `emit_event` before this mapper runs, so a
        // `FrameReady` here means the dispatch invariant was violated.
        VideoEvent::FrameReady { .. } => {
            unreachable!("FrameReady is forwarded to the video ipc::Channel in emit_event")
        }
        // Receiver feedback the backend consumes itself — see the doc
        // comment above.
        VideoEvent::MediaCapabilities { .. } => return None,
        VideoEvent::KeyframeRequest {
            community_id,
            sender_pseudonym,
            channel_id,
            stream_id,
        } => CommunityEvent::VideoKeyframeRequest(crate::channels::VideoKeyframeRequestEvent {
            community_id,
            sender_pseudonym,
            channel_id,
            stream_id: hex::encode(stream_id),
        }),
        VideoEvent::TopologyChange {
            community_id,
            sender_pseudonym,
            channel_id,
            stream_id,
            relay_host_pseudonym,
            reason,
        } => CommunityEvent::VideoTopologyChange(crate::channels::VideoTopologyChangeEvent {
            community_id,
            sender_pseudonym,
            channel_id,
            stream_id: hex::encode(stream_id),
            relay_host_pseudonym,
            reason,
        }),
        // Phase F — surface the asymmetric-drop case to the UI so
        // sender-side and receiver-side observers both see the same
        // verification failure. The frontend listens on
        // `community-event` and shows a toast / status pill instead of
        // requiring a grep through Rust logs to detect the condition.
        VideoEvent::EnvelopeRejected {
            community_id,
            sender_pseudonym,
            reason,
        } => return rejection_event(state, community_id, sender_pseudonym, reason),
    })
}

// ── Free-fn facades (preserve pre-Phase-16 signatures) ───────────────

/// Build a video frame (encrypt + fragment + sign) and queue it on every
/// roster peer's route, behind audio (plan E4.3.3). Returns the fragment
/// count.
pub fn send_video_frame(
    state: &crate::state::SharedState,
    community_id: &str,
    channel_id: &str,
    request: &rekindle_video::VideoFrameSend,
) -> Result<u32, String> {
    let app_handle = state
        .app_handle
        .read()
        .clone()
        .ok_or_else(|| "app handle not initialized".to_string())?;
    let adapter = VideoAdapter::new(state.clone(), app_handle);
    let frame = rekindle_video::build_video_frame(
        adapter.as_ref(),
        &state.video_reassembly,
        community_id,
        channel_id,
        request,
    )
    .map_err(|e| e.to_string())?;
    let fragment_count = u32::try_from(frame.envelopes.len()).unwrap_or(u32::MAX);
    let routes = crate::services::voice_adapter::media_egress::send_video_frame(
        state,
        community_id,
        channel_id,
        &frame,
    )?;
    if routes == 0 {
        // Every route is paused or waiting for a keyframe; the allocator
        // has the encoder's next keyframe coming.
        tracing::trace!(
            target: "rekindle_video::send",
            community_id,
            channel_id,
            frame_seq = frame.frame_seq,
            "video frame refused by every route"
        );
    }
    Ok(fragment_count)
}

/// Receive-side dispatcher facade. Builds a VideoAdapter + delegates
/// to `rekindle_video::handle_video_payload`.
pub fn handle_video_payload(
    app_handle: &tauri::AppHandle,
    state: &Arc<AppState>,
    community_id: &str,
    sender_pseudonym: &str,
    payload: rekindle_codec::community::envelope::ControlPayload,
) {
    let adapter = VideoAdapter::new(state.clone(), app_handle.clone());
    let now_ms = u32::try_from(state.clock.now_ms() % u64::from(u32::MAX)).unwrap_or(0);
    rekindle_video::handle_video_payload(
        adapter.as_ref(),
        &state.video_reassembly,
        community_id,
        sender_pseudonym,
        payload,
        now_ms,
    );
}
