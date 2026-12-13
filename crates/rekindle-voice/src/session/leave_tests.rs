//! Nothing of ours announces a join after our leave (defect 100).
//!
//! A quit's `announce_leave` ended the channel session, which changed our
//! presence; the presence reconcile that change triggers re-sent our
//! `VoiceJoin` after the `VoiceLeave` (and a join arriving then got our
//! ack), so peers re-added us and kept us listed. The leave now begins
//! under the transport's lock and every announcer checks it there while it
//! enqueues.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use rekindle_codec::community::envelope::{CommunityEnvelope, ControlPayload, MediaSessionKey};
use rekindle_lifecycle::SessionScope;
use rekindle_secrets::media_sender_key::keyring::ChannelSenderKeys;
use rekindle_types::lamport::LamportError;

use super::rejoin_tests::{Joiner, NoQueuedKeys, CHANNEL, COMMUNITY};
use crate::signaling::deps::{CommunityVoiceEvent, StageChannelInfo, VoiceSignalingDeps};
use crate::signaling::roster_reconcile::{reconcile_from_presence, PresencePeerView};
use crate::signaling::MediaKeyOutbox;
use crate::transport::VoiceTransport;
use rekindle_types::still_wanted::StillWanted;

/// A peer not on our roster whose presence row claims our channel.
const ALICE: &str = "aa";

/// The signaling side of the same participant: its sends go to the
/// joiner's mesh log, in the order they are enqueued.
struct Signaling {
    joiner: Arc<Joiner>,
    scope: Arc<SessionScope>,
    /// Our leave begins while a peer's join is being answered: after our
    /// ack, before our roster (at the capabilities re-advertise between).
    leave_mid_reply: AtomicBool,
}

impl Signaling {
    fn new(joiner: &Arc<Joiner>) -> Arc<Self> {
        Arc::new(Self {
            joiner: Arc::clone(joiner),
            scope: SessionScope::new("signaling", Arc::new(|_| {})),
            leave_mid_reply: AtomicBool::new(false),
        })
    }

    fn deps(self: &Arc<Self>) -> Arc<dyn VoiceSignalingDeps> {
        Arc::clone(self) as Arc<dyn VoiceSignalingDeps>
    }

    /// Let the join handling this participant spawned run to its end.
    async fn settle(&self) {
        while !self.scope.is_empty() {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }
}

#[async_trait]
impl VoiceSignalingDeps for Signaling {
    fn my_pseudonym(&self, _: &str) -> Option<String> {
        Some("ff".into())
    }
    fn our_media_route_blob(&self) -> Option<Vec<u8>> {
        Some(vec![1, 2, 3])
    }
    fn stage_channel_info(&self, _: &str, _: &str) -> Option<StageChannelInfo> {
        None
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
        Some(self.joiner.session.current())
    }
    fn voice_engine_channel_id(&self) -> Option<String> {
        Some(CHANNEL.into())
    }
    fn voice_engine_bound_to(&self, community_id: &str, channel_id: &str) -> bool {
        community_id == COMMUNITY && channel_id == CHANNEL
    }
    fn set_voice_engine_muted(&self, _: bool) {}
    fn set_voice_engine_deafened(&self, _: bool) {}
    fn media_live_peers(&self) -> HashSet<String> {
        HashSet::new()
    }
    fn channel_sender_keys(&self, community_id: &str, channel_id: &str) -> Arc<ChannelSenderKeys> {
        self.joiner.keys.keys(community_id, channel_id)
    }
    fn sign_media_session_key(&self, _: &str, _: &str, _: &[u8]) -> Option<Vec<u8>> {
        Some(vec![7; 64])
    }
    fn sign_sealed_media_key(
        &self,
        _: &str,
        _: &str,
        _: &str,
        _: u64,
        _: &[u8],
    ) -> Option<Vec<u8>> {
        Some(vec![7; 64])
    }
    async fn call_peer(&self, _: &[u8], _: &CommunityEnvelope) -> Option<CommunityEnvelope> {
        None
    }
    fn media_key_outbox(&self) -> Arc<dyn MediaKeyOutbox> {
        Arc::new(NoQueuedKeys)
    }
    fn send_to_mesh(&self, _: &str, envelope: &CommunityEnvelope) {
        self.joiner.mesh.lock().push(envelope.clone());
    }
    fn send_to_mesh_while(&self, _: &str, envelope: &CommunityEnvelope, still: StillWanted) {
        self.joiner.mesh.lock().push(envelope.clone());
        self.joiner.still.lock().push(still);
    }
    fn advertise_media_capabilities(&self, _: &str, _: &str) {
        if self.leave_mid_reply.load(Ordering::SeqCst) {
            (self.joiner.session.current().try_lock())
                .expect("the reply holds no lock here")
                .begin_leave();
        }
    }
    fn send_to_channel(&self, _: &str, _: &str, envelope: &CommunityEnvelope, still: StillWanted) {
        self.joiner.mesh.lock().push(envelope.clone());
        self.joiner.still.lock().push(still);
    }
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
        member.to_owned()
    }
    fn emit_event(&self, _: CommunityVoiceEvent) {}
    fn scope(&self) -> Arc<SessionScope> {
        Arc::clone(&self.scope)
    }
}

