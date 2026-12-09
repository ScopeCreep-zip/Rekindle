//! Phase 14.n — caller-side 1:1 call entry points.
//!
//! `start_dm_call` is the W13.3 fire-and-forget caller flow ported
//! from `src-tauri/commands/calls.rs::start_dm_call` (107 LoC) so
//! the Tauri command can collapse to ~10 LoC of adapter construction.

use std::collections::HashSet;

use rekindle_types::group_dm::{group_call_refused, GroupCallRoster};

use crate::error::CallError;
use crate::group::{generate_call_key, wrap_call_key};
use crate::group_state::{GroupCallState, GroupCallStatus};
use crate::signaling::deps::{named_participants, peer_shown_name, CallSignalingDeps};
use crate::signaling::event::CallSignalEvent;
use crate::signaling::group_handlers::check_members;
pub use crate::signaling::trace::{
    accept_dm_call, accept_group_call, decline_dm_call, decline_group_call, end_dm_call,
    end_group_call, start_dm_call, start_group_call,
};
use crate::state::{CallKind, CallState, CallStatus};
use crate::X25519StaticSecret;
use crate::{derive_call_key, fresh_keypair};
use rekindle_codec::capnp_codec::direct::{
    CallAccept, CallClosed, CallInvite, DirectBody, GroupCallMember, GroupCallOffer,
    GroupCallParticipantLeft,
};

/// Ring window (architecture §10.10) — 30 s for both caller-side
/// dialing and receiver-side incoming. `pub` because rekindle-transport
/// needs the same number; it previously kept its own copy.
pub const RING_DURATION_MS: u64 = 30_000;

/// W13.3 — start a 1:1 DM call. Inserts `CallState=Outgoing`, schedules
/// the 30 s dialing timeout, fires `CallInvite` via app_message, emits
/// `CallStarted` + `ConversationFocusRequested` so frontends seed the
/// outgoing-call UI. Returns `call_id` on success.
pub(super) async fn start_dm_call_untraced<D: CallSignalingDeps + ?Sized>(
    deps: &D,
    peer_public_key: &str,
    kind: CallKind,
) -> Result<String, CallError> {
    let display_name = peer_shown_name(deps, peer_public_key)?;
    let call_id = deps.fresh_call_id();
    let (my_secret, my_pub) = fresh_keypair();
    let initiator_pubkey = deps.owner_key()?;
    let expires_at_ms = rekindle_utils::timestamp_ms() + RING_DURATION_MS;

    // State BEFORE send so a fast peer ack finds the entry.
    deps.registry().insert(CallState {
        call_id: call_id.clone(),
        peer_pubkey: peer_public_key.to_string(),
        kind,
        status: CallStatus::Outgoing,
        expires_at_ms,
        my_x25519_secret: Some(my_secret),
        peer_x25519_pub: None,
        media_secret: None,
        media_sender: std::sync::Arc::new(rekindle_secrets::sframe::SframeSender::fresh()),
        // Filled from the peer's CallAccept.
        peer_video_decode_codecs: Vec::new(),
    });

    deps.spawn_dialing_call_timeout(
        call_id.clone(),
        peer_public_key.to_string(),
        kind,
        expires_at_ms,
    );

    let invite = DirectBody::CallInvite(CallInvite {
        call_id: call_id.clone(),
        offer_kind: kind.as_u8(),
        initiator_pubkey,
        initiator_x25519_pub: my_pub.to_vec(),
        expires_at_ms,
        video_decode_codecs: deps.local_video_decode_codecs(),
    });
    // Plan CE3 (30): durable until the callee answers or it expires.
    if let Err(e) = deps
        .commit_call_invite(peer_public_key, &call_id, invite, expires_at_ms)
        .await
    {
        deps.registry().remove(&call_id);
        return Err(CallError::Transport(format!(
            "call invite not committed: {e}"
        )));
    }

    deps.emit_event(CallSignalEvent::CallStarted {
        call_id: call_id.clone(),
        peer_public_key: peer_public_key.to_string(),
        peer_display_name: display_name.clone(),
        kind,
        expires_at_ms,
    });

    deps.emit_event(CallSignalEvent::ConversationFocusRequested {
        peer_public_key: peer_public_key.to_string(),
        peer_display_name: display_name,
        reason: "call-started".to_string(),
    });

    Ok(call_id)
}

