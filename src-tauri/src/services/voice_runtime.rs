//! Desktop voice operations pending the S6 port.

use crate::state::SharedState;

/// Persist the input-channel choice for input `device` (plan C7.24b). The
/// channels must exist on the connected device; an empty choice clears the
/// entry, so the device averages all its channels again.
pub async fn persist_input_channels(
    state: &SharedState,
    device: &str,
    mut channels: Vec<u16>,
) -> Result<(), String> {
    let available = rekindle_voice::device::voice_devices(rekindle_voice::AudioIo::DEVICES)
        .input_devices
        .into_iter()
        .find_map(|d| (d.id == device).then_some(d.channels))
        .ok_or_else(|| format!("input device \"{device}\" is not connected"))?;
    channels.sort_unstable();
    channels.dedup();
    if let Some(bad) = channels.iter().find(|&&c| c >= available) {
        return Err(format!(
            "input channel {} is not on \"{device}\" ({available} channels)",
            bad + 1
        ));
    }
    let device = device.to_string();
    crate::services::preferences::update(state, |prefs| {
        if channels.is_empty() {
            prefs.input_channels.remove(&device);
        } else {
            prefs.input_channels.insert(device, channels);
        }
    })
    .await
}

pub fn build_voice_signaling_deps(
    state: &SharedState,
) -> Result<std::sync::Arc<dyn rekindle_voice::signaling::VoiceSignalingDeps>, String> {
    state.db.current()?;
    state
        .host
        .current()
        .map(|host| host.voice_signaling_deps())
        .ok_or_else(|| rekindle_types::audio::VoiceFailure::SignInRequired.notice())
}

/// The refusal of a server mute with no voice channel named.
pub const MUTE_NEEDS_VOICE: &str = "Mute is for members in a voice channel.";
/// The refusal of a server deafen with no voice channel named.
pub const DEAFEN_NEEDS_VOICE: &str = "Deafen is for members in a voice channel.";

/// The voice channel a server mute or deafen acts in, or the typed
/// `refusal` when the caller named none: never a silent no-op.
pub fn voice_channel_or(channel_id: Option<String>, refusal: &str) -> Result<String, String> {
    channel_id.ok_or_else(|| refusal.to_owned())
}

pub fn server_mute_member_inner(
    community_id: &str,
    channel_id: Option<String>,
    target_pseudonym: &str,
    muted: bool,
    state: &SharedState,
) -> Result<(), String> {
    let channel_id = voice_channel_or(channel_id, MUTE_NEEDS_VOICE)?;
    crate::commands::community::require_permission(
        state,
        community_id,
        rekindle_types::permissions::MUTE_MEMBERS,
    )?;
    let deps = build_voice_signaling_deps(state)?;
    rekindle_voice::signaling::server_mute_member(
        &deps,
        community_id,
        &channel_id,
        target_pseudonym,
        muted,
    );
    Ok(())
}

#[cfg(test)]
#[path = "voice_runtime_tests.rs"]
mod tests;
