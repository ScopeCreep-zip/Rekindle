//! Socket E2E test harness over the fixture module.

use std::path::Path;

#[allow(unused_imports)]
pub use rekindle_transport_ipc::fixture::{
    IpcFixture, IpcFixtureConfig, BoundServer, MockRouter,
    payload, handshake_config, init_tracing, observed,
    TEST_TIMEOUT,
};
use rekindle_transport_ipc::v4::client::{ClientError, IpcClient};
use rekindle_transport_ipc::v4::router::ConnectionPhase;
use rekindle_transport_ipc::v4::session::admission::{AdmissionAudit, AdmissionEvent};

/// The clearance the fixture's sessions agree, and the level these tests
/// send at unless a test is of another.
#[allow(dead_code)]
pub const LEVEL: rekindle_transport_ipc::v4::wire::clearance::Clearance = rekindle_transport_ipc::v4::wire::clearance::Clearance::Internal;

/// Connect a server+client pair with default test config.
pub async fn connected_pair() -> IpcFixture {
    init_tracing();
    IpcFixture::connect(IpcFixtureConfig::for_test()).await
}

/// Connect a server+client pair with custom config.
#[allow(dead_code)]
pub async fn connected_pair_with_config(config: IpcFixtureConfig) -> IpcFixture {
    init_tracing();
    IpcFixture::connect(config).await
}

/// Dial the server at `path` holding `server`'s key as `client`, with the
/// test session and handshake configs, within [`TEST_TIMEOUT`].
///
/// # Panics
///
/// When the dial does not end within the deadline.
#[allow(dead_code)]
pub async fn connect(
    path: &Path,
    server: &[u8; 32],
    client: &rekindle_transport_ipc::v4::crypto::noise::StaticKeypair,
) -> Result<IpcClient, ClientError> {
    tokio::time::timeout(
        TEST_TIMEOUT,
        IpcClient::connect(path, server, client, IpcFixtureConfig::for_test().to_session_config(), handshake_config()),
    )
    .await
    .expect("the dial ends within the deadline")
}

/// Wait until `holds` does, at most `within`; whether it came to. For what
/// a session does after the call that caused it has returned. `holds`
/// looks at what the fixture records (a router's deliveries and phases, a
/// server's admission decisions), and is looked at again each time
/// anything is recorded (`fixture::observed`): the test waits for the
/// effect, and `within` only bounds a session that never produces it.
#[allow(dead_code)]
pub async fn settles_within(within: std::time::Duration, holds: impl FnMut() -> bool) -> bool {
    observed().until(within, holds).await
}

/// Wait until `holds` of the server's counters, looked at again at every
/// heartbeat and audit event it counts; at most `within`.
///
/// # Panics
///
/// Naming `what`, when it does not come to hold.
#[allow(dead_code)]
pub async fn counted(
    counters: &rekindle_transport_ipc::v4::bulk::counters::BulkCounters,
    what: &str,
    within: std::time::Duration,
    holds: impl Fn(&rekindle_transport_ipc::v4::bulk::counters::CounterSnapshot) -> bool,
) {
    let reached = tokio::time::timeout(within, counters.until(holds)).await;
    assert!(reached.is_ok(), "{what} within {within:?}: {:?}", counters.snapshot());
}

/// Wait until both ends' audit chains have been compared past everything
/// sent before this call: a heartbeat is answered (traffic of the
/// session's own, after the test's), and then a checkpoint covering it is
/// verified. A divergence anywhere before ends the session instead.
///
/// # Panics
///
/// When neither comes within `within`.
#[allow(dead_code)]
pub async fn chains_compared(f: &IpcFixture, within: std::time::Duration) {
    let before = f.counters.snapshot();
    counted(&f.counters, "a heartbeat answered", within, |now| {
        now.heartbeat_pongs_accepted > before.heartbeat_pongs_accepted
    })
    .await;
    let answered = f.counters.snapshot();
    counted(&f.counters, "a checkpoint verified after the heartbeat", within, |now| {
        now.audit_checkpoints_verified > answered.audit_checkpoints_verified
    })
    .await;
}

