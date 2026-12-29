//! Phase 14.o — local-user voice control entry points.
//!
//! Tauri commands (`commands::voice::*`) wrap these. Each entry point
//! flips one piece of voice engine state via `VoiceSessionDeps` and
//! (where relevant) emits the matching `VoiceSessionEvent` for UI
//! reflection.

use std::sync::Arc;

use rekindle_codec::community::envelope::{CommunityEnvelope, ControlPayload};

use crate::error::VoiceError;
use crate::session_deps::{DepsHandle, VoiceSessionDeps, VoiceShutdownOpts};
use crate::session_event::VoiceSessionEvent;

/// Local user clicked Mute. Flips the engine's muted flag + emits
/// `UserMuted` so other frontends mirror the state. Infallible —
/// missing engine is a no-op.
pub fn set_local_mute<D: VoiceSessionDeps + ?Sized>(deps: &Arc<D>, muted: bool) {
    deps.set_voice_engine_muted(muted);
    let public_key = deps.owner_key().unwrap_or_default();
    deps.emit_voice_event(VoiceSessionEvent::UserMuted {
        peer_pubkey: public_key,
        muted,
    });
}

/// Local user clicked Deafen. No emit — the deafen state is local-only
/// (peers don't need to know if we can hear them).
pub fn set_local_deafen<D: VoiceSessionDeps + ?Sized>(deps: &Arc<D>, deafened: bool) {
    deps.set_voice_engine_deafened(deafened);
}

/// Our signed session key for the channel, announced in our `VoiceJoin`
/// (plan C7.29).
fn our_session_key<D: VoiceSessionDeps + ?Sized>(
    deps: &D,
    community_id: &str,
    channel_id: &str,
) -> rekindle_codec::community::envelope::MediaSessionKey {
    crate::signaling::media_keys::announced_session_key(
        &deps.channel_sender_keys(community_id, channel_id),
        |key| deps.sign_media_session_key(community_id, channel_id, key),
    )
}

/// User clicked Join on a voice channel. Brings up the voice session
/// then (for community channels) broadcasts VoiceJoin so other
/// participants add us as a peer + records analytics. Wraps
/// `start_session` plus the community-only gossip + DB side effects.
pub async fn join_voice_channel<D: VoiceSessionDeps + ?Sized>(
    deps: &Arc<D>,
    channel_id: &str,
    community_id: Option<&str>,
) -> Result<(), VoiceError> {
    // A community join advertises our media route; without one no peer
    // could send us media, so the join fails before a session starts.
    let route_blob = match community_id {
        Some(_) => Some(
            deps.our_media_route_blob()
                .ok_or(VoiceError::MediaRouteUnavailable)?,
        ),
        None => None,
    };
    let transport =
        crate::session::start::start_session_with_transport(deps, channel_id, community_id).await?;

    if let (Some(cid), Some(route_blob)) = (community_id, route_blob) {
        announce_join(deps, &transport, cid, channel_id, route_blob).await;
    }
    Ok(())
}

/// Announce our join of a community voice channel whose session just
/// started on `transport`: analytics and the `VoiceJoin`, under that
/// transport's lock and checked against a leave that began while the
/// session was starting, so no join of ours is enqueued after our leave
/// (defect 100).
pub(super) async fn announce_join<D: VoiceSessionDeps + ?Sized>(
    deps: &Arc<D>,
    transport: &tokio::sync::Mutex<crate::transport::VoiceTransport>,
    community_id: &str,
    channel_id: &str,
    route_blob: Vec<u8>,
) {
    let session = transport.lock().await;
    if session.is_leaving() {
        tracing::debug!("voice join not announced: we are leaving the channel");
        return;
    }
    deps.log_voice_membership(community_id, channel_id, true);
    let envelope = CommunityEnvelope::control(ControlPayload::VoiceJoin {
        channel_id: channel_id.to_string(),
        route_blob,
        display_name: deps.my_display_name(),
        session_key: our_session_key(&**deps, community_id, channel_id),
    });
    deps.send_community_envelope_while(community_id, &envelope, session.still_joined());
    drop(session);
}

