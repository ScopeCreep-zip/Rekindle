//! Voice join handshake: leg 1 (VoiceJoin), the transport-apply task, and
//! leg 3's "confirmed" send. §10.5 rotation-on-membership-change and
//! §10.6 channel-scoped transport absorption live here.

use std::sync::Arc;

use rekindle_codec::community::envelope::{CommunityEnvelope, ControlPayload};
use rekindle_types::subscription_events::JoinHandshake;

use crate::signaling::deps::{CommunityVoiceEvent, VoiceSignalingDeps};
use crate::signaling::stage::reconcile_stage_transport;
use crate::transport::VoiceTransport;

use super::mcu::maybe_switch_to_mcu;
use super::roster::{named_roster, roster_entries};

pub(in crate::signaling) fn handle_voice_join(
    deps: &Arc<dyn VoiceSignalingDeps>,
    community_id: &str,
    sender_pseudonym: &str,
    channel_id: String,
    route_blob: Vec<u8>,
) {
    // §10.5 rotation moved into `voice_join_apply`, gated on the
    // roster ACTUALLY changing: VoiceJoin re-announces (every route
    // refresh re-broadcasts one) used to fire a rotation per envelope
    // — generations climbed with zero membership changes and the two
    // peers' independent rotations collided into same-generation
    // different-key split-brain (field: gen 10→16 in one session with
    // one peer). A re-announce is a route upsert, not a membership
    // change.

    // §10.6 channel scoping — only a transport bound to this exact
    // (community, channel) may absorb the joiner. A join announced
    // for any other channel (or while we're not in voice at all) is
    // pure UI signaling: adding the peer would pollute our roster and
    // leak our channel's media to members of a different channel.
    let display_name = deps.member_shown_name(community_id, sender_pseudonym);
    let transport = if deps.voice_engine_bound_to(community_id, &channel_id) {
        deps.transport_handle()
    } else {
        None
    };
    deps.emit_event(CommunityVoiceEvent::VoiceJoin {
        community_id: community_id.to_string(),
        channel_id: channel_id.clone(),
        pseudonym_key: sender_pseudonym.to_string(),
        route_blob: route_blob.clone(),
        display_name,
    });
    let Some(transport) = transport else {
        return;
    };

    let deps_task = Arc::clone(deps);
    let cid = community_id.to_string();
    let join = JoinApply {
        sender_key: sender_pseudonym.to_string(),
        blob: route_blob,
        my_pk: deps.my_pseudonym(community_id).unwrap_or_default(),
    };
    deps.scope().spawn_or_drop("voice join apply", async move {
        voice_join_apply(&deps_task, &cid, &channel_id, transport, join).await;
    });
}

/// The joiner's identity as carried by their VoiceJoin, plus our own
/// pseudonym — bundled so `voice_join_apply` stays under the argument
/// budget.
struct JoinApply {
    sender_key: String,
    blob: Vec<u8>,
    my_pk: String,
}