/// Alice's row: fresh, claiming our channel, so the reconcile introduces
/// us to her with a `VoiceJoin`.
fn alice_in_our_channel() -> Vec<PresencePeerView> {
    vec![PresencePeerView {
        pseudonym_hex: ALICE.into(),
        voice_channel_id: Some(CHANNEL.into()),
        fresh: true,
    }]
}

fn kind(envelope: &CommunityEnvelope) -> &'static str {
    match envelope.as_control() {
        Some(ControlPayload::VoiceJoin { .. }) => "join",
        Some(ControlPayload::VoiceJoinAck { .. }) => "ack",
        Some(ControlPayload::VoiceJoinConfirmed { .. }) => "confirmed",
        Some(ControlPayload::VoiceLeave { .. }) => "leave",
        Some(ControlPayload::VoiceRoster { .. }) => "roster",
        _ => "other",
    }
}

/// What we enqueued, in order.
fn sent(joiner: &Joiner) -> Vec<&'static str> {
    joiner.mesh.lock().iter().map(kind).collect()
}

/// Our leave was enqueued, and nothing that announces us came after it.
fn assert_leave_is_last(joiner: &Joiner) {
    let sent = sent(joiner);
    let leave = sent
        .iter()
        .position(|k| *k == "leave")
        .unwrap_or_else(|| panic!("no leave enqueued: {sent:?}"));
    assert!(
        !sent[leave..]
            .iter()
            .any(|k| matches!(*k, "join" | "ack" | "confirmed" | "roster")),
        "a join or ack was enqueued after our leave: {sent:?}"
    );
}

#[tokio::test]
async fn the_reconcile_after_our_leave_re_sends_no_join() {
    let joiner = Arc::new(Joiner::default());
    let signaling = Signaling::new(&joiner);

    reconcile_from_presence(&signaling.deps(), COMMUNITY, alice_in_our_channel()).await;
    assert_eq!(sent(&joiner), ["join"], "before the leave it re-sends");

    crate::session::announce_leave(&joiner).await;
    reconcile_from_presence(&signaling.deps(), COMMUNITY, alice_in_our_channel()).await;

    assert_eq!(sent(&joiner), ["join", "leave"]);
}

#[tokio::test]
async fn a_join_arriving_after_our_leave_gets_no_ack() {
    let joiner = Arc::new(Joiner::default());
    let signaling = Signaling::new(&joiner);
    let join = |route: u8| ControlPayload::VoiceJoin {
        channel_id: CHANNEL.into(),
        route_blob: vec![route],
        display_name: None,
        session_key: MediaSessionKey {
            key: vec![0; 32],
            signature: vec![0; 64],
        },
    };

    crate::signaling::handle_voice_signaling(
        signaling.deps(),
        COMMUNITY,
        &"bb".repeat(32),
        join(4),
    )
    .await;
    signaling.settle().await;
    assert!(sent(&joiner).contains(&"ack"), "before the leave it acks");

    crate::session::announce_leave(&joiner).await;
    crate::signaling::handle_voice_signaling(
        signaling.deps(),
        COMMUNITY,
        &"cc".repeat(32),
        join(5),
    )
    .await;
    signaling.settle().await;

    assert_leave_is_last(&joiner);
}