/// Re-broadcast VoiceJoin carrying the CURRENT route blob. The route
/// refresh path calls this after installing a new private route:
/// peers' voice rosters hold the blob we advertised at join time
/// (authoritative for voice — see `VoiceTransport::peer_entries`), so
/// without a re-announce every directed send to us starts failing once
/// the replaced route's grace cycle expires. Architecture §9 — the
/// refresh step includes presence re-announcement. Receivers treat a
/// repeat VoiceJoin as a roster upsert (`voice_join_apply` →
/// `add_peer`), and the gossip dedup key for Control payloads is a
/// full content hash, so the new-blob envelope is never dropped as a
/// duplicate. No-op when not in a community voice channel, and once our
/// leave of the session began (`VoiceTransport::begin_leave`, defect 100).
pub async fn reannounce_voice_route<D: VoiceSessionDeps + ?Sized>(deps: &Arc<D>) {
    let (channel_id, community_id) = deps.active_channel_info();
    let Some(cid) = community_id else {
        return;
    };
    let Some(route_blob) = deps.our_media_route_blob() else {
        tracing::warn!(
            community = %cid,
            channel = %channel_id,
            "voice route re-announce skipped: no media route",
        );
        return;
    };
    let envelope = CommunityEnvelope::control(ControlPayload::VoiceJoin {
        channel_id: channel_id.clone(),
        route_blob,
        display_name: deps.my_display_name(),
        session_key: our_session_key(&**deps, &cid, &channel_id),
    });
    let Some(transport) = deps.current_shared_transport() else {
        return;
    };
    // Enqueued under the transport's lock, checked against our leave there.
    let session = transport.lock().await;
    if session.is_leaving() {
        tracing::debug!("voice route re-announce skipped: we are leaving the channel");
        return;
    }
    deps.send_community_envelope_while(&cid, &envelope, session.still_joined());
    drop(session);
    tracing::info!(
        community = %cid,
        channel = %channel_id,
        "re-announced voice route after route refresh",
    );
}

/// Begin our leave of the community voice channel we are in, and build
/// its `VoiceLeave`: under one hold of the transport's lock our leave
/// begins (`VoiceTransport::begin_leave`), so every join, ack, roster or
/// media key this session would announce is refused from then on, the
/// presence reconcile the session's end triggers among them. Our
/// community and channel with the envelope; `None` outside a community
/// voice channel.
async fn prepare_channel_leave<D: VoiceSessionDeps + ?Sized>(
    deps: &Arc<D>,
) -> Option<(String, String, CommunityEnvelope)> {
    let (channel_id, community_id) = deps.active_channel_info();
    let cid = community_id?;
    let transport = deps.current_shared_transport();
    let mut guard = match &transport {
        Some(transport) => Some(transport.lock().await),
        None => None,
    };
    if let Some(session) = guard.as_mut() {
        session.begin_leave();
    }
    let envelope = CommunityEnvelope::control(ControlPayload::VoiceLeave {
        channel_id: channel_id.clone(),
    });
    drop(guard);
    Some((cid, channel_id, envelope))
}

/// Tell the channel we are leaving at the end of a session (quit, logout):
/// `VoiceLeave` to every rostered peer and to the community mesh for
/// members not on the call, both at once and awaited until handed to
/// Veilid, so a peer that quits leaves the roster at once instead of at
/// its beat's expiry (plan C7.27, defect 100). No-op outside a community
/// voice channel. Both copies are awaited, never spawned on the session's
/// scope, which a quit closes next.
///
/// Our leave begins first ([`prepare_channel_leave`]): no join, ack or
/// roster of ours is enqueued after it, and one enqueued before is not
/// handed off after it (its fan-out reads `VoiceTransport::still_joined`
/// at each hand-off). Two limits remain: a hand-off whose check passed and
/// is inside Veilid when the leave begins can still arrive after the leave,
/// and peers relay our mesh `VoiceJoin` (TTL > 0), so a relayed copy can
/// reach a peer after it; neither is a hand-off of ours. How a receiver
/// orders such a late join is defect 82, open and separate.
///
/// The channel session's cleanup (its keys and its queued key deliveries,
/// plans C7.20, C7.29) runs beside the sends, not before them, so a slow
/// cleanup never holds the leave back. The sends alone are bounded by
/// [`rekindle_types::config::VOICE_LEAVE_HANDOFF`], from when they start:
/// taking the transport's lock comes before it. Past it the sends are cut
/// and logged, and no retry is scheduled (a route re-resolved inside the
/// window may still be tried there). The whole leave runs inside the
/// session end's own wait (`LEAVE_ON_END_WAIT` in the desktop shell),
/// which bounds the cleanup too.
///
/// No media key of the session reaches a peer after its leave: a key is
/// refused at its queue and at its dispatch once the leave began
/// (`attempt_media_key`). One limit stays, as before this change: an
/// attempt that passed its dispatch check before the leave began and is
/// still awaiting its call can be delivered after the leave.
pub async fn announce_leave<D: VoiceSessionDeps + ?Sized>(deps: &Arc<D>) {
    let Some((cid, channel_id, envelope)) = prepare_channel_leave(deps).await else {
        return;
    };
    deps.log_voice_membership(&cid, &channel_id, false);
    let sends = tokio::time::timeout(rekindle_types::config::VOICE_LEAVE_HANDOFF, async {
        tokio::join!(
            deps.send_channel_envelope_now(&cid, &channel_id, &envelope),
            deps.send_community_envelope_now(&cid, &envelope),
        )
    });
    let ((), handed) = tokio::join!(deps.end_channel_session(&cid, &channel_id), sends);
    match handed {
        Ok((0, 0)) => tracing::info!("voice leave handed off to no peer"),
        Ok((direct, mesh)) => tracing::info!(direct, mesh, "voice leave handed off"),
        Err(_) => tracing::info!("voice leave cut before its hand-off finished"),
    }
}