async fn voice_join_apply(
    deps: &Arc<dyn VoiceSignalingDeps>,
    community_id: &str,
    channel_id: &str,
    transport: Arc<tokio::sync::Mutex<VoiceTransport>>,
    join: JoinApply,
) {
    let JoinApply {
        sender_key,
        blob,
        my_pk,
    } = join;
    let is_stage = deps
        .stage_channel_info(community_id, channel_id)
        .is_some_and(|s| s.is_stage);

    let (newly_added, members) = {
        let mut t = transport.lock().await;
        let newly = t.add_peer(&sender_key, &blob);
        (newly, t.peer_keys())
    };
    let joiner_name = deps.member_shown_name(community_id, &sender_key);
    if newly_added {
        deps.emit_event(CommunityVoiceEvent::VoiceRosterChanged {
            community_id: community_id.to_string(),
            channel_id: channel_id.to_string(),
            pseudonym_key: sender_key.clone(),
            present: true,
            display_name: joiner_name.clone(),
            roster: named_roster(&**deps, community_id, members),
        });
        // Plan C7.20 — a genuine membership change (this peer was not on
        // the roster) gets it our media key, ratcheted past what it
        // must not read (plan C7.29). A re-announce is a route upsert and
        // shares nothing; a peer missing our key asks for it.
        crate::signaling::media_keys::on_peer_added(
            deps,
            community_id,
            channel_id,
            &transport,
            &sender_key,
        )
        .await;
    }

    // Handshake leg 2 — "seen": directed ack carrying OUR identity +
    // route so the joiner can add us from the ack alone (SimpleX
    // x.grp.mem.intro pattern: the introduction carries the member).
    // Without a media route there is nothing to introduce us by; the ack
    // goes out when the route is back and re-announced.
    // Enqueued under the transport's lock, checked against our leave there
    // (`VoiceTransport::begin_leave`, defect 100): once we are leaving, a
    // peer's join gets no ack of ours.
    let session = transport.lock().await;
    if session.is_leaving() {
        return;
    }
    if let Some(route_blob) = deps.our_media_route_blob() {
        let ack = CommunityEnvelope::control(ControlPayload::VoiceJoinAck {
            channel_id: channel_id.to_string(),
            joiner_pseudonym: sender_key.clone(),
            display_name: deps.my_display_name(),
            route_blob,
            session_key: crate::signaling::media_keys::our_session_key(
                &**deps,
                community_id,
                channel_id,
            ),
        });
        deps.send_to_channel(community_id, channel_id, &ack, session.still_joined());
    } else {
        tracing::warn!(community = %community_id, channel = %channel_id, "voice join ack not sent: no media route");
    }
    drop(session);

    // Mutual-join race: if WE are still unseen (joined moments ago and
    // nobody acked yet), this peer's VoiceJoin is itself evidence the
    // channel sees us — count it as our leg 2 and complete our leg 3.
    if advance_handshake(
        &**deps,
        community_id,
        channel_id,
        &transport,
        JoinHandshake::Seen,
        Some((sender_key, joiner_name)),
    )
    .await
    {
        send_confirmed_if_first(&**deps, community_id, channel_id, &transport).await;
    }

    // §10.6 — the joiner needs our MediaCapabilities and missed any
    // advertisement we made before they arrived. Directed re-advertise
    // to the roster (which now includes them); receivers dedup the
    // identical envelope, so peers that already hold our caps drop it.
    deps.advertise_media_capabilities(community_id, channel_id);

    if is_stage {
        reconcile_stage_transport(&**deps, community_id, channel_id, &transport, &my_pk).await;
        return;
    }

    maybe_switch_to_mcu(&**deps, community_id, channel_id, &transport, &my_pk).await;

    // Built and enqueued under the transport's lock, checked against our
    // leave there: a roster naming us never follows our leave.
    let session = transport.lock().await;
    if session.is_leaving() {
        return;
    }
    let participants = roster_entries(&**deps, community_id, channel_id, &my_pk, &session);
    if !participants.is_empty() {
        let envelope = CommunityEnvelope::control(ControlPayload::VoiceRoster {
            channel_id: channel_id.to_string(),
            participants,
        });
        deps.send_to_mesh_while(community_id, &envelope, session.still_joined());
    }
    drop(session);
}

/// Handshake leg 3, joiner side: send VoiceJoinConfirmed exactly once
/// (the transport's state machine gates re-entry) and surface the
/// "connected" state to the frontend. Receivers force a video keyframe
/// (RFC 5104 FIR — a new member needs a full intra to start decoding).
pub(in crate::signaling) async fn send_confirmed_if_first(
    deps: &dyn VoiceSignalingDeps,
    community_id: &str,
    channel_id: &str,
    transport: &Arc<tokio::sync::Mutex<VoiceTransport>>,
) {
    if advance_handshake(
        deps,
        community_id,
        channel_id,
        transport,
        JoinHandshake::Connected,
        None,
    )
    .await
    {
        tracing::info!(
            community = %community_id,
            channel = %channel_id,
            "voice join handshake complete (confirmed sent)",
        );
    }
}

/// Apply and publish one handshake leg on the same lock as LocalJoined.
/// Our confirmation is not sent once our leave began.
pub(super) async fn advance_handshake(
    deps: &dyn VoiceSignalingDeps,
    community_id: &str,
    channel_id: &str,
    transport: &tokio::sync::Mutex<VoiceTransport>,
    stage: JoinHandshake,
    peer: Option<(String, String)>,
) -> bool {
    // Held across the leg, so a confirmation is never enqueued after our
    // leave began (`VoiceTransport::begin_leave`, defect 100).
    let held = transport.lock().await;
    if stage == JoinHandshake::Connected && held.is_leaving() {
        return false;
    }
    let session = held.session_state();
    session.advance_handshake(stage, |media_ready| {
        if stage == JoinHandshake::Connected {
            let confirmed = CommunityEnvelope::control(ControlPayload::VoiceJoinConfirmed {
                channel_id: channel_id.to_string(),
            });
            deps.send_to_channel(community_id, channel_id, &confirmed, held.still_joined());
        }
        let (peer, display_name) = peer.unzip();
        deps.emit_event(CommunityVoiceEvent::VoiceJoinHandshake {
            community_id: community_id.to_string(),
            channel_id: channel_id.to_string(),
            state: stage,
            media_ready,
            peer,
            display_name,
        });
    })
}
