//! Bus routing over a real Noise bus: who may answer a request, and what
//! the server stamps on the frames it forwards.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use uuid::Uuid;

use rekindle_types::epoch::Epoch;

use super::message::{Message, MessageContext, NodeClock, SecurityLevel, Timestamp};
use super::noise_keys::generate_keypair;
use super::protocol::{BusPayload, IpcRequest, IpcResponse};
use super::registry::ClearanceRegistry;
use super::server::{BusServer, DAEMON_AGENT_NAME};
use super::{AgentType, BusClient};

const WAIT: Duration = Duration::from_secs(5);

/// The node's wall clock, stopped long before this machine's.
const NODE_WALL_MS: u64 = 1_000_000;

struct FixedClock;

impl rekindle_utils::Clock for FixedClock {
    fn now_ms(&self) -> u64 {
        NODE_WALL_MS
    }
}

const RUN: Epoch = Epoch::restored(3);

fn run_clock() -> Arc<NodeClock> {
    Arc::new(NodeClock::new(RUN, Arc::new(FixedClock)))
}

/// A running bus with a registered daemon connection.
struct Bus {
    server: Arc<BusServer>,
    server_pub: [u8; 32],
    daemon: BusClient,
    _dir: tempfile::TempDir,
    sock: std::path::PathBuf,
}

impl Bus {
    async fn start() -> Self {
        let server_kp = generate_keypair().unwrap();
        let server_pub: [u8; 32] = server_kp.public().try_into().unwrap();
        let daemon_kp = generate_keypair().unwrap();
        let mut registry = ClearanceRegistry::new();
        registry.register(
            DAEMON_AGENT_NAME.to_string(),
            daemon_kp.public().try_into().unwrap(),
            SecurityLevel::Internal,
            AgentType::System,
            vec![],
        );
        let dir = tempfile::tempdir().unwrap();
        let sock = dir.path().join("bus.sock");
        let server = Arc::new(
            BusServer::bind(
                &sock,
                server_kp.into_inner(),
                Arc::new(tokio::sync::RwLock::new(registry)),
                run_clock(),
            )
            .unwrap(),
        );
        let accept = Arc::clone(&server);
        tokio::spawn(async move {
            let _ = accept.run().await;
        });
        let daemon = connect(&sock, &server_pub, &daemon_kp).await;
        Self {
            server,
            server_pub,
            daemon,
            _dir: dir,
            sock,
        }
    }

    async fn client(&self) -> (BusClient, [u8; 32]) {
        let kp = generate_keypair().unwrap();
        let public = kp.public().try_into().unwrap();
        (connect(&self.sock, &self.server_pub, &kp).await, public)
    }

    /// The next request the daemon receives.
    async fn next_request(&mut self) -> Message<BusPayload> {
        tokio::time::timeout(WAIT, self.daemon.recv_bus_message())
            .await
            .expect("daemon got a request")
            .expect("bus open")
            .expect("frame decodes")
    }
}

async fn connect(
    sock: &Path,
    server_pub: &[u8; 32],
    kp: &super::noise_keys::ZeroizingKeypair,
) -> BusClient {
    BusClient::connect(Uuid::now_v7(), sock, server_pub, kp.as_inner())
        .await
        .unwrap()
}

fn json(response: &IpcResponse) -> Vec<u8> {
    serde_json::to_vec(response).unwrap()
}

#[tokio::test]
async fn only_the_daemon_can_answer_a_request() {
    let mut bus = Bus::start().await;
    let (victim, _) = bus.client().await;
    let (attacker, _) = bus.client().await;

    let pending = tokio::spawn(async move {
        victim
            .request(
                IpcRequest::from(super::protocol::node::Status),
                SecurityLevel::Open,
                WAIT,
            )
            .await
    });
    let request = bus.next_request().await;

    // A forged answer from another client is dropped by the router...
    attacker
        .respond(
            json(&IpcResponse::error(418, "forged")),
            request.msg_id,
            SecurityLevel::Open,
        )
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    // ...so the daemon's answer is the one the victim receives.
    bus.daemon
        .respond(
            json(&IpcResponse::ok(&"genuine")),
            request.msg_id,
            request.security_level,
        )
        .await
        .unwrap();

    let response = pending.await.unwrap().unwrap();
    assert!(
        matches!(&response, IpcResponse::Ok { data, .. } if data == "genuine"),
        "victim got {response:?}"
    );
}