/// User clicked Leave. Our leave begins ([`prepare_channel_leave`]); the
/// `VoiceLeave` goes to every rostered peer, awaited without a time cut
/// (the session is not closing), and to the mesh through the ordinary
/// send, which waits for the next presence drain when no peer is
/// connected yet; the channel session's cleanup runs beside it. Then the
/// voice session is torn down and `UserLeft` emitted.
pub async fn leave_voice<D: VoiceSessionDeps + ?Sized>(deps: &Arc<D>) -> Result<(), VoiceError> {
    let public_key = deps.owner_key().unwrap_or_default();
    if let Some((cid, channel_id, envelope)) = prepare_channel_leave(deps).await {
        deps.log_voice_membership(&cid, &channel_id, false);
        let sends = async {
            let direct = deps
                .send_channel_envelope_now(&cid, &channel_id, &envelope)
                .await;
            deps.send_community_envelope(&cid, &envelope);
            direct
        };
        let ((), direct) = tokio::join!(deps.end_channel_session(&cid, &channel_id), sends);
        tracing::info!(direct, "voice leave sent");
    }

    crate::session::shutdown_voice(deps, &VoiceShutdownOpts::FULL).await;

    deps.emit_voice_event(VoiceSessionEvent::UserLeft {
        peer_pubkey: public_key,
    });
    Ok(())
}

/// Hot-swap audio devices mid-call. No-op when no voice session is
/// active (settings persist in the Tauri store separately, handled
/// by the command facade). When active: shutdown loops (KEEP_ENGINE),
/// stop devices, swap the engine's device config, restart loops.
/// ~100 ms audio interruption.
pub async fn change_audio_devices<D: VoiceSessionDeps + ?Sized>(
    deps: &Arc<D>,
    input: Option<String>,
    output: Option<String>,
) -> Result<(), VoiceError> {
    if !deps.voice_engine_present() {
        return Ok(()); // No active call — settings take effect next join.
    }
    tracing::info!(?input, ?output, "hot-swapping audio devices mid-call");
    // Plan C7.24 — open the concrete devices the choice resolves to (the
    // system default for "default"), so the device monitor compares like
    // with like.
    let prefs = crate::AudioPrefs {
        input_device: input,
        output_device: output,
        ..deps.audio_prefs()
    };
    let targets = crate::session::device_monitor::AudioTargets::select(&prefs)?;
    targets.announce_missing(deps);
    crate::session::shutdown_voice(deps, &VoiceShutdownOpts::KEEP_ENGINE).await;
    deps.stop_audio_devices();
    deps.set_voice_engine_devices(Some(targets.input.id), Some(targets.output.id));
    deps.set_voice_engine_input_channels(prefs.input_channels);
    crate::session::restart_loops(deps)
        .inspect_err(|e| crate::session::device_monitor::report_reopen_failure(deps, e))?;
    Ok(())
}

/// Switch voice mode between mesh and MCU. Stops any existing MCU
/// loop, flips the transport mode, and (if we're the new host)
/// starts the MCU mixing loop on the shared transport.
pub async fn set_voice_mode(
    deps: &DepsHandle,
    mode: &str,
    host_pseudonym: Option<String>,
) -> Result<(), VoiceError> {
    crate::session::stop_mcu_loop(deps).await;

    if let Some(transport) = deps.current_shared_transport() {
        let mode_enum = if mode == "mcu" {
            crate::VoiceMode::Mcu {
                host_pseudonym: host_pseudonym.clone().unwrap_or_default(),
            }
        } else {
            crate::VoiceMode::Mesh
        };
        transport.lock().await.set_mode(mode_enum);
    }

    if mode == "mcu" {
        if let Some(ref host) = host_pseudonym {
            let my_pseudonym = deps.owner_key().unwrap_or_default();
            if *host == my_pseudonym {
                crate::session::start_mcu_loop(deps)?;
            }
        }
    }

    Ok(())
}
