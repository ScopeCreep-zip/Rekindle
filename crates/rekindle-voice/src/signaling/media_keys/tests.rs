//! Media-key distribution (plans C7.20, C7.22) between mock participants
//! that seal and open with the real HPKE construction and answer calls
//! the way a host does: a `VoiceMediaKey` is installed and acknowledged, a
//! `VoiceMediaKeyRequest` starts deliveries.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Weak};
use std::time::Instant;

use async_trait::async_trait;
use ed25519_dalek::{Signer, SigningKey};
use parking_lot::Mutex;
use rekindle_codec::community::envelope::{CommunityEnvelope, ControlPayload, MediaSessionKey};
use rekindle_secrets::media_sender_key::keyring::{
    generation, ChannelSenderKeyStore, ChannelSenderKeys, SignedSessionKey,
};
use rekindle_secrets::sframe;
use rekindle_types::lamport::LamportError;
use zeroize::Zeroizing;

use super::*;
use crate::signaling::deps::{CommunityVoiceEvent, StageChannelInfo, VoiceSignalingDeps};
use crate::signaling::media_key_outbox::{attempt_media_key, MediaKeyAttempt, MediaKeyOutbox};
use crate::transport::VoiceTransport;
use rekindle_types::still_wanted::StillWanted;

const COMMUNITY: &str = "c";
const CHANNEL: &str = "ch";

/// Routes to participants, as the network would deliver an `app_call`.
type Net = Arc<Mutex<HashMap<Vec<u8>, Weak<Peer>>>>;

/// One participant: its pseudonym key, roster, keyring and calls made.
struct Peer {
    signing: SigningKey,
    route: Vec<u8>,
    net: Net,
    is_stage: bool,
    transport: Arc<tokio::sync::Mutex<VoiceTransport>>,
    keys: ChannelSenderKeyStore,
    /// Every key call made, as `(recipient, key_index)`.
    calls: Mutex<Vec<(String, u64)>>,
    /// Calls to fail before the network starts delivering.
    drop_calls: AtomicUsize,
    scope: Arc<rekindle_lifecycle::SessionScope>,
    outbox: Arc<Outbox>,
    shown_names: Mutex<HashMap<String, String>>,
    events: Mutex<Vec<CommunityVoiceEvent>>,
    mesh: Mutex<Vec<CommunityEnvelope>>,
}

/// The host's `media_key` rows, as `(session, client_id, sealed)`.
#[derive(Default)]
struct Outbox {
    rows: Mutex<Vec<(String, String, Vec<u8>)>>,
}

#[async_trait]
impl MediaKeyOutbox for Outbox {
    async fn queue(&self, session: &str, _: &str, id: &str, sealed: Vec<u8>) -> Result<(), String> {
        let mut rows = self.rows.lock();
        if rows.iter().any(|(_, queued, _)| queued == id) {
            return Err("already queued".into());
        }
        rows.push((session.into(), id.into(), sealed));
        Ok(())
    }
    async fn discard_session(&self, session: &str) -> Result<usize, String> {
        let mut rows = self.rows.lock();
        let before = rows.len();
        rows.retain(|(s, _, _)| s != session);
        Ok(before - rows.len())
    }
}

/// The outbox's passes before a test looks: enough for the retries any
/// test scripts, bounded for the ones whose calls never land.
const PASSES: usize = 8;

impl Peer {
    fn new(net: &Net, seed: u8, is_stage: bool) -> Arc<Self> {
        let peer = Arc::new(Self {
            signing: SigningKey::from_bytes(&[seed; 32]),
            route: vec![seed],
            net: Arc::clone(net),
            is_stage,
            transport: Arc::new(tokio::sync::Mutex::new(VoiceTransport::new(
                CHANNEL.to_string(),
            ))),
            keys: ChannelSenderKeyStore::default(),
            calls: Mutex::new(Vec::new()),
            drop_calls: AtomicUsize::new(0),
            scope: rekindle_lifecycle::SessionScope::new("test", Arc::new(|_| {})),
            outbox: Arc::default(),
            shown_names: Mutex::default(),
            events: Mutex::default(),
            mesh: Mutex::default(),
        });
        net.lock().insert(peer.route.clone(), Arc::downgrade(&peer));
        peer
    }