#[tokio::test]
async fn a_route_refresh_after_our_leave_re_announces_nothing() {
    let joiner = Arc::new(Joiner::default());
    crate::session::announce_leave(&joiner).await;
    crate::session::reannounce_voice_route(&joiner).await;
    assert_eq!(sent(&joiner), ["leave"]);
}

/// Reconciles racing the leave on other threads: whichever takes the
/// transport's lock first, none enqueues a join after the leave.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn racing_reconciles_never_enqueue_after_our_leave() {
    for _ in 0..50 {
        let joiner = Arc::new(Joiner::default());
        let signaling = Signaling::new(&joiner);
        let reconciles: Vec<_> = (0..8)
            .map(|_| {
                let deps = signaling.deps();
                tokio::spawn(async move {
                    reconcile_from_presence(&deps, COMMUNITY, alice_in_our_channel()).await;
                })
            })
            .collect();
        crate::session::announce_leave(&joiner).await;
        for reconcile in reconciles {
            reconcile.await.expect("reconcile ran");
        }
        assert_leave_is_last(&joiner);
    }
}

/// A mesh send that never returns is cut at the bound; the direct copy
/// went, and nothing is retried.
#[tokio::test(start_paused = true)]
async fn a_hung_mesh_send_is_cut_at_the_bound() {
    let joiner = Arc::new(Joiner::default());
    joiner.mesh_hangs.store(true, Ordering::SeqCst);

    let started = tokio::time::Instant::now();
    crate::session::announce_leave(&joiner).await;

    assert_eq!(
        started.elapsed(),
        rekindle_types::config::VOICE_LEAVE_HANDOFF
    );
    let steps = joiner.steps.lock().clone();
    assert!(steps.contains(&"leave sent to the roster"), "{steps:?}");
    assert!(!steps.contains(&"leave sent to the mesh"), "{steps:?}");
    assert_eq!(sent(&joiner), ["leave"], "one attempt, no retry");
}

/// A join from `route`'s peer.
fn join_from(route: u8) -> ControlPayload {
    ControlPayload::VoiceJoin {
        channel_id: CHANNEL.into(),
        route_blob: vec![route],
        display_name: None,
        session_key: MediaSessionKey {
            key: vec![0; 32],
            signature: vec![0; 64],
        },
    }
}

/// The rosters we enqueued, as their participants' keys.
fn rosters(joiner: &Joiner) -> Vec<Vec<String>> {
    (joiner.mesh.lock().iter())
        .filter_map(|envelope| match envelope.as_control() {
            Some(ControlPayload::VoiceRoster { participants, .. }) => Some(
                (participants.iter())
                    .map(|p| p.pseudonym_key.clone())
                    .collect(),
            ),
            _ => None,
        })
        .collect()
}

/// Uninterrupted, the answer to a join ends with a roster that names us.
#[tokio::test]
async fn a_join_answered_whole_gets_a_roster_naming_us() {
    let joiner = Arc::new(Joiner::default());
    let signaling = Signaling::new(&joiner);
    crate::signaling::handle_voice_signaling(
        signaling.deps(),
        COMMUNITY,
        &"bb".repeat(32),
        join_from(4),
    )
    .await;
    signaling.settle().await;

    let rosters = rosters(&joiner);
    assert_eq!(rosters.len(), 1, "{:?}", sent(&joiner));
    assert!(rosters[0].contains(&"ff".to_string()), "{rosters:?}");
}

/// Our leave begins after we acked a peer's join and before our roster
/// went out: no roster is enqueued, so none names us after the leave.
#[tokio::test]
async fn a_leave_during_a_join_reply_sends_no_roster_naming_us() {
    let joiner = Arc::new(Joiner::default());
    let signaling = Signaling::new(&joiner);
    signaling.leave_mid_reply.store(true, Ordering::SeqCst);
    crate::signaling::handle_voice_signaling(
        signaling.deps(),
        COMMUNITY,
        &"bb".repeat(32),
        join_from(4),
    )
    .await;
    signaling.settle().await;

    assert!(sent(&joiner).contains(&"ack"), "acked before the leave");
    assert_eq!(rosters(&joiner), Vec::<Vec<String>>::new());
}

