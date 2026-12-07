//! The audit chain under real traffic. Each end chains every packet it
//! sends and receives and checks the other's checkpoints; a divergence or
//! an unfillable gap ends the session. These carry traffic, then wait for
//! the chains to be compared past it in both directions
//! (`chains_compared`), and require the session to be alive after.

use std::time::Duration;

use super::harness::*;

/// The bound on a session that never gets to compare its chains: several
/// heartbeat intervals (1 s in tests) on a machine however loaded.
const COMPARED_WITHIN: Duration = Duration::from_secs(15);

#[tokio::test]
async fn a_session_survives_its_checkpoints_across_sustained_requests() {
    let f = connected_pair().await;
    for i in 0..50u16 {
        f.send_request(&i.to_le_bytes(), TEST_TIMEOUT).await.unwrap_or_else(|error| panic!("request {i}: {error}"));
    }
    chains_compared(&f, COMPARED_WITHIN).await;

    assert!(!f.phase().is_terminal(), "no chain divergence ended the session");
    f.send_request(b"after", TEST_TIMEOUT).await.expect("the session still carries requests");
    assert_eq!(f.router.requests.lock().len(), 51);
}

/// Both chains re-anchor at the first packet of the next key epoch, on both
/// ends alike: checkpoints taken after a rotation still agree.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_chains_agree_across_key_rotations() {
    let f = connected_pair().await;
    for round in 0..3u8 {
        for i in 0..50u8 {
            f.send_request(&[round, i], TEST_TIMEOUT).await.unwrap_or_else(|error| panic!("request {round}/{i}: {error}"));
        }
        f.rotate_keys().await.unwrap_or_else(|error| panic!("rotation {round}: {error}"));
    }
    for i in 0..50u8 {
        f.send_request(&[3, i], TEST_TIMEOUT).await.unwrap_or_else(|error| panic!("request 3/{i}: {error}"));
    }
    chains_compared(&f, COMPARED_WITHIN).await;

    assert!(!f.phase().is_terminal(), "no chain divergence ended the session");
    f.send_request(b"after", TEST_TIMEOUT).await.expect("the session still carries requests");
    assert_eq!(f.router.requests.lock().len(), 201);
}

#[tokio::test]
async fn unacknowledged_traffic_opens_no_gap() {
    let f = connected_pair().await;
    // Notifies are not awaited, so they are in flight together.
    for i in 0..499u16 {
        f.send_notify(&i.to_le_bytes()).await.unwrap_or_else(|error| panic!("notify {i}: {error}"));
    }
    f.send_request(&499u16.to_le_bytes(), TEST_TIMEOUT).await.expect("the request behind them is delivered");

    let notified: Vec<Vec<u8>> = f.router.notifications.lock().iter().map(|notify| notify.payload.to_vec()).collect();
    let expected: Vec<Vec<u8>> = (0..499u16).map(|i| i.to_le_bytes().to_vec()).collect();
    assert_eq!(notified, expected, "every notify, once, in order");
    assert!(!f.phase().is_terminal());
}

/// A task other than the Control lane ends the session, and the
/// application is told that task's reason: the listener asks the dialler
/// to replay sequences it never sent, which the dialler's audit chains
/// cannot do and cannot go on without.
#[tokio::test]
async fn a_session_ended_by_its_audit_chains_is_closed_for_their_reason() {
    use rekindle_transport_ipc::v4::audit::gap::Gap;
    use rekindle_transport_ipc::v4::codec::audit::gap::{self, AuditGapPayload};
    use rekindle_transport_ipc::v4::io::read_task::SessionOutcome;
    use rekindle_transport_ipc::v4::wire::failure::FailureCode;
    use rekindle_transport_ipc::v4::wire::frame_kind::AuditKind;
    use rekindle_transport_ipc::v4::wire::outbound::{OutboundFrame, Payload};

    let f = connected_pair().await;
    // The listener's handle on the connection exists once it has answered.
    f.send_request(b"ready", TEST_TIMEOUT).await.expect("the session answers");
    assert!(f.close_reason().is_none(), "a live session has no reason to have ended");

    let unfillable = AuditGapPayload { link: [0; 32], gap: Gap::new(1_000_000, 1_000_003).expect("a gap of four sequences") };
    f.outbound_tx()
        .send(OutboundFrame::Audit { kind: AuditKind::Gap, payload: Payload::write(|buf| gap::encode(&unfillable, buf)) })
        .expect("the listener's connection is live");

    let outcome = tokio::time::timeout(TEST_TIMEOUT, f.closed()).await.expect("the session ends");
    assert!(
        matches!(outcome, SessionOutcome::HandlerFatal { code: FailureCode::AuditGapUnfillable, .. }),
        "the chains' reason, not a lost connection: {outcome:?}",
    );
    assert!(f.phase().is_terminal());
}