    fn id(&self) -> String {
        hex::encode(self.signing.verifying_key().to_bytes())
    }

    fn deps(self: &Arc<Self>) -> Arc<dyn VoiceSignalingDeps> {
        Arc::clone(self) as Arc<dyn VoiceSignalingDeps>
    }

    /// Add `peers` to our roster with the session keys their joins
    /// announce (plan C7.29).
    async fn roster(&self, peers: &[&Arc<Peer>]) {
        let mut t = self.transport.lock().await;
        for peer in peers {
            t.add_peer(&peer.id(), &peer.route);
            let announced = our_session_key(&***peer, COMMUNITY, CHANNEL);
            let signed = SignedSessionKey {
                key: announced.key,
                signature: announced.signature,
            };
            assert!(self
                .sender_keys()
                .learn_session_key(COMMUNITY, CHANNEL, &peer.id(), &signed));
        }
    }

    fn sender_keys(&self) -> Arc<ChannelSenderKeys> {
        self.keys.keys(COMMUNITY, CHANNEL)
    }

    /// Our key at `index` as `peer` holds it, if it does.
    fn held_by(&self, peer: &Peer, index: u64) -> Option<[u8; 32]> {
        peer.sender_keys()
            .secret_at(&self.id(), index)
            .ok()
            .map(|s| *s)
    }

    fn take_calls(&self) -> Vec<(String, u64)> {
        std::mem::take(&mut *self.calls.lock())
    }

    /// Let every task this participant started run to its end, including
    /// deliveries those tasks start (the scope stays open meanwhile, as a
    /// login scope does).
    async fn settle(self: &Arc<Self>) {
        while !self.scope.is_empty() {
            tokio::time::sleep(std::time::Duration::from_millis(1)).await;
        }
        for _ in 0..PASSES {
            if !self.pass().await {
                return;
            }
        }
    }

    /// One outbox pass over the queued keys: a row settles when its key is
    /// acknowledged or superseded. Whether any row still waits.
    async fn pass(self: &Arc<Self>) -> bool {
        let rows = self.outbox.rows.lock().clone();
        for (_, id, sealed) in rows {
            if attempt_media_key(&self.deps(), &sealed).await != MediaKeyAttempt::Unacknowledged {
                self.outbox
                    .rows
                    .lock()
                    .retain(|(_, queued, _)| *queued != id);
            }
        }
        !self.outbox.rows.lock().is_empty()
    }

    fn queued(&self) -> usize {
        self.outbox.rows.lock().len()
    }
}