/// W13.5 — receiver-side LOCAL accept. The user clicked "Accept"
/// on the incoming-call modal: derive call_key, start voice session,
/// fire `CallAccept` envelope, transition to Active, emit
/// `CallConnected` + `ConversationFocusRequested`. Distinct from
/// `handle_accept_received` (caller-side handler of the peer's
/// CallAccept reply).
pub(super) async fn accept_dm_call_untraced<D: CallSignalingDeps + ?Sized>(
    deps: &D,
    call_id: &str,
) -> Result<(), CallError> {
    let registry = deps.registry();

    // Validate + capture state under one lock.
    let (peer_pubkey, peer_x25519) = {
        let Some(call) = registry.get(call_id) else {
            return Err(CallError::CallNotFound(call_id.to_string()));
        };
        if !matches!(call.status, CallStatus::Incoming) {
            return Err(CallError::InvalidState(
                "call is not in Incoming state".into(),
            ));
        }
        let peer_x25519 = call
            .peer_x25519_pub
            .ok_or_else(|| CallError::MalformedPayload("invite missing peer x25519".into()))?;
        (call.peer_pubkey.clone(), peer_x25519)
    };

    let display_name = peer_shown_name(deps, &peer_pubkey)?;
    let (my_secret, my_pub) = fresh_keypair();
    let call_key = derive_call_key(&my_secret, &peer_x25519, call_id)?;

    // Persist the new state on the registry entry: my_secret + media
    // secret + status=Connecting. Read kind back out for the voice session
    // start + the final CallConnected emit.
    let kind = if let Some(mut call) = registry.get(call_id) {
        call.my_x25519_secret = Some(my_secret);
        call.media_secret = Some(zeroize::Zeroizing::new(call_key));
        call.status = CallStatus::Connecting;
        let kind = call.kind;
        registry.insert(call);
        kind
    } else {
        return Err(CallError::CallNotFound(call_id.to_string()));
    };

    // Start voice BEFORE sending the accept so we're ready for the
    // caller's first packets.
    if deps
        .start_voice_session(call_id, &peer_pubkey, kind)
        .await
        .is_err()
    {
        if let Some(call) = registry.remove(call_id) {
            publish_closed_ring(deps, &call);
        }
        deps.shutdown_voice_session(call_id).await;
        // Tell the caller we couldn't accept.
        let _ = deps
            .send_to_peer(
                &peer_pubkey,
                DirectBody::CallDecline(CallClosed {
                    call_id: call_id.to_string(),
                    reason: "voice session startup failed".into(),
                }),
            )
            .await;
        return Err(CallError::Session("voice session startup failed".into()));
    }

    deps.follow_accepted_call();

    // Voice up. Fire CallAccept (caller will derive matching key).
    let accept = DirectBody::CallAccept(CallAccept {
        call_id: call_id.to_string(),
        acceptor_x25519_pub: my_pub.to_vec(),
        video_decode_codecs: deps.local_video_decode_codecs(),
    });
    if let Err(e) = deps.send_to_peer(&peer_pubkey, accept).await {
        // We're locally in-call but the peer never got the accept.
        // Don't unwind — audio may still reach them via any other
        // path; caller will time out their dialing if not.
        tracing::warn!(call = %call_id, error = %e,
            "CallAccept send failed; caller may time out");
    }

    // Local UI transitions to Active.
    if let Some(mut call) = registry.get(call_id) {
        call.status = CallStatus::Active;
        registry.insert(call);
    }
    deps.spawn_consent_watch(call_id.to_string(), deps.now_ms());

    deps.emit_event(CallSignalEvent::CallConnected {
        call_id: call_id.to_string(),
        peer_public_key: peer_pubkey.clone(),
        peer_display_name: display_name.clone(),
        kind,
    });
    deps.present_active_call(call_id);
    deps.emit_event(CallSignalEvent::ConversationFocusRequested {
        peer_public_key: peer_pubkey,
        peer_display_name: display_name,
        reason: "call-accepted".to_string(),
    });

    Ok(())
}

