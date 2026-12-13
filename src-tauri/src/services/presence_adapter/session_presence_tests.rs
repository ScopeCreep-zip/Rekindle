//! Our beat and presence row name our voice channel only until our leave
//! of it begins (#125): the beat the leave itself fires says we left, though
//! the session is torn down only after the leave's sends.

use std::sync::Arc;

use rekindle_presence::SessionPresence as _;
use rekindle_voice::transport::VoiceTransport;

use super::DesktopSessionPresence;
use crate::state::{AppState, VoiceEngineHandle};

const COMMUNITY: &str = "c1";
const CHANNEL: &str = "lounge";

/// A community voice session on `state`, as session setup records it;
/// its transport, to begin the leave on.
fn in_voice(state: &AppState) -> Arc<tokio::sync::Mutex<VoiceTransport>> {
    let transport = VoiceTransport::new(CHANNEL.to_string());
    let handle = VoiceEngineHandle {
        engine: rekindle_voice::VoiceEngine::new(rekindle_voice::VoiceConfig::default())
            .expect("an engine without devices"),
        session_state: transport.session_state(),
        media: transport.media(),
        still_joined: transport.still_joined(),
        transport: Arc::new(tokio::sync::Mutex::new(transport)),
        loops: None,
        monitor: None,
        mcu: None,
        egress: None,
        channel_id: CHANNEL.to_string(),
        community_id: Some(COMMUNITY.to_string()),
        muted_flag: Arc::default(),
        deafened_flag: Arc::default(),
        media_liveness: Arc::default(),
    };
    let transport = Arc::clone(&handle.transport);
    *state.voice_engine.lock() = Some(handle);
    transport
}

#[tokio::test]
async fn our_channel_is_named_until_our_leave_begins() {
    let state = Arc::new(AppState::default());
    let presence = DesktopSessionPresence::new(Arc::clone(&state));
    let transport = in_voice(&state);

    assert_eq!(
        presence.active_voice_channel(COMMUNITY),
        Some(CHANNEL.to_string())
    );
    assert_eq!(
        presence.active_voice_channel("other"),
        None,
        "only its own community"
    );

    transport.lock().await.begin_leave();
    assert!(
        state.voice_engine.lock().is_some(),
        "the session is not torn down yet"
    );
    assert_eq!(
        presence.active_voice_channel(COMMUNITY),
        None,
        "a beat written once our leave began says we left"
    );
}