#[async_trait]
impl VoiceSignalingDeps for Peer {
    fn my_pseudonym(&self, _: &str) -> Option<String> {
        Some(self.id())
    }
    fn our_media_route_blob(&self) -> Option<Vec<u8>> {
        Some(self.route.clone())
    }
    fn stage_channel_info(&self, _: &str, _: &str) -> Option<StageChannelInfo> {
        Some(StageChannelInfo {
            is_stage: self.is_stage,
            speakers: Vec::new(),
            moderator: None,
        })
    }
    fn update_stage_channel(&self, _: &str, _: &str, _: Option<String>, _: Vec<String>, _: String) {
    }
    fn online_voice_members(&self, _: &str) -> Vec<(String, Vec<u8>)> {
        Vec::new()
    }
    fn decode_channel_id(&self, _: &str) -> Option<[u8; 16]> {
        None
    }
    fn my_permissions(&self, _: &str, _: Option<[u8; 16]>) -> u64 {
        0
    }
    fn sender_has_perm(&self, _: &str, _: &str, _: u64) -> bool {
        false
    }
    fn transport_handle(&self) -> Option<Arc<tokio::sync::Mutex<VoiceTransport>>> {
        Some(Arc::clone(&self.transport))
    }
    fn voice_engine_channel_id(&self) -> Option<String> {
        Some(CHANNEL.to_string())
    }
    fn voice_engine_bound_to(&self, community_id: &str, channel_id: &str) -> bool {
        community_id == COMMUNITY && channel_id == CHANNEL
    }
    fn set_voice_engine_muted(&self, _: bool) {}
    fn set_voice_engine_deafened(&self, _: bool) {}
    fn media_live_peers(&self) -> std::collections::HashSet<String> {
        std::collections::HashSet::new()
    }
    fn channel_sender_keys(&self, community_id: &str, channel_id: &str) -> Arc<ChannelSenderKeys> {
        self.keys.keys(community_id, channel_id)
    }
    fn sign_media_session_key(
        &self,
        community_id: &str,
        channel_id: &str,
        session_key: &[u8],
    ) -> Option<Vec<u8>> {
        let message = session::session_key_message(community_id, channel_id, session_key);
        Some(self.signing.sign(&message).to_bytes().to_vec())
    }
    fn sign_sealed_media_key(
        &self,
        _: &str,
        channel_id: &str,
        recipient: &str,
        key_index: u64,
        sealed: &[u8],
    ) -> Option<Vec<u8>> {
        let message = session::sealed_key_message(channel_id, recipient, key_index, sealed);
        Some(self.signing.sign(&message).to_bytes().to_vec())
    }
    async fn call_peer(
        &self,
        route_blob: &[u8],
        envelope: &CommunityEnvelope,
    ) -> Option<CommunityEnvelope> {
        let payload = envelope.as_control()?;
        if let ControlPayload::VoiceMediaKey {
            recipient,
            key_index,
            ..
        } = payload
        {
            self.calls.lock().push((recipient.clone(), *key_index));
        }
        if self
            .drop_calls
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            .is_ok()
        {
            return None;
        }
        let target = self.net.lock().get(route_blob)?.upgrade()?;
        match payload {
            ControlPayload::VoiceMediaKey { .. } => handle_voice_media_key(&target.deps(), payload)
                .await
                .map(CommunityEnvelope::control),
            ControlPayload::VoiceMediaKeyRequest { .. } => {
                handle_voice_media_key_request(&target.deps(), payload);
                None
            }
            _ => None,
        }
    }
    fn media_key_outbox(&self) -> Arc<dyn MediaKeyOutbox> {
        Arc::clone(&self.outbox) as Arc<dyn MediaKeyOutbox>
    }
    fn send_to_mesh(&self, _: &str, envelope: &CommunityEnvelope) {
        self.mesh.lock().push(envelope.clone());
    }
    fn send_to_mesh_while(&self, _: &str, envelope: &CommunityEnvelope, still: StillWanted) {
        if still() {
            self.mesh.lock().push(envelope.clone());
        }
    }
    fn advertise_media_capabilities(&self, _: &str, _: &str) {}
    fn send_to_channel(&self, _: &str, _: &str, _: &CommunityEnvelope, _: StillWanted) {}
    fn my_display_name(&self) -> Option<String> {
        None
    }
    async fn persist_hand_raise(&self, _: String, _: String, _: bool) {}
    fn next_lamport(&self, _: &str) -> Result<u64, LamportError> {
        Ok(1)
    }
    fn stage_speakers(&self, _: &str, _: &str) -> Vec<String> {
        Vec::new()
    }
    fn start_mcu_loop(&self) {}
    async fn stop_mcu_loop(&self) {}
    fn member_shown_name(&self, _: &str, member: &str) -> String {
        self.shown_names.lock()[member].clone()
    }
    fn emit_event(&self, event: CommunityVoiceEvent) {
        self.events.lock().push(event);
    }
    fn scope(&self) -> Arc<rekindle_lifecycle::SessionScope> {
        Arc::clone(&self.scope)
    }
}

fn net() -> Net {
    Arc::new(Mutex::new(HashMap::new()))
}