/// [`settles_within`] the [`TEST_TIMEOUT`].
#[allow(dead_code)]
pub async fn settles(holds: impl FnMut() -> bool) -> bool {
    settles_within(TEST_TIMEOUT, holds).await
}

/// Wait until `holds` does, within [`TEST_TIMEOUT`].
///
/// # Panics
///
/// Naming `what`, when it does not, with what the process was doing
/// instead: how much was recorded while the wait lasted (nothing at all,
/// or everything but what was waited for), and the use of its bulk
/// buffers, where a session that has stopped is most often stopped.
#[allow(dead_code)]
pub async fn eventually(what: &str, holds: impl FnMut() -> bool) {
    let before = observed().count();
    if settles(holds).await {
        return;
    }
    let recorded = observed().count() - before;
    let buffers = rekindle_transport_ipc::v4::bulk::BulkResources::process().stats();
    panic!(
        "{what} within the deadline; {recorded} other things were recorded by this process's tests while it waited; \
         the process's bulk buffers: {buffers:?}"
    );
}

/// Wait until the server's application has been told that `count` inbound
/// transfers completed (`on_bulk_complete`). It is told after it has been
/// given every chunk of each, which is some time after the sender's
/// acknowledgement: the acknowledgement says the transport holds the
/// transfer verified, not that the application has taken it.
///
/// # Panics
///
/// When it is not told of that many within [`TEST_TIMEOUT`].
#[allow(dead_code)]
pub async fn transfers_completed(router: &MockRouter, count: usize) {
    eventually("the application is told its transfers completed", || router.bulk_completes.lock().len() >= count).await;
}

/// Wait until the server's router has been told of a change to `phase`,
/// within [`TEST_TIMEOUT`]; whether it was.
#[allow(dead_code)]
pub async fn reached(router: &MockRouter, phase: ConnectionPhase) -> bool {
    settles(|| router.state_changes.lock().iter().any(|change| change.new_phase == phase)).await
}

/// How the one session of the server's router ended. Waits, within
/// [`TEST_TIMEOUT`], for the router to be told a terminal phase: that is
/// the last thing a router is told of a session, after its end
/// (`FrameRouter::on_session_ended`), so the end and every phase of the
/// session are recorded when this returns. A wait on the end alone returns
/// between the two, before the terminal phase is recorded.
///
/// # Panics
///
/// When no terminal phase comes within the deadline, or the router was
/// told the end of another number of sessions than one.
#[allow(dead_code)]
pub async fn ended(router: &MockRouter) -> rekindle_transport_ipc::v4::io::read_task::SessionOutcome {
    eventually("the router is told its session's terminal phase", || {
        router.state_changes.lock().iter().any(|change| matches!(change.new_phase, ConnectionPhase::Closed | ConnectionPhase::Dead))
    })
    .await;
    let ends = router.session_ends.lock();
    assert_eq!(ends.len(), 1, "one session ended: {ends:?}");
    ends[0].1.clone()
}

/// Whether `client`'s delivery ends within [`TEST_TIMEOUT`]: what the
/// session delivered before it ended is taken first, then the end.
#[allow(dead_code)]
pub async fn delivery_ends(client: &IpcClient) -> bool {
    tokio::time::timeout(TEST_TIMEOUT, async { while client.recv().await.is_some() {} }).await.is_ok()
}

/// The arena writes `f`'s client receives until `count` have arrived or
/// `within` has passed, each one's bytes.
#[cfg(target_os = "linux")]
#[allow(dead_code)]
pub async fn arena_writes(f: &IpcFixture, count: usize, within: std::time::Duration) -> Vec<Vec<u8>> {
    use rekindle_transport_ipc::v4::client::Inbound;
    let mut writes = Vec::new();
    let deadline = tokio::time::Instant::now() + within;
    while writes.len() < count {
        match tokio::time::timeout_at(deadline, f.recv()).await {
            Ok(Some(Inbound::ArenaWrite { data, .. })) => writes.push(data),
            Ok(Some(_)) => {}
            Ok(None) | Err(_) => break,
        }
    }
    writes
}