#[tokio::test]
async fn the_server_stamps_the_senders_real_name_and_key() {
    let mut bus = Bus::start().await;
    let (client, client_pub) = bus.client().await;

    let mut forged = Message::new(
        &MessageContext::new(client.sender_id()),
        BusPayload::Request(Box::new(IpcRequest::from(super::protocol::node::Status))),
        SecurityLevel::Open,
    );
    forged.timestamp = Some(Timestamp {
        epoch: Epoch::restored(u64::MAX),
        monotonic_ms: u64::MAX,
        wall_ms: u64::MAX,
    });
    forged.verified_sender_name = Some(DAEMON_AGENT_NAME.to_string());
    forged.verified_sender_key = Some([9; 32]);
    forged.verified_sender_conn = Some(u64::MAX);
    client.send(&forged).await.unwrap();

    let received = bus.next_request().await;
    assert_eq!(received.verified_sender_name, None);
    assert_eq!(received.verified_sender_key, Some(client_pub));
    assert_ne!(received.verified_sender_conn, Some(u64::MAX));
    assert!(received.verified_sender_conn.is_some());
    let stamped = received.timestamp.unwrap();
    assert_eq!(stamped.wall_ms, NODE_WALL_MS);
    assert_eq!(stamped.epoch, RUN);
}

/// The answer carries the node's time, so the client's own clock, decades
/// away from it, plays no part.
#[tokio::test]
async fn a_client_takes_its_time_from_the_nodes_answer() {
    let mut bus = Bus::start().await;
    let (client, _) = bus.client().await;
    assert_eq!(client.now(), None);
    let pending = tokio::spawn(async move {
        client
            .request(
                IpcRequest::from(super::protocol::node::Status),
                SecurityLevel::Open,
                WAIT,
            )
            .await
            .unwrap();
        client.now()
    });
    let request = bus.next_request().await;
    bus.daemon
        .respond(
            json(&IpcResponse::ok(&"up")),
            request.msg_id,
            request.security_level,
        )
        .await
        .unwrap();
    let now = pending.await.unwrap().expect("the answer carried a time");
    let limit = NODE_WALL_MS + u64::try_from(WAIT.as_millis()).unwrap();
    assert!((NODE_WALL_MS..limit).contains(&now.wall_ms), "{now:?}");
}

#[tokio::test]
async fn a_reply_in_flight_at_shutdown_still_arrives() {
    let mut bus = Bus::start().await;
    let (client, _) = bus.client().await;
    let pending = tokio::spawn(async move {
        client
            .request(
                IpcRequest::from(super::protocol::node::Shutdown),
                SecurityLevel::Open,
                WAIT,
            )
            .await
    });
    let request = bus.next_request().await;

    // The daemon answers and closes its connection, as its subscriber does
    // when it drains; the server then closes the client's connection.
    bus.daemon
        .respond(
            json(&IpcResponse::ok(&"stopping")),
            request.msg_id,
            request.security_level,
        )
        .await
        .unwrap();
    let Bus { server, daemon, .. } = bus;
    daemon.shutdown().await;
    tokio::time::timeout(WAIT, server.shutdown(WAIT))
        .await
        .expect("drain finishes");

    let response = pending.await.unwrap().unwrap();
    assert!(matches!(&response, IpcResponse::Ok { data, .. } if data == "stopping"));
}