/// A joiner is called with our key ratcheted one step past what we sealed
/// before it joined, opens it and acknowledges; one call is enough, and
/// it cannot reach the step before (plan C7.29).
#[tokio::test]
async fn joiner_receives_and_acknowledges_the_ratcheted_key() {
    let net = net();
    let alice = Peer::new(&net, 1, false);
    let bob = Peer::new(&net, 2, false);
    alice.roster(&[&bob]).await;
    bob.roster(&[&alice]).await;
    let before = alice.sender_keys().send_key(Instant::now());

    on_peer_added(
        &alice.deps(),
        COMMUNITY,
        CHANNEL,
        &alice.transport,
        &bob.id(),
    )
    .await;
    alice.settle().await;

    let ours = alice.sender_keys().send_key(Instant::now());
    assert_eq!(ours.index, before.index + 1);
    assert_eq!(*ours.secret, *sframe::ratchet(&before.secret));
    assert_eq!(alice.take_calls(), vec![(bob.id(), ours.index)]);
    assert_eq!(alice.held_by(&bob, ours.index), Some(*ours.secret));
    assert_eq!(alice.held_by(&bob, before.index), None);
}

/// A departure rotates: everyone left is delivered a fresh key, the
/// departed one gets nothing, and its own keys are forgotten.
#[tokio::test]
async fn departure_rotates_to_the_rest() {
    let net = net();
    let alice = Peer::new(&net, 1, false);
    let bob = Peer::new(&net, 2, false);
    let carol = Peer::new(&net, 3, false);
    alice.roster(&[&carol]).await;
    carol.roster(&[&alice]).await;
    let before = alice.sender_keys().send_key(Instant::now());
    alice
        .sender_keys()
        .install(&bob.id(), 7, Zeroizing::new([9; 32]));

    on_peer_removed(
        &alice.deps(),
        COMMUNITY,
        CHANNEL,
        &alice.transport,
        &bob.id(),
        false,
        Departure::LeftChannel,
    )
    .await;
    alice.settle().await;

    let calls = alice.take_calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, carol.id());
    assert_ne!(calls[0].1, before.index);
    assert!(alice.held_by(&carol, calls[0].1).is_some());
    assert!(alice.sender_keys().secret_at(&bob.id(), 7).is_err());
}

/// A stage listener leaving on its own does not rotate the speakers'
/// keys; one kicked from the community does (plan C7.29 G4).
#[tokio::test]
async fn stage_departure_rotates_only_when_the_member_left_the_community() {
    let net = net();
    let alice = Peer::new(&net, 1, true);
    let bob = Peer::new(&net, 2, true);
    alice.roster(&[&bob]).await;
    bob.roster(&[&alice]).await;
    let deps = alice.deps();
    let remove = |departure| {
        on_peer_removed(
            &deps,
            COMMUNITY,
            CHANNEL,
            &alice.transport,
            "gone",
            true,
            departure,
        )
    };
    remove(Departure::LeftChannel).await;
    alice.settle().await;
    assert_eq!(alice.take_calls(), [] as [(std::string::String, u64); 0]);

    remove(Departure::LeftCommunity).await;
    alice.settle().await;
    assert_eq!(alice.take_calls().len(), 1, "a new generation to Bob");
}

/// A second leave while a rotation is pending is not dropped: the next
/// rotation starts when the pending one is applied, and goes to everyone
/// still on the roster then (plan C7.29 G3).
#[tokio::test(start_paused = true)]
async fn a_leave_during_a_pending_rotation_rotates_again_after_it() {
    let net = net();
    let alice = Peer::new(&net, 1, false);
    let carol = Peer::new(&net, 3, false);
    alice.roster(&[&carol]).await;
    carol.roster(&[&alice]).await;
    for gone in ["bob", "dave"] {
        on_peer_removed(
            &alice.deps(),
            COMMUNITY,
            CHANNEL,
            &alice.transport,
            gone,
            false,
            Departure::LeftChannel,
        )
        .await;
    }
    alice.settle().await;
    let calls = alice.take_calls();
    assert_eq!(
        calls.len(),
        2,
        "one rotation now, its follow-up after the delay"
    );
    assert_eq!(generation(calls[1].1), generation(calls[0].1) + 1);
    assert!(alice.held_by(&carol, calls[1].1).is_some());
}