/// A peer that dials a listener honestly and from then on does only what a
/// test has it do: it reads when told to, writes the frames it is given,
/// and keeps its socket open until dropped. For what no end of this
/// transport does of itself: silence, an answer nobody asked for, a close
/// left half done.
#[allow(dead_code)]
pub struct HandDialled {
    stream: tokio::net::UnixStream,
    session: rekindle_transport_ipc::v4::session::handshake::HandshakeResult,
    /// This peer's end of the listener's sidechannel, when the listener
    /// gave it one: held open as the socket is.
    #[cfg(target_os = "linux")]
    _sidechannel: Option<rekindle_transport_ipc::v4::streaming::sidechannel::SideChannel>,
}

#[allow(dead_code)]
impl HandDialled {
    /// Dial the listener at `path` holding the key `listener`, under a key
    /// of this peer's own and the fixture's handshake configuration, and
    /// take what a listener sends a dialler before its first frame: its
    /// offer of a sidechannel, when the session negotiated shared-memory
    /// streaming (`streaming::sidechannel::offer_over_stream`). What this
    /// peer reads next is a packet.
    ///
    /// # Panics
    ///
    /// When the dial or the handshake fails, or the listener's offer does
    /// not arrive.
    pub async fn to(path: &Path, listener: &[u8; 32]) -> Self {
        use rekindle_transport_ipc::v4::crypto::noise::generate_keypair;
        use rekindle_transport_ipc::v4::session::handshake::{bind_credentials, dialler_handshake};
        use rekindle_transport_ipc::v4::socket::PeerCredentials;

        let mut stream = tokio::net::UnixStream::connect(path).await.expect("connects");
        let (_, prologue) = bind_credentials(&stream, PeerCredentials::local()).expect("credentials bind");
        let keypair = generate_keypair().expect("a keypair");
        let session = dialler_handshake(&mut stream, &keypair, listener, handshake_config(), &prologue)
            .await
            .expect("the handshake completes");
        #[cfg(target_os = "linux")]
        let sidechannel = {
            use rekindle_transport_ipc::v4::streaming::sidechannel::accept_from_stream;
            use rekindle_transport_ipc::v4::wire::capability::CapabilityBits;

            if session.active_capabilities.contains(CapabilityBits::SHARED_ARENA) {
                accept_from_stream(&stream).await.expect("the listener says whether it offers a sidechannel")
            } else {
                None
            }
        };
        Self {
            stream,
            session,
            #[cfg(target_os = "linux")]
            _sidechannel: sidechannel,
        }
    }

    /// Seal `frame` as this peer's next packet and write it.
    ///
    /// # Panics
    ///
    /// When the listener's end of the socket is gone.
    pub async fn send(&mut self, frame: rekindle_transport_ipc::v4::wire::outbound::OutboundFrame) {
        use tokio::io::AsyncWriteExt;
        let sealed = self.session.encoder.encode(frame);
        self.stream.write_all(sealed.wire_bytes()).await.expect("the peer writes its frame");
    }

