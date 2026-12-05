//! Peer admission over a real socket: identity and credentials on every
//! delivery, refusals before the listener answers, per-user limits at
//! accept, per-peer quotas, the dialler's check of the listener's user, and
//! an accept loop no stalled dialler holds.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use rekindle_transport_ipc::v4::bulk::Class;
use rekindle_transport_ipc::v4::client::{ClientError, IpcClient};
use rekindle_transport_ipc::v4::crypto::noise::generate_keypair;
use rekindle_transport_ipc::v4::session::admission::{
    peer_id_of, AdmissionAudit, Classed, Decision, PeerAdmission, Quota, Refusal,
    Registry, SameUid,
};
use rekindle_transport_ipc::v4::session::handshake::ListenerUid;
use rekindle_transport_ipc::v4::wire::failure::FailureCode;
use rekindle_transport_ipc::v4::socket::PeerCredentials;
use rekindle_transport_ipc::v4::wire::clearance::Clearance;

use super::harness::*;

/// A server bound at `<tempdir>/<name>` under `admission` (the default
/// same-user admission when `None`), with its public key.
async fn server(
    dir: &Path,
    name: &str,
    config: IpcFixtureConfig,
    admission: Option<Arc<dyn PeerAdmission>>,
) -> (BoundServer, std::path::PathBuf, [u8; 32]) {
    let (bound, path, public, _) = audited_server(dir, name, config, admission).await;
    (bound, path, public)
}

/// [`server`], with the record of its admission decisions.
async fn audited_server(
    dir: &Path,
    name: &str,
    config: IpcFixtureConfig,
    admission: Option<Arc<dyn PeerAdmission>>,
) -> (BoundServer, std::path::PathBuf, [u8; 32], Arc<Recorded>) {
    init_tracing();
    let path = dir.join(name);
    let keypair = generate_keypair().unwrap();
    let public: [u8; 32] = keypair.public.clone().try_into().unwrap();
    let audit = Arc::new(Recorded::default());
    let server_config = config.to_server_config().with_audit(Arc::clone(&audit) as Arc<dyn AdmissionAudit>);
    let server_config = match admission {
        Some(admission) => server_config.with_admission(admission),
        None => server_config,
    };
    let bound = IpcFixture::bind_server(&path, keypair, server_config).await;
    (bound, path, public, audit)
}

/// Wait until `audit` records that `sessions` admitted sessions have
/// ended (`Decision::Ended`): what each held is released from then, and a
/// dialler refused for want of it is admitted.
async fn sessions_ended(audit: &Recorded, sessions: usize) {
    let ended = || audit.0.lock().iter().filter(|event| event.decision == Decision::Ended).count();
    eventually("the sessions' ends are recorded", || ended() >= sessions).await;
}

/// A refusal as the dialler sees it: the listener closed the stream without
/// answering, met as the end of the stream, or as a broken pipe or reset
/// when the close precedes the dialler's write.
#[track_caller]
fn assert_unanswered(result: Result<IpcClient, ClientError>) {
    match result {
        Err(ClientError::Handshake(e)) => assert!(
            matches!(
                e.code(),
                FailureCode::SubstrateEof | FailureCode::SubstrateBrokenPipe | FailureCode::SubstrateConnectionReset
            ),
            "{e:?}",
        ),
        other => panic!("expected an unanswered handshake, got {:?}", other.map(|_| ())),
    }
}

fn key_of(keypair: &snow::Keypair) -> [u8; 32] {
    keypair.public.clone().try_into().unwrap()
}

/// `peer` names this process, client and server sharing it: the same uid,
/// and the same pid where the platform reports a peer's pid.
fn assert_this_process(peer: PeerCredentials) {
    let own = PeerCredentials::local();
    assert_eq!(peer.uid, own.uid);
    if peer.pid.is_some() {
        assert_eq!(peer.pid, own.pid);
    }
}

#[tokio::test]
async fn a_registered_peers_requests_carry_its_principal_peer_id_and_credentials() {
    let dir = tempfile::tempdir().unwrap();
    let client_keys = generate_keypair().unwrap();
    let registry = Registry::new(None);
    registry.register("daemon-wm", key_of(&client_keys), Clearance::Internal, 0);
    let (server, path, public) =
        server(dir.path(), "registered.sock", IpcFixtureConfig::for_test(), Some(Arc::new(registry))).await;

    let client = connect(&path, &public, &client_keys).await.expect("registered key connects");
    client.send_request(b"who", TEST_TIMEOUT).await.expect("request delivered");

    let requests = server.router.requests.lock();
    assert_eq!(requests.len(), 1);
    let info = &requests[0].info;
    assert_eq!(info.principal.as_deref(), Some("daemon-wm"));
    assert_eq!(info.peer_id, peer_id_of(&client_keys.public));
    assert_this_process(info.peer_credentials);
    drop(requests);
    client.shutdown().await;
}