fn key_payload(sender: &Peer, recipient: &str, index: u64, sealed: Vec<u8>) -> ControlPayload {
    let signature = sender
        .sign_sealed_media_key(COMMUNITY, CHANNEL, recipient, index, &sealed)
        .unwrap();
    ControlPayload::VoiceMediaKey {
        community_id: COMMUNITY.into(),
        channel_id: CHANNEL.into(),
        sender: sender.id(),
        recipient: recipient.into(),
        key_index: index,
        sealed,
        signature,
    }
}

fn request(requester: &Peer, sender: &str) -> ControlPayload {
    ControlPayload::VoiceMediaKeyRequest {
        community_id: COMMUNITY.into(),
        channel_id: CHANNEL.into(),
        requester: requester.id(),
        sender: sender.into(),
        key_index: 0,
    }
}

/// A request is answered only for a requester on our roster, and only
/// when it asks for our key, with nothing older than its admission.
#[tokio::test]
async fn key_requests_are_answered_only_for_the_roster() {
    let net = net();
    let alice = Peer::new(&net, 1, false);
    let bob = Peer::new(&net, 2, false);
    let mallory = Peer::new(&net, 4, false);
    alice.roster(&[&bob]).await;
    bob.roster(&[&alice]).await;
    on_peer_added(
        &alice.deps(),
        COMMUNITY,
        CHANNEL,
        &alice.transport,
        &bob.id(),
    )
    .await;
    alice.settle().await;
    alice.take_calls();

    handle_voice_media_key_request(&alice.deps(), &request(&mallory, &alice.id()));
    handle_voice_media_key_request(&alice.deps(), &request(&bob, &alice.id()));
    handle_voice_media_key_request(&alice.deps(), &request(&bob, &mallory.id()));
    alice.settle().await;

    let calls = alice.take_calls();
    assert_ne!(calls, [] as [(std::string::String, u64); 0]);
    assert!(calls.iter().all(|(recipient, _)| *recipient == bob.id()));
    let ours = alice.sender_keys().send_key(Instant::now());
    assert_eq!(alice.held_by(&bob, ours.index), Some(*ours.secret));
}

/// A member who leaves the community is dropped from the call we share
/// and our key rotates past it, even though media liveness would keep it
/// on the roster through presence reconcile.
#[tokio::test]
async fn community_departure_drops_the_member_and_rotates() {
    let net = net();
    let alice = Peer::new(&net, 1, false);
    let bob = Peer::new(&net, 2, false);
    let carol = Peer::new(&net, 3, false);
    alice.roster(&[&bob, &carol]).await;
    bob.roster(&[&alice]).await;
    carol.roster(&[&alice]).await;
    let before = alice.sender_keys().send_key(Instant::now());

    alice
        .shown_names
        .lock()
        .extend([(bob.id(), "Bob".into()), (carol.id(), "Carol".into())]);
    crate::signaling::member_departed(&alice.deps(), COMMUNITY, &bob.id());
    alice.settle().await;

    assert_eq!(alice.transport.lock().await.peer_keys(), vec![carol.id()]);
    let calls = alice.take_calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, carol.id());
    assert_ne!(calls[0].1, before.index);
}

/// Hosts route on `is_voice_signaling`: the handshake legs must reach the
/// dispatcher. Media keys are not gossip and must not.
#[test]
fn hosts_route_the_handshake_and_not_the_keys() {
    let handshake = [
        ControlPayload::VoiceJoinAck {
            channel_id: CHANNEL.into(),
            joiner_pseudonym: "j".into(),
            display_name: None,
            route_blob: vec![1],
            session_key: MediaSessionKey::default(),
        },
        ControlPayload::VoiceJoinConfirmed {
            channel_id: CHANNEL.into(),
        },
    ];
    for payload in handshake {
        assert!(
            crate::signaling::is_voice_signaling(&payload),
            "{payload:?}"
        );
    }
    let net = net();
    let alice = Peer::new(&net, 1, false);
    for payload in [
        key_payload(&alice, "r", 1, vec![0; 80]),
        request(&alice, "s"),
    ] {
        assert!(
            !crate::signaling::is_voice_signaling(&payload),
            "{payload:?}"
        );
    }
}

mod join_snapshot;
mod leaving;
mod outbox;
mod roster_names;
mod sealing;