/// W13.7 — receiver-side LOCAL decline. Drops the CallState entry
/// + fires `CallDecline` envelope. Fire-and-forget send (the peer's
/// state will GC via the dialing timeout if our envelope is lost).
pub(super) async fn decline_dm_call_untraced<D: CallSignalingDeps + ?Sized>(
    deps: &D,
    call_id: &str,
    reason: Option<String>,
) -> Result<(), CallError> {
    let call = deps
        .registry()
        .remove(call_id)
        .ok_or_else(|| CallError::CallNotFound(call_id.to_string()))?;
    if matches!(call.status, CallStatus::Incoming | CallStatus::Connecting) {
        publish_closed_ring(deps, &call);
    }
    let peer_pubkey = call.peer_pubkey.clone();
    drop(call);
    let _ = deps
        .send_to_peer(
            &peer_pubkey,
            DirectBody::CallDecline(CallClosed {
                call_id: call_id.to_string(),
                reason: reason.unwrap_or_default(),
            }),
        )
        .await;
    Ok(())
}

/// Publish local ring removal before shutdown or peer notification can wait.
fn publish_closed_ring(deps: &(impl CallSignalingDeps + ?Sized), call: &CallState) {
    deps.emit_event(CallSignalEvent::CallEnded {
        call_id: call.call_id.clone(),
        peer_public_key: call.peer_pubkey.clone(),
        reason: String::new(),
        voice_was_up: false,
    });
}

/// Hangup (or cancel-while-dialing), in any state (Outgoing / Incoming /
/// Connecting / Active). The local end comes first and never waits on the
/// network (plan CE1, decision 22 (d)): the call leaves the registry,
/// `CallEnded` retires the call window, voice stops; then `CallEnd` is
/// committed to the outbox, which delivers it once the peer is reachable
/// ([`crate::signaling::lifecycle`]).
pub(super) async fn end_dm_call_untraced<D: CallSignalingDeps + ?Sized>(
    deps: &D,
    call_id: &str,
    reason: Option<String>,
) -> Result<(), CallError> {
    let reason = reason.unwrap_or_default();
    crate::signaling::lifecycle::end_locally(deps, call_id, &reason)
        .await
        .map(drop)
        .ok_or_else(|| CallError::CallNotFound(call_id.to_string()))
}

// ── Group calls (W12.9 / W13.13) ─────────────────────────────────────