#[tokio::test]
async fn an_unregistered_key_is_refused_and_nothing_is_delivered() {
    let dir = tempfile::tempdir().unwrap();
    let (server, path, public) = server(
        dir.path(), "unregistered.sock", IpcFixtureConfig::for_test(),
        Some(Arc::new(Registry::new(None))),
    ).await;

    assert_unanswered(connect(&path, &public, &generate_keypair().unwrap()).await);
    assert!(server.router.state_changes.lock().is_empty());
    assert!(server.router.requests.lock().is_empty());
}

#[tokio::test]
async fn a_peer_over_its_quota_is_refused_until_its_session_ends() {
    let dir = tempfile::tempdir().unwrap();
    let quota = Quota::new(Arc::new(SameUid { clearance: Clearance::TopSecret }), 1);
    let (_server, path, public, audit) =
        audited_server(dir.path(), "quota.sock", IpcFixtureConfig::for_test(), Some(Arc::new(quota))).await;
    let client_keys = generate_keypair().unwrap();

    let first = connect(&path, &public, &client_keys).await.expect("first session admitted");
    // A second session of the same key is over the quota.
    assert_unanswered(connect(&path, &public, &client_keys).await);
    // Another key has its own quota.
    let other = connect(&path, &public, &generate_keypair().unwrap()).await.expect("other key admitted");

    // Its place is free once the listener has ended the session, which is
    // some time after the dialler's `shutdown` returns.
    first.shutdown().await;
    sessions_ended(&audit, 1).await;
    let again = connect(&path, &public, &client_keys).await.expect("admitted once the earlier session ended");
    again.shutdown().await;
    other.shutdown().await;
}

#[tokio::test]
async fn a_user_over_its_connection_limit_is_refused_at_accept() {
    let dir = tempfile::tempdir().unwrap();
    let config = IpcFixtureConfig { max_connections_per_uid: Some(1), ..IpcFixtureConfig::for_test() };
    let (_server, path, public, audit) = audited_server(dir.path(), "per-uid.sock", config, None).await;

    let first = connect(&path, &public, &generate_keypair().unwrap()).await.expect("first connection");
    // A second connection of the same user is over the limit, closed at
    // once rather than left waiting.
    assert_unanswered(
        tokio::time::timeout(Duration::from_secs(2), connect(&path, &public, &generate_keypair().unwrap()))
            .await
            .expect("closed at once"),
    );

    first.shutdown().await;
    sessions_ended(&audit, 1).await;
    let third = connect(&path, &public, &generate_keypair().unwrap()).await.expect("admitted once the first ended");
    third.shutdown().await;
}

#[tokio::test]
async fn a_stalled_dialler_does_not_hold_the_accept_loop() {
    let dir = tempfile::tempdir().unwrap();
    let (_server, path, public) = server(dir.path(), "stall.sock", IpcFixtureConfig::for_test(), None).await;

    // Connected, never writes msg1: its handshake waits out its own
    // deadline. It is first in the listener's backlog, so it is accepted
    // before the dial below.
    let _stalled = tokio::net::UnixStream::connect(&path).await.unwrap();

    let client = tokio::time::timeout(
        Duration::from_secs(2),
        connect(&path, &public, &generate_keypair().unwrap()),
    ).await
        .expect("accepted while another dialler stalls its handshake")
        .expect("connects");
    client.shutdown().await;
}

/// One listener serves peers of different classes: each session carries
/// the class its admission names for its principal, and a peer the policy
/// names none for carries the policy's own.
#[tokio::test]
async fn one_listener_admits_each_peer_under_its_own_class() {
    init_tracing();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("classes.sock");
    let server_keys = generate_keypair().unwrap();
    let public = key_of(&server_keys);
    let (camera_keys, archive_keys, other_keys) = (generate_keypair().unwrap(), generate_keypair().unwrap(), generate_keypair().unwrap());
    let registry = Registry::new(None);
    registry.register("camera", key_of(&camera_keys), Clearance::Internal, 0);
    registry.register("archive", key_of(&archive_keys), Clearance::Internal, 0);
    registry.register("other", key_of(&other_keys), Clearance::Internal, 0);
    let classed = Classed::new(Arc::new(registry), Class::Interactive)
        .carrying("camera", Class::Realtime)
        .carrying("archive", Class::Background);
    let audit = Arc::new(Recorded::default());
    let config = IpcFixtureConfig::for_test()
        .to_server_config()
        .with_admission(Arc::new(classed))
        .with_audit(Arc::clone(&audit) as Arc<dyn AdmissionAudit>);
    let _server = IpcFixture::bind_server(&path, server_keys, config).await;

    let mut clients = Vec::new();
    for keys in [&camera_keys, &archive_keys, &other_keys] {
        let client = connect(&path, &public, keys).await.expect("a registered key connects");
        // The admission is on record before any frame reaches the router.
        client.send_request(b"ping", TEST_TIMEOUT).await.expect("request delivered");
        clients.push(client);
    }

    let admitted: Vec<(Option<Arc<str>>, Class)> = audit
        .0
        .lock()
        .iter()
        .filter_map(|event| match &event.decision {
            Decision::Admitted { principal, class, .. } => Some((principal.clone(), *class)),
            _ => None,
        })
        .collect();
    assert_eq!(
        admitted,
        [
            (Some("camera".into()), Class::Realtime),
            (Some("archive".into()), Class::Background),
            (Some("other".into()), Class::Interactive),
        ],
    );
    for client in clients {
        client.shutdown().await;
    }
}