/// The listener's chain of what the dialler sends is said to wait on a
/// packet the dialler did send. The dialler finds what the listener states
/// of the chain below it to be its own, answers with the packet's link
/// input (AUDIT_REPLAY), and both chains still agree after, the replay's
/// own packet included.
#[tokio::test]
async fn a_gap_naming_a_packet_this_end_sent_is_answered_and_the_chains_still_agree() {
    use rekindle_transport_ipc::v4::audit::gap::Gap;
    use rekindle_transport_ipc::v4::codec::audit::gap::{self, AuditGapPayload};
    use rekindle_transport_ipc::v4::wire::frame_kind::AuditKind;
    use rekindle_transport_ipc::v4::wire::outbound::{OutboundFrame, Payload};

    // No heartbeat within the test: a PING or a PONG tells the dialler how
    // far the listener has chained, and it lets go of the inputs below.
    let quiet = IpcFixtureConfig { heartbeat_interval_ms: 60_000, heartbeat_response_timeout_ms: 60_000, ..IpcFixtureConfig::for_test() };
    let f = connected_pair_with_config(quiet).await;
    f.send_request(b"ready", TEST_TIMEOUT).await.expect("the session answers");

    // Where the listener's chain stands, and then a packet of the
    // dialler's at or beyond it: the one the gap names is sent.
    let below = f.listener_inbound_chain();
    f.send_request(b"named by the gap", TEST_TIMEOUT).await.expect("the session answers");

    let before = f.counters.snapshot();
    let asked = AuditGapPayload { link: below.link, gap: Gap::new(below.next_seq, below.next_seq).expect("one sequence") };
    let listener = f.outbound_tx();
    listener
        .send(OutboundFrame::Audit { kind: AuditKind::Gap, payload: Payload::write(|buf| gap::encode(&asked, buf)) })
        .expect("the listener's connection is live");
    counted(&f.counters, "the dialler compares what the gap states of the chain below it", COMPARED_WITHIN, |now| {
        now.audit_checkpoints_verified > before.audit_checkpoints_verified
    })
    .await;

    // The dialler's chain now holds the replay it sent: asked to state
    // it, what it states is what the listener holds.
    let answered = f.counters.snapshot();
    listener.send(OutboundFrame::audit_query()).expect("the listener's connection is live");
    counted(&f.counters, "the dialler states its chain", COMPARED_WITHIN, |now| {
        now.audit_checkpoints_sent > answered.audit_checkpoints_sent
    })
    .await;
    counted(&f.counters, "the listener finds it to be its own", COMPARED_WITHIN, |now| {
        now.audit_checkpoints_verified > answered.audit_checkpoints_verified
    })
    .await;

    assert!(f.close_reason().is_none(), "no gap went unfilled and no chain diverged: {:?}", f.close_reason());
    f.send_request(b"after", TEST_TIMEOUT).await.expect("the session still carries requests");
}

/// A checkpoint asked for is sent at once and compared like any other.
#[tokio::test]
async fn a_checkpoint_asked_for_is_sent_and_compared() {
    use rekindle_transport_ipc::v4::wire::outbound::OutboundFrame;

    let f = connected_pair().await;
    f.send_request(b"traffic", TEST_TIMEOUT).await.expect("the session answers");

    let before = f.counters.snapshot();
    f.send_raw_outbound(OutboundFrame::audit_query()).await.expect("the client's connection is live");
    counted(&f.counters, "a checkpoint sent in answer", COMPARED_WITHIN, |now| {
        now.audit_checkpoints_sent > before.audit_checkpoints_sent
    })
    .await;
    counted(&f.counters, "a checkpoint compared after it was asked for", COMPARED_WITHIN, |now| {
        now.audit_checkpoints_verified > before.audit_checkpoints_verified
    })
    .await;
    assert!(!f.phase().is_terminal());
}

#[tokio::test]
async fn a_bulk_transfers_chunks_are_chained_and_the_session_survives() {
    let f = connected_pair().await;
    let data = payload(4 * 1024 * 1024);
    f.send_bulk(0, &data, Duration::from_secs(30)).await.expect("the transfer is acknowledged");
    chains_compared(&f, COMPARED_WITHIN).await;

    assert!(!f.phase().is_terminal(), "the chunks' links agree on both ends");
    f.send_request(b"after", TEST_TIMEOUT).await.expect("the session still carries requests");
}