    /// The type of the next frame the listener sent, read and opened as
    /// its packets are; `None` once the listener has closed its end with
    /// nothing more sent. Waits for one or the other.
    ///
    /// # Panics
    ///
    /// When what arrives is not a packet of the session's, or ends inside
    /// one.
    pub async fn next(&mut self) -> Option<rekindle_transport_ipc::v4::wire::frame_kind::FrameType> {
        use rekindle_transport_ipc::v4::wire::constants::ENVELOPE_LEN;
        use tokio::io::AsyncReadExt;

        let mut envelope = [0u8; ENVELOPE_LEN];
        // The stream ends between packets or not at all: the first read of
        // an envelope tells the two apart.
        let first = self.stream.read(&mut envelope).await.expect("the listener's end is read");
        if first == 0 {
            return None;
        }
        self.stream.read_exact(&mut envelope[first..]).await.expect("an envelope arrives whole");
        let info = self.session.decoder.verify_envelope(&envelope).expect("the listener's envelope verifies");
        let mut body = vec![0u8; usize::try_from(info.body_len).expect("a body's length is a usize")];
        self.stream.read_exact(&mut body).await.expect("a packet's body follows its envelope");
        let frame = self.session.decoder.decode_body(&envelope, &info, body).expect("the listener's packet opens");
        let identified = rekindle_transport_ipc::v4::io::control_loop::identify(frame.header.as_ref(), &frame.plaintext);
        Some(identified.expect("the listener sends frames of types this end knows"))
    }
}

/// The bytes of every chunk but the last of a hand-written transfer.
#[allow(dead_code)]
pub const CHUNK: u32 = 100;

/// The fixture's server end as a peer that writes its stream frames by
/// hand: as the wire carries them (the connection's own outbound queue
/// and encoder), in whatever order and shape a test needs, including the
/// shapes a faulty or hostile sender produces.
#[allow(dead_code)]
pub struct Peer(rekindle_transport_ipc::v4::wire::outbound::OutboundSender);

#[allow(dead_code)]
impl Peer {
    pub fn of(fixture: &IpcFixture) -> Self {
        Self(fixture.outbound_tx())
    }

    /// Send `frame` as it is.
    pub fn frame(&self, frame: rekindle_transport_ipc::v4::wire::outbound::OutboundFrame) {
        self.0.send(frame).expect("the server's connection is open");
    }

    pub fn send(
        &self,
        stream_id: u8,
        kind: rekindle_transport_ipc::v4::wire::frame_kind::StreamKind,
        chunk_index: u32,
        payload: rekindle_transport_ipc::v4::wire::outbound::StreamPayload,
    ) {
        self.frame(rekindle_transport_ipc::v4::wire::outbound::OutboundFrame::Data { stream_id, kind, chunk_index, payload });
    }

    /// STREAM_OPEN announcing `transfer` as it is.
    pub fn open(&self, stream_id: u8, transfer: &Transfer) {
        self.open_stating(stream_id, transfer, transfer.total_bytes(), transfer.content_hash());
    }

    /// STREAM_OPEN of `transfer` announcing `total_bytes` in chunks of
    /// [`CHUNK`] and `content_hash`, whatever the transfer then sends.
    pub fn open_stating(&self, stream_id: u8, transfer: &Transfer, total_bytes: u64, content_hash: [u8; 32]) {
        use rekindle_transport_ipc::v4::stream::inbound::Announced;
        use rekindle_transport_ipc::v4::wire::clearance::Clearance;
        let announced = Announced::new(total_bytes, CHUNK, content_hash).expect("a test transfer's chunks are counted by a u32");
        self.frame(rekindle_transport_ipc::v4::wire::outbound::OutboundFrame::stream_open(
            stream_id,
            transfer.id,
            announced,
            Clearance::Internal,
        ));
    }

    pub fn chunk(&self, stream_id: u8, transfer: &Transfer, index: u32) {
        use rekindle_transport_ipc::v4::wire::frame_kind::StreamKind;
        use rekindle_transport_ipc::v4::wire::outbound::Payload;
        let chunk = &transfer.chunks[usize::try_from(index).expect("a chunk index is a usize")];
        self.send(stream_id, StreamKind::Payload, index, Payload::copy_of(chunk));
    }

    /// STREAM_CANCEL: the sender stops `transfer`.
    pub fn cancel(&self, stream_id: u8, transfer: &Transfer) {
        self.frame(rekindle_transport_ipc::v4::wire::outbound::OutboundFrame::stream_cancel(stream_id, transfer.id));
    }