#[tokio::test]
async fn before_the_daemon_connects_requests_get_503_not_silence() {
    let server_kp = generate_keypair().unwrap();
    let server_pub: [u8; 32] = server_kp.public().try_into().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("bus.sock");
    let server = Arc::new(
        BusServer::bind(
            &sock,
            server_kp.into_inner(),
            Arc::new(tokio::sync::RwLock::new(ClearanceRegistry::new())),
            run_clock(),
        )
        .unwrap(),
    );
    let accept = Arc::clone(&server);
    tokio::spawn(async move {
        let _ = accept.run().await;
    });
    let kp = generate_keypair().unwrap();
    let client = connect(&sock, &server_pub, &kp).await;

    let started = std::time::Instant::now();
    let response = client
        .request(
            IpcRequest::from(super::protocol::node::Status),
            SecurityLevel::Open,
            WAIT,
        )
        .await
        .unwrap();
    assert!(
        matches!(response, IpcResponse::Error { code: 503, .. }),
        "{response:?}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "answered, not timed out"
    );
}

#[tokio::test]
async fn only_a_recoverable_request_prefix_gets_a_correlated_error() {
    use tokio::io::{self, BufReader, BufWriter};

    use crate::framing::{decode_frame, encode_frame, read_noise_message};
    use crate::noise::{client_handshake, HandshakePeer};
    use crate::transport::{self, PeerCredentials};

    let bus = Bus::start().await;
    let client_key = generate_keypair().unwrap();
    let (stream, peer) = transport::connect(&bus.sock).await.unwrap();
    let (read, write) = io::split(stream);
    let mut reader = BufReader::new(read);
    let mut writer = BufWriter::new(write);
    let mut noise = client_handshake(
        &mut reader,
        &mut writer,
        &bus.server_pub,
        client_key.as_inner(),
        HandshakePeer {
            local_uid: PeerCredentials::local().uid,
            remote_uid: peer.uid,
            socket_path: &bus.sock,
        },
    )
    .await
    .unwrap();

    let frame = Message::new(
        &MessageContext::new(Uuid::now_v7()),
        BusPayload::Request(Box::new(IpcRequest::from(super::protocol::node::Status))),
        SecurityLevel::Open,
    );
    let mut bytes = encode_frame(&frame).unwrap();
    bytes.pop().expect("the last envelope field");
    noise.write_frame(&mut writer, &bytes).await.unwrap();

    let encrypted = tokio::time::timeout(WAIT, read_noise_message(&mut reader))
        .await
        .expect("the bus answers the malformed request")
        .unwrap();
    let reply = noise.read_message(&encrypted).unwrap().unwrap();
    let reply: Message<BusPayload> = decode_frame(&reply).unwrap();
    assert_eq!(reply.correlation_id, Some(frame.msg_id));
    let BusPayload::Response(json) = reply.payload else {
        panic!("expected response");
    };
    let response: IpcResponse = serde_json::from_slice(&json).unwrap();
    assert!(matches!(response, IpcResponse::Error { code: 400, .. }));

    // This one has a wire version but no recoverable request identifier.
    noise
        .write_frame(&mut writer, &[crate::WIRE_VERSION])
        .await
        .unwrap();
    let eof = tokio::time::timeout(WAIT, read_noise_message(&mut reader))
        .await
        .expect("the bus closes on an unreadable header");
    assert!(matches!(eof, Err(crate::IpcError::ConnectionClosed)));
}

#[tokio::test]
async fn malformed_response_json_fails_the_correlated_request() {
    let mut bus = Bus::start().await;
    let (client, _) = bus.client().await;
    let request = tokio::spawn(async move {
        client
            .request(
                IpcRequest::from(super::protocol::node::Status),
                SecurityLevel::Open,
                WAIT,
            )
            .await
    });
    let received = bus.next_request().await;
    bus.daemon
        .respond(b"not JSON".to_vec(), received.msg_id, SecurityLevel::Open)
        .await
        .unwrap();
    let result = tokio::time::timeout(Duration::from_secs(1), request)
        .await
        .expect("the waiter is notified of an unreadable response")
        .unwrap();
    assert!(matches!(
        result,
        Err(crate::IpcError::DeserializationFailed { .. })
    ));
}