#[tokio::test]
async fn every_admission_decision_is_recorded_before_the_dialler_sees_it() {
    init_tracing();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("audit.sock");
    let server_keys = generate_keypair().unwrap();
    let public = key_of(&server_keys);
    let client_keys = generate_keypair().unwrap();
    let registry = Registry::new(None);
    registry.register("daemon-wm", key_of(&client_keys), Clearance::Internal, 0);
    let audit = Arc::new(Recorded::default());
    let config = IpcFixtureConfig { max_connections_per_uid: Some(1), ..IpcFixtureConfig::for_test() }
        .to_server_config()
        .with_admission(Arc::new(registry))
        .with_audit(Arc::clone(&audit) as Arc<dyn AdmissionAudit>);
    let _server = IpcFixture::bind_server(&path, server_keys, config).await;

    // Refused by the policy: recorded with the key's peer id.
    let stranger = generate_keypair().unwrap();
    assert_unanswered(connect(&path, &public, &stranger).await);
    {
        let events = audit.0.lock();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].decision, Decision::Refused(Refusal::Unregistered));
        assert_eq!(events[0].peer_id, Some(peer_id_of(&stranger.public)));
        assert_this_process(events[0].peer_credentials.expect("the kernel reports them"));
    }

    // Admitted: recorded with principal, clearance and peer id.
    let client = connect(&path, &public, &client_keys).await.expect("registered key connects");
    client.send_request(b"ping", TEST_TIMEOUT).await.expect("request delivered");
    {
        let events = audit.0.lock();
        assert_eq!(events.len(), 2);
        assert_eq!(
            events[1].decision,
            Decision::Admitted { principal: Some("daemon-wm".into()), clearance: Clearance::Internal, class: Class::Interactive },
        );
        assert_eq!(events[1].peer_id, Some(peer_id_of(&client_keys.public)));
        assert!(events[1].conn_id > events[0].conn_id);
    }

    // Over the per-user limit: recorded at accept, before any key is known.
    assert_unanswered(connect(&path, &public, &client_keys).await);
    {
        let events = audit.0.lock();
        assert_eq!(events.len(), 3);
        assert_eq!(events[2].decision, Decision::UserLimit { max: 1 });
        assert_eq!(events[2].peer_id, None);
    }
    // The session's end: recorded once what it held is released.
    client.shutdown().await;
    sessions_ended(&audit, 1).await;
    {
        let events = audit.0.lock();
        assert_eq!(events.len(), 4);
        assert_eq!(events[3].decision, Decision::Ended);
        assert_eq!(events[3].conn_id, events[1].conn_id, "the admitted session's");
    }

    // A dialler that closes before msg1: a failure, no key authenticated.
    // The user's slot is free, so it is not over the per-user limit.
    drop(tokio::net::UnixStream::connect(&path).await.unwrap());
    eventually("the dialler's end is recorded", || audit.0.lock().len() == 5).await;
    let events = audit.0.lock();
    assert!(
        matches!(events[4].decision, Decision::Failed { code: FailureCode::SubstrateEof, .. }),
        "{:?}", events[4].decision,
    );
    assert_eq!(events[4].peer_id, None);
}

#[tokio::test]
async fn a_dialler_sends_nothing_to_a_listener_of_a_user_it_does_not_accept() {
    let dir = tempfile::tempdir().unwrap();
    let (server, path, public) = server(dir.path(), "listener-uid.sock", IpcFixtureConfig::for_test(), None).await;
    let own = PeerCredentials::local().uid;
    let session = IpcFixtureConfig::for_test().to_session_config();
    let keys = generate_keypair().unwrap();

    let refused = IpcClient::connect(
        &path, &public, &keys, session.clone(),
        handshake_config().with_listener_uid(ListenerUid::Is(own.wrapping_add(1))),
    ).await;
    assert!(
        matches!(refused, Err(ClientError::ListenerUidDisallowed { uid }) if uid == own),
        "{:?}", refused.err(),
    );
    assert!(server.router.state_changes.lock().is_empty());

    for policy in [ListenerUid::Is(own), ListenerUid::Any, ListenerUid::Same] {
        let client = IpcClient::connect(
            &path, &public, &keys, session.clone(),
            handshake_config().with_listener_uid(policy),
        ).await.unwrap_or_else(|e| panic!("{policy:?} accepts the own-user listener: {e}"));
        client.shutdown().await;
    }
}