/// Start a group call. Generates a shared 32-byte `call_key`,
/// builds `GroupCallState=Outgoing`, fans out per-recipient
/// `GroupCallOffer` envelopes each carrying the call_key sealed via
/// X25519 + HKDF-SHA256 + AES-256-GCM (`rekindle_calls::group::wrap_call_key`).
/// Fire-and-forget sends; accepts/declines arrive asynchronously
/// via `handle_group_call_payload`.
///
/// A group-scoped start is refused first for the reason the group's view
/// serves as `callRefused` ([`group_call_refused`]), then when an invitee
/// is not on the roster.
///
/// # Errors
/// [`CallError::GroupCallRefused`], [`CallError::NotInGroup`], or the
/// identity or roster could not be read.
pub(super) async fn start_group_call_untraced<D: CallSignalingDeps + ?Sized>(
    deps: &D,
    participant_pubkeys: Vec<String>,
    kind: CallKind,
    group_id: Option<String>,
) -> Result<String, CallError> {
    let initiator_pubkey = deps.owner_key()?;
    let roster = if let Some(group) = group_id.as_deref() {
        let roster = deps.group_roster(group).await?;
        if let Some(reason) = group_call_refused(&roster, &initiator_pubkey) {
            return Err(CallError::GroupCallRefused(reason));
        }
        let GroupCallRoster::Held(members) = roster else {
            return Err(CallError::NotInGroup(format!("no group {group}")));
        };
        check_members(
            &members,
            group,
            participant_pubkeys.iter().map(String::as_str),
        )?;
        members
    } else {
        Vec::new()
    };
    let call_id = deps.fresh_call_id();
    let (my_secret, my_pub) = fresh_keypair();
    let expires_at_ms = rekindle_utils::timestamp_ms() + RING_DURATION_MS;
    let call_key = generate_call_key();

    let mut all_participants = vec![initiator_pubkey.clone()];
    for pk in &participant_pubkeys {
        if !all_participants.contains(pk) {
            all_participants.push(pk.clone());
        }
    }

    let participants = named_participants(deps, &all_participants, &initiator_pubkey, &roster)?;

    // Capture secret bytes for the per-invitee wrap before moving
    // `my_secret` into the registry entry.
    let secret_bytes = my_secret.to_bytes();
    deps.group_registry().insert(GroupCallState {
        call_id: call_id.clone(),
        initiator_pubkey: initiator_pubkey.clone(),
        kind: kind.as_u8(),
        participants: all_participants.clone(),
        accepted: HashSet::new(),
        our_x25519_secret: Some(my_secret),
        call_key: Some(call_key),
        status: GroupCallStatus::Outgoing,
        group_id: group_id.clone(),
    });
    deps.emit_event(CallSignalEvent::GroupCallStarted {
        call_id: call_id.clone(),
        participants,
        kind: kind.as_u8(),
        expires_at_ms,
        group_id: group_id.clone(),
    });

    for invitee in &participant_pubkeys {
        let Ok(invitee_ed_bytes) = hex::decode(invitee) else {
            tracing::warn!(peer = %invitee, "invalid Ed25519 pubkey hex; skipping");
            continue;
        };
        let Ok(invitee_ed_arr) = <[u8; 32]>::try_from(invitee_ed_bytes.as_slice()) else {
            tracing::warn!(peer = %invitee, "Ed25519 pubkey not 32 bytes; skipping");
            continue;
        };
        let invitee_x25519 =
            match rekindle_crypto::Identity::peer_ed25519_to_x25519(&invitee_ed_arr) {
                Ok(p) => p.to_bytes().to_vec(),
                Err(e) => {
                    tracing::warn!(peer = %invitee, error = %e,
                    "Ed25519→X25519 conversion failed");
                    continue;
                }
            };
        let secret = X25519StaticSecret::from(secret_bytes);
        let wrapped = match wrap_call_key(&secret, &invitee_x25519, &call_id, invitee, &call_key) {
            Ok(b) => b,
            Err(e) => {
                tracing::warn!(error = %e, peer = %invitee, "failed to wrap group call_key");
                continue;
            }
        };
        let offer = DirectBody::GroupCallOffer(GroupCallOffer {
            call_id: call_id.clone(),
            offer_kind: kind.as_u8(),
            initiator_pubkey: initiator_pubkey.clone(),
            initiator_x25519_pub: my_pub.to_vec(),
            participants: all_participants.clone(),
            wrapped_call_key: wrapped,
            expires_at_ms,
            group_id: group_id.clone(),
        });
        if let Err(e) = deps.send_to_peer(invitee, offer).await {
            tracing::info!(peer = %invitee, error = %e, "GroupCallOffer send failed");
        }
    }

    Ok(call_id)
}

/// W13.13 — receiver-side LOCAL accept of a group call. Transitions
/// Incoming → Active, fires `GroupCallAccept` to the initiator,
/// emits `GroupCallConnected`. Voice session setup is W14
/// follow-up — left to existing 1:1 voice flow until group-voice
/// topology lands.
pub(super) async fn accept_group_call_untraced<D: CallSignalingDeps + ?Sized>(
    deps: &D,
    call_id: &str,
) -> Result<(), CallError> {
    let registry = deps.group_registry();
    let snapshot = registry
        .snapshot(call_id)
        .ok_or_else(|| CallError::CallNotFound(call_id.to_string()))?;
    if snapshot.status != GroupCallStatus::Incoming {
        return Err(CallError::InvalidState(
            "group call is not in Incoming state".into(),
        ));
    }
    let our_ed_pubkey = deps.owner_key()?;
    registry.set_status(call_id, GroupCallStatus::Active);
    deps.emit_event(CallSignalEvent::GroupCallConnected {
        call_id: call_id.to_string(),
        group_id: snapshot.group_id,
    });
    let payload = DirectBody::GroupCallAccept(GroupCallMember {
        call_id: call_id.to_string(),
        pubkey: our_ed_pubkey,
    });
    if let Err(e) = deps.send_to_peer(&snapshot.initiator_pubkey, payload).await {
        tracing::warn!(call = %call_id, error = %e, "GroupCallAccept send failed");
    }
    Ok(())
}