    /// STREAM_RESUME: the sender continues `transfer` on `stream_id`,
    /// restating what its OPEN announced.
    pub fn resume(&self, stream_id: u8, transfer: &Transfer) {
        self.frame(rekindle_transport_ipc::v4::wire::outbound::OutboundFrame::stream_resume(stream_id, transfer.id, transfer.announced()));
    }

    /// STREAM_RESET: the sender ends `transfer` for good, for `reason`.
    pub fn reset(&self, stream_id: u8, transfer: &Transfer, reason: rekindle_transport_ipc::v4::wire::failure::FailureCode) {
        self.frame(rekindle_transport_ipc::v4::wire::outbound::OutboundFrame::stream_reset(stream_id, transfer.id, reason));
    }
}

/// A transfer's content, chunked as its sender chunks it.
#[allow(dead_code)]
pub struct Transfer {
    pub id: uuid::Uuid,
    pub chunks: Vec<Vec<u8>>,
}

#[allow(dead_code)]
impl Transfer {
    /// `count` chunks of [`CHUNK`] bytes, chunk `i` filled with `fill + i`.
    pub fn new(count: u8, fill: u8) -> Self {
        Self::of_lengths(fill, &vec![CHUNK; usize::from(count)])
    }

    /// A chunk of each of `lengths`, chunk `i` filled with `fill + i`.
    pub fn of_lengths(fill: u8, lengths: &[u32]) -> Self {
        let chunks = (0u8..)
            .zip(lengths)
            .map(|(i, len)| vec![fill.wrapping_add(i); usize::try_from(*len).expect("a test chunk's length")])
            .collect();
        Self { id: uuid::Uuid::now_v7(), chunks }
    }

    pub fn chunk_count(&self) -> u32 {
        u32::try_from(self.chunks.len()).expect("a test transfer's chunks fit u32")
    }

    pub fn total_bytes(&self) -> u64 {
        self.chunks.iter().map(|chunk| u64::try_from(chunk.len()).expect("a test chunk's length")).sum()
    }

    pub fn content(&self) -> Vec<u8> {
        self.chunks.concat()
    }

    /// The Merkle root a sender states: BLAKE3 over the chunk digests.
    pub fn content_hash(&self) -> [u8; 32] {
        let mut root = blake3::Hasher::new();
        for chunk in &self.chunks {
            root.update(blake3::hash(chunk).as_bytes());
        }
        *root.finalize().as_bytes()
    }

    /// What the transfer's STREAM_OPEN announces of it, in chunks of
    /// [`CHUNK`].
    pub fn announced(&self) -> rekindle_transport_ipc::v4::stream::inbound::Announced {
        rekindle_transport_ipc::v4::stream::inbound::Announced::new(self.total_bytes(), CHUNK, self.content_hash())
            .expect("a test transfer's chunks are counted by a u32")
    }
}

/// The next whole inbound transfer `f`'s client receives.
#[allow(dead_code)]
pub async fn received(f: &IpcFixture) -> (u8, Result<Vec<u8>, rekindle_transport_ipc::v4::client::BulkError>) {
    tokio::time::timeout(TEST_TIMEOUT, f.recv_bulk())
        .await
        .expect("a transfer ends within the deadline")
        .expect("the connection is open")
}

/// The phases the server's router was told of, in order.
#[allow(dead_code)]
pub fn phases(router: &MockRouter) -> Vec<ConnectionPhase> {
    router.state_changes.lock().iter().map(|change| change.new_phase).collect()
}

/// Every admission event a server recorded, in order.
#[derive(Default)]
#[allow(dead_code)]
pub struct Recorded(pub parking_lot::Mutex<Vec<AdmissionEvent>>);

impl AdmissionAudit for Recorded {
    fn record(&self, event: &AdmissionEvent) {
        self.0.lock().push(event.clone());
        observed().happened();
    }
}