/// A leave that began while our session was starting: the join the start
/// would announce is not enqueued after it. Uninterrupted, it is.
#[tokio::test]
async fn a_session_started_under_our_leave_announces_no_join() {
    let control = Arc::new(Joiner::default());
    super::local_controls::announce_join(
        &control,
        &control.session.current(),
        COMMUNITY,
        CHANNEL,
        vec![1, 2, 3],
    )
    .await;
    assert_eq!(sent(&control), ["join"]);

    let joiner = Arc::new(Joiner::default());
    let transport = joiner.session.current();
    crate::session::announce_leave(&joiner).await;
    super::local_controls::announce_join(&joiner, &transport, COMMUNITY, CHANNEL, vec![1, 2, 3])
        .await;
    assert_eq!(sent(&joiner), ["leave"]);
}

/// The channel session's cleanup runs beside the leave's sends: a cleanup
/// that never finishes does not hold the leave back (the session end's own
/// wait bounds it).
#[tokio::test(start_paused = true)]
async fn a_hung_cleanup_does_not_hold_the_leave_back() {
    let joiner = Arc::new(Joiner::default());
    joiner.cleanup_hangs.store(true, Ordering::SeqCst);

    let leaving = Arc::clone(&joiner);
    let leave = tokio::spawn(async move { crate::session::announce_leave(&leaving).await });
    tokio::time::sleep(std::time::Duration::from_millis(10)).await;

    let steps = joiner.steps.lock().clone();
    assert!(steps.contains(&"session ended"), "{steps:?}");
    assert!(steps.contains(&"leave sent to the roster"), "{steps:?}");
    assert!(steps.contains(&"leave sent to the mesh"), "{steps:?}");
    assert_eq!(sent(&joiner), ["leave"]);
    assert!(!leave.is_finished(), "the cleanup is still running");
    leave.abort();
}

/// The Leave button's mesh copy is the ordinary send, which holds it for
/// the next presence drain when no peer is connected, never the awaited
/// one a quit uses (which drops it with no peer): the session is not
/// closing, so the copy may wait for a peer.
#[tokio::test]
async fn the_leave_buttons_mesh_copy_is_the_ordinary_queued_send() {
    let joiner = Arc::new(Joiner::default());
    crate::session::leave_voice(&joiner).await.expect("leaves");

    let steps = joiner.steps.lock().clone();
    assert!(steps.contains(&"leave sent to the roster"), "{steps:?}");
    assert!(
        !steps.contains(&"leave sent to the mesh"),
        "the button's mesh copy went by the awaited send: {steps:?}"
    );
    assert_eq!(sent(&joiner), ["leave"], "queued by the ordinary send");
}

/// Every join-like send of ours carries a predicate its fan-out reads at
/// each hand-off; it holds until our leave begins, and not after, so a
/// join enqueued before the leave whose fan-out is still re-resolving a
/// route is not handed off after it (the gossip side's own tests drive the
/// fan-out). The join at start, the route refresh's join, the reconcile's
/// join, the ack, the confirmation and the roster.
#[tokio::test]
async fn every_join_like_send_stops_being_wanted_when_our_leave_begins() {
    let joiner = Arc::new(Joiner::default());
    let signaling = Signaling::new(&joiner);
    super::local_controls::announce_join(
        &joiner,
        &joiner.session.current(),
        COMMUNITY,
        CHANNEL,
        vec![1, 2, 3],
    )
    .await;
    crate::session::reannounce_voice_route(&joiner).await;
    assert_eq!(
        sent(&joiner),
        ["join", "join"],
        "the start's and the refresh's"
    );
    reconcile_from_presence(&signaling.deps(), COMMUNITY, alice_in_our_channel()).await;
    crate::signaling::handle_voice_signaling(
        signaling.deps(),
        COMMUNITY,
        &"bb".repeat(32),
        join_from(4),
    )
    .await;
    signaling.settle().await;

    let sent = sent(&joiner);
    for kind in ["join", "ack", "confirmed", "roster"] {
        assert!(sent.contains(&kind), "no {kind} sent: {sent:?}");
    }
    let still: Vec<StillWanted> = joiner.still.lock().clone();
    assert_eq!(still.len(), sent.len(), "every one of {sent:?} carries one");
    assert!(
        still.iter().all(|wanted| wanted()),
        "wanted before the leave"
    );

    crate::session::announce_leave(&joiner).await;
    assert!(
        still.iter().all(|wanted| !wanted()),
        "none is wanted once our leave began"
    );
}