/// W13.13 — receiver-side LOCAL decline of a group call. Drops the
/// GroupCallState entry + fires `GroupCallDecline` to the initiator.
pub(super) async fn decline_group_call_untraced<D: CallSignalingDeps + ?Sized>(
    deps: &D,
    call_id: &str,
    reason: Option<String>,
) -> Result<(), CallError> {
    let removed = deps
        .group_registry()
        .remove(call_id)
        .ok_or_else(|| CallError::CallNotFound(call_id.to_string()))?;
    let initiator = removed.initiator_pubkey.clone();
    if removed.status == GroupCallStatus::Incoming {
        deps.emit_event(CallSignalEvent::GroupCallEnded {
            call_id: call_id.to_string(),
            reason: String::new(),
        });
    }
    drop(removed);
    let _ = deps
        .send_to_peer(
            &initiator,
            DirectBody::GroupCallDecline(CallClosed {
                call_id: call_id.to_string(),
                reason: reason.unwrap_or_default(),
            }),
        )
        .await;
    Ok(())
}

/// Leave / end a group call: drop the GroupCallState entry, tell every
/// other member of the call (`GroupCallParticipantLeft` naming us) and emit
/// `GroupCallEnded` so the local UI dismisses the call (finding GV3).
///
/// Whom we tell follows what they hold: our own call (rings out or
/// connected) and a call we joined are known to every participant, so each
/// other participant learns we left, and an invitee still being rung for
/// our call clears its ring on the initiator's leave
/// (`group_handlers::handle_participant_left`). A call that only rings here
/// is known to its initiator alone.
pub(super) async fn end_group_call_untraced<D: CallSignalingDeps + ?Sized>(
    deps: &D,
    call_id: &str,
    reason: Option<String>,
) -> Result<(), CallError> {
    let removed = deps
        .group_registry()
        .remove(call_id)
        .ok_or_else(|| CallError::CallNotFound(call_id.to_string()))?;
    let reason = reason.unwrap_or_default();
    let own = deps.owner_key()?;
    let recipients: Vec<String> = if removed.status == GroupCallStatus::Incoming {
        vec![removed.initiator_pubkey.clone()]
    } else {
        removed
            .participants
            .iter()
            .filter(|p| **p != own)
            .cloned()
            .collect()
    };
    drop(removed);
    deps.emit_event(CallSignalEvent::GroupCallEnded {
        call_id: call_id.to_string(),
        reason: reason.clone(),
    });
    for peer in &recipients {
        let left = DirectBody::GroupCallParticipantLeft(GroupCallParticipantLeft {
            call_id: call_id.to_string(),
            participant_pubkey: own.clone(),
            reason: reason.clone(),
        });
        if let Err(e) = deps.send_to_peer(peer, left).await {
            tracing::info!(call = %call_id, peer = %peer, error = %e,
                "GroupCallParticipantLeft send failed");
        }
    }
    Ok(())
}

/// End every call when the session ends (quit or logout): each 1:1 call
/// through [`end_dm_call`], so the peer gets `CallEnd` instead of waiting
/// out its own timeout, and each group call through [`end_group_call`].
/// The registries are empty afterwards (plan C7.27).
pub async fn end_all_calls<D: CallSignalingDeps + ?Sized>(deps: &D, reason: &str) {
    let dm_ids: Vec<String> = deps
        .registry()
        .list_all()
        .into_iter()
        .map(|call| call.call_id.clone())
        .collect();
    for call_id in dm_ids {
        // A call that ended on its own meanwhile is simply gone.
        if let Err(e) = end_dm_call(deps, &call_id, Some(reason.to_string())).await {
            tracing::debug!(call = %call_id, error = %e, "end_all_calls: call already ended");
        }
    }
    for call_id in deps.group_registry().list_ids() {
        if let Err(e) = end_group_call(deps, &call_id, Some(reason.to_string())).await {
            tracing::debug!(call = %call_id, error = %e, "end_all_calls: group call already ended");
        }
    }
}
