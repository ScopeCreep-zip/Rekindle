//! Connection lifecycle tests — graceful shutdown, crash detection,
//! multi-client independence, max_connections enforcement.

use std::time::Duration;

use rekindle_transport_ipc::v4::crypto::noise::generate_keypair;
use rekindle_transport_ipc::v4::router::ConnectionPhase;

use super::harness::*;

#[tokio::test]
async fn graceful_shutdown() {
    let mut f = connected_pair().await;

    f.send_request(b"pre-shutdown", TEST_TIMEOUT).await
        .expect("pre-shutdown request must succeed");

    f.take_client().shutdown().await;

    assert!(reached(&f.router, ConnectionPhase::Closed).await, "{:?}", phases(&f.router));
    assert_eq!(phases(&f.router).last(), Some(&ConnectionPhase::Closed), "a GOODBYE ends as Closed, not Dead");
}

/// A drain is acted on when it ends, not at the next thing the lane
/// happens to do: the listener says GOODBYE to a peer that completed its
/// handshake and then neither reads nor answers, with its heartbeat a
/// minute away, and its session closes at the drain's deadline.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_goodbye_never_answered_ends_the_session_at_the_drains_deadline() {
    use rekindle_transport_ipc::v4::wire::failure::FailureCode;
    use rekindle_transport_ipc::v4::wire::outbound::OutboundFrame;

    let drain = Duration::from_millis(300);
    let (_dir, server, peer) = closing_listener(drain).await;
    let listener = server.connections.lock()[0].clone();

    listener.outbound_tx.send(OutboundFrame::goodbye(FailureCode::NoError, drain)).expect("the session is open");

    assert!(reached(&server.router, ConnectionPhase::Closed).await, "{:?}", phases(&server.router));
    drop(peer);
}

/// A listener whose session with a hand-dialled peer does nothing by time
/// but end its drain, `drain` after a GOODBYE: its heartbeat is a minute
/// away. A checkpoint of its chain is due with every packet it sends, so
/// what it does and does not checkpoint is seen at once and not after an
/// interval. The directory holds its socket.
async fn closing_listener(drain: Duration) -> (tempfile::TempDir, BoundServer, HandDialled) {
    init_tracing();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("closing.sock");
    let keypair = generate_keypair().unwrap();
    let public: [u8; 32] = keypair.public.clone().try_into().unwrap();
    let quiet = IpcFixtureConfig { heartbeat_interval_ms: 60_000, ..IpcFixtureConfig::for_test() };
    let mut config = quiet.to_server_config();
    config.session.deadlines.drain = drain;
    config.session.checkpoint_config.max_frames = 1;
    let server = IpcFixture::bind_server(&path, keypair, config);
    let peer = HandDialled::to(&path, &public).await;
    assert!(settles(|| !server.connections.lock().is_empty()).await, "the listener holds the connection");
    (dir, server, peer)
}

/// The end that says GOODBYE first is sent the acknowledgement of its own
/// before the peer's GOODBYE. Its close is complete when it has taken
/// both, in that order, and it then hangs up itself: its peer here keeps
/// its socket open and its drain is a minute away, so nothing but the
/// exchange ends the session within the test's wait. From its GOODBYE on
/// it sends its acknowledgement of the peer's and nothing else, though
/// each packet it sends is owed a checkpoint at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_end_that_says_goodbye_first_closes_by_the_exchange_and_sends_nothing_but_its_close() {
    use rekindle_transport_ipc::v4::io::read_task::SessionOutcome;
    use rekindle_transport_ipc::v4::wire::failure::FailureCode;
    use rekindle_transport_ipc::v4::wire::frame_kind::{ChannelKind, FrameType};
    use rekindle_transport_ipc::v4::wire::outbound::OutboundFrame;

    let drain = Duration::from_secs(60);
    let (_dir, server, mut peer) = closing_listener(drain).await;
    let listener = server.connections.lock()[0].clone();
    let goodbye = FrameType::Channel(ChannelKind::Goodbye);

    listener.outbound_tx.send(OutboundFrame::goodbye(FailureCode::NoError, drain)).expect("the session is open");
    // Whatever an established session sent of its own comes first.
    while tokio::time::timeout(TEST_TIMEOUT, peer.next()).await.expect("the listener's GOODBYE arrives") != Some(goodbye) {}

    // The peer answers as the answering end does: the acknowledgement,
    // then its own.
    peer.send(OutboundFrame::goodbye_ack()).await;
    peer.send(OutboundFrame::goodbye(FailureCode::NoError, drain)).await;

    eventually("the listener's session ends", || !server.router.session_ends.lock().is_empty()).await;
    {
        let ends = server.router.session_ends.lock();
        assert!(matches!(&ends[0].1, SessionOutcome::Closed { peer_initiated: true }), "{:?}", ends[0].1);
    }
    assert_eq!(phases(&server.router).last(), Some(&ConnectionPhase::Closed));

    // Everything the listener sent after its GOODBYE, to its hanging up.
    let mut after = Vec::new();
    while let Some(frame) = tokio::time::timeout(TEST_TIMEOUT, peer.next()).await.expect("the listener hangs up once closed") {
        after.push(frame);
    }
    assert_eq!(after, [FrameType::Channel(ChannelKind::GoodbyeAck)]);
}

/// A frame that crossed the close: the peer sent an UNSUBSCRIBE to a
/// session still open, and it arrives after the listener's GOODBYE. The
/// listener, closing, begins nothing with it and answers nothing: no
/// refusal leaves a closing end, and none is counted. The close completes
/// by its exchange as it does without the frame.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_frame_that_crosses_the_close_is_not_applied_and_not_answered() {
    use rekindle_transport_ipc::v4::io::read_task::SessionOutcome;
    use rekindle_transport_ipc::v4::wire::failure::FailureCode;
    use rekindle_transport_ipc::v4::wire::frame_kind::{ChannelKind, FrameType};
    use rekindle_transport_ipc::v4::wire::outbound::OutboundFrame;

    let drain = Duration::from_secs(60);
    let (_dir, server, mut peer) = closing_listener(drain).await;
    let listener = server.connections.lock()[0].clone();
    let goodbye = FrameType::Channel(ChannelKind::Goodbye);

    listener.outbound_tx.send(OutboundFrame::goodbye(FailureCode::NoError, drain)).expect("the session is open");
    while tokio::time::timeout(TEST_TIMEOUT, peer.next()).await.expect("the listener's GOODBYE arrives") != Some(goodbye) {}

    peer.send(OutboundFrame::unsubscribe(uuid::Uuid::now_v7(), &[]).expect("an UNSUBSCRIBE encodes")).await;
    peer.send(OutboundFrame::goodbye_ack()).await;
    peer.send(OutboundFrame::goodbye(FailureCode::NoError, drain)).await;

    eventually("the listener's session ends", || !server.router.session_ends.lock().is_empty()).await;
    {
        let ends = server.router.session_ends.lock();
        assert!(matches!(&ends[0].1, SessionOutcome::Closed { peer_initiated: true }), "{:?}", ends[0].1);
    }

    let mut after = Vec::new();
    while let Some(frame) = tokio::time::timeout(TEST_TIMEOUT, peer.next()).await.expect("the listener hangs up once closed") {
        after.push(frame);
    }
    assert_eq!(after, [FrameType::Channel(ChannelKind::GoodbyeAck)]);
    assert_eq!(server.counters.snapshot().frames_refused, 0);
}

#[tokio::test]
async fn connection_lost_on_client_drop() {
    let mut f = connected_pair().await;

    f.send_request(b"before-drop", TEST_TIMEOUT).await
        .expect("request must succeed before drop");

    drop(f.take_client());

    let ended = settles(|| {
        matches!(phases(&f.router).last(), Some(ConnectionPhase::Dead | ConnectionPhase::Closed))
    })
    .await;
    assert!(ended, "a vanished client ends its session as Dead or Closed: {:?}", phases(&f.router));
}

#[tokio::test]
async fn multiple_clients_independent() {
    let tempdir = tempfile::tempdir().unwrap();
    let socket_path = tempdir.path().join("multi.sock");

    let server_keypair = generate_keypair().unwrap();
    let server_pub: [u8; 32] = server_keypair.public.clone().try_into().unwrap();

    let server = IpcFixture::bind_server(
        &socket_path,
        server_keypair,
        IpcFixtureConfig::for_test().to_server_config(),
    );

    let mut clients = Vec::new();
    for _ in 0..3 {
        let kp = generate_keypair().unwrap();
        clients.push(connect(&socket_path, &server_pub, &kp).await.expect("client connect must succeed"));
    }

    for (i, client) in (0u8..).zip(&clients) {
        client.send_request(&[i; 16], LEVEL, TEST_TIMEOUT).await
            .unwrap_or_else(|e| panic!("client {i} request failed: {e:?}"));
    }

    {
        let requests = server.router.requests.lock();
        assert_eq!(requests.len(), 3, "all 3 client requests must arrive");

        let payloads: Vec<&[u8]> = requests.iter().map(|r| &r.payload[..]).collect();
        assert!(payloads.contains(&&[0u8; 16][..]));
        assert!(payloads.contains(&&[1u8; 16][..]));
        assert!(payloads.contains(&&[2u8; 16][..]));
    }

    for client in clients {
        client.shutdown().await;
    }
}

#[tokio::test]
async fn max_connections_enforced() {
    let tempdir = tempfile::tempdir().unwrap();
    let socket_path = tempdir.path().join("maxconn.sock");

    let server_keypair = generate_keypair().unwrap();
    let server_pub: [u8; 32] = server_keypair.public.clone().try_into().unwrap();

    let config = IpcFixtureConfig {
        max_connections: Some(2),
        ..IpcFixtureConfig::for_test()
    };

    let server = IpcFixture::bind_server(&socket_path, server_keypair, config.to_server_config());

    let kp1 = generate_keypair().unwrap();
    let kp2 = generate_keypair().unwrap();
    let client1 = connect(&socket_path, &server_pub, &kp1).await.expect("client 1 must connect");
    let client2 = connect(&socket_path, &server_pub, &kp2).await.expect("client 2 must connect");

    client1.send_request(b"c1", LEVEL, Duration::from_secs(2)).await.expect("c1 request");
    client2.send_request(b"c2", LEVEL, Duration::from_secs(2)).await.expect("c2 request");

    // Third client must be blocked by semaphore
    let kp3 = generate_keypair().unwrap();
    let connect_3 = tokio::time::timeout(
        Duration::from_millis(500),
        connect(&socket_path, &server_pub, &kp3),
    ).await;

    assert!(connect_3.is_err(), "3rd client must be blocked when max_connections=2");

    // Free a slot: the third client's dial waits for it.
    client1.shutdown().await;
    let client3 = connect(&socket_path, &server_pub, &kp3).await.expect("client 3 must connect after slot freed");
    client3.send_request(b"c3", LEVEL, Duration::from_secs(2)).await.expect("c3 request");

    {
        let requests = server.router.requests.lock();
        assert_eq!(requests.len(), 3, "c1, c2, c3 requests must all arrive");
        let payloads: Vec<&[u8]> = requests.iter().map(|r| &r.payload[..]).collect();
        assert!(payloads.contains(&b"c1".as_slice()));
        assert!(payloads.contains(&b"c2".as_slice()));
        assert!(payloads.contains(&b"c3".as_slice()));
    }

    client2.shutdown().await;
    client3.shutdown().await;
}

// ── A session under the system calls the transport states ─────────────
//
// A seccomp filter cannot be taken off, and it is the process's: the
// session that runs under one runs in a process of its own, this test
// binary run again for the one test below (`under_the_stated_calls`), told
// what to do by `STATED_CALLS`.

/// Tells the test binary run again what `under_the_stated_calls` does:
/// `trace` and `trace-idle` name the calls made (a probe, to derive the
/// statement from; `strace` must be on the path and allowed to attach).
const STATED_CALLS: &str = "RTI_STATED_CALLS";

/// Where a probe writes the calls it counted.
const STATED_CALLS_OUT: &str = "RTI_STATED_CALLS_OUT";

/// A session's whole life, both ends in this process: bound, dialled,
/// asked and answered, told, subscribed and published to, a transfer each
/// way, its keys rotated, said goodbye to.
async fn a_whole_session(dir: &std::path::Path) {
    use rekindle_transport_ipc::v4::topics::Topic;

    let path = dir.join("stated.sock");
    let keypair = generate_keypair().unwrap();
    let public: [u8; 32] = keypair.public.clone().try_into().unwrap();
    let server = IpcFixture::bind_server(&path, keypair, IpcFixtureConfig::for_test().to_server_config());
    let client = connect(&path, &public, &generate_keypair().unwrap()).await.expect("the dial is admitted");
    assert!(settles(|| !server.connections.lock().is_empty()).await, "the listener holds the connection");
    let listener = server.connections.lock()[0].clone();

    let answer = client.request_reply(b"asked", LEVEL, TEST_TIMEOUT).await.expect("the listener's application answers");
    assert_eq!(&answer.payload[..], b"asked");
    client.send_notify(b"told", LEVEL).await.expect("queued");

    let door = Topic::named("door");
    let mut doors = client.subscribe(std::slice::from_ref(&door), &[], TEST_TIMEOUT).await.expect("registered");
    server.topics.publish(&door, client.agreed_clearance(), b"open").expect("published");
    let event = tokio::time::timeout(TEST_TIMEOUT, doors.recv()).await.expect("the event arrives").expect("the session is live");
    assert_eq!(&event.payload[..], b"open");

    let outbound = bytes::Bytes::from(payload(2 * 1024 * 1024));
    client.send_bulk(1, uuid::Uuid::now_v7(), outbound, TEST_TIMEOUT).await.expect("the listener acknowledges the transfer");
    let inbound = bytes::Bytes::from(payload(1024 * 1024));
    let (sent, received) = tokio::join!(listener.send_bulk(2, uuid::Uuid::now_v7(), inbound.clone(), TEST_TIMEOUT), client.recv_bulk());
    sent.expect("the dialler acknowledges the transfer");
    let (_, content) = received.expect("the session is live");
    assert_eq!(content.expect("the transfer completes"), &inbound[..]);

    client.rotate_keys().await.expect("the keys rotate");
    client.shutdown().await;
    drop(server);
}

/// Have `strace` count every call this process makes from here on, into
/// the file `STATED_CALLS_OUT` names; returns once it is attached.
#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
fn counted_from_here() {
    use std::io::BufRead;

    let out = std::env::var(STATED_CALLS_OUT).expect("a probe is told where to write");
    // SAFETY: prctl with these arguments reads no memory of this process;
    // it lets a process that is not this one's ancestor attach to it.
    unsafe { libc::prctl(libc::PR_SET_PTRACER, libc::PR_SET_PTRACER_ANY) };
    #[expect(clippy::zombie_processes, reason = "the tracer outlives the process it traces, and writes its count when that process ends")]
    let mut strace = std::process::Command::new("strace")
        .args(["-f", "-c", "-o", &out, "-p", &std::process::id().to_string()])
        // The host's own strace, with the host's own libraries: a
        // development shell's library path is not for it.
        .env_remove("LD_LIBRARY_PATH")
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("strace is on the path");
    let mut said = String::new();
    let mut says = std::io::BufReader::new(strace.stderr.take().expect("piped"));
    says.read_line(&mut said).expect("strace says what it did");
    assert!(said.contains("attached"), "strace did not attach: {said}");
    // It says more as threads start, and a closed pipe would end it: the
    // pipe stays open for as long as this process lasts.
    std::mem::forget(says);
}

/// The test the binary is run again for. Without `STATED_CALLS` it is no
/// test of anything, and passes.
#[cfg(target_os = "linux")]
#[test]
fn under_the_stated_calls() {
    let Ok(mode) = std::env::var(STATED_CALLS) else { return };
    // A Landlock domain is a thread's, inherited by the threads it starts:
    // it is entered before the runtime has any.
    match mode.as_str() {
        "landlocked" => return landlocked_session(true),
        "landlocked-elsewhere" => return landlocked_session(false),
        "io-uring-restricted" => return io_uring_restricted_session(),
        _ => {}
    }
    // What is the host's and not the session's is done first: its
    // runtime, and the directory its socket is bound in.
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().expect("a runtime");
    let dir = tempfile::tempdir().expect("a directory");
    init_tracing();
    match mode.as_str() {
        "trace" => {
            counted_from_here();
            runtime.block_on(a_whole_session(dir.path()));
        }
        // What the host does with no session: its runtime's own calls.
        "trace-idle" => {
            counted_from_here();
            runtime.block_on(async { tokio::time::sleep(Duration::from_millis(200)).await });
        }
        // The session, with nothing but the stated calls allowed. The
        // process ends here, as itself: what a test harness does on its
        // way out is no part of what is stated.
        #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
        "confined" => {
            confined::to_the_stated_calls(None);
            runtime.block_on(a_whole_session(dir.path()));
            confined::exit(0);
        }
        // The session, with the stated calls allowed but the io_uring calls
        // answered with the errno a container runtime's default profile
        // gives: podman's ENOSYS, Docker's EPERM. It runs on blocking reads
        // and writes, and the transport says why.
        #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
        "refused-enosys" | "refused-eperm" => {
            use rekindle_transport_ipc::v4::io::backend::{backend, Blocked, IoBackend, RingRefusal};
            let errno = if mode == "refused-enosys" { libc::ENOSYS } else { libc::EPERM };
            confined::to_the_stated_calls(Some(errno));
            runtime.block_on(a_whole_session(dir.path()));
            let expected = IoBackend::Blocking(Blocked::Refused(
                RingRefusal::of_errno(errno).expect("ENOSYS and EPERM each refuse a ring"),
            ));
            let decided = backend();
            if decided != expected {
                let _ = std::io::Write::write_fmt(
                    &mut std::io::stderr(),
                    format_args!("the session ran on {decided}; the refusal decides {expected}\n"),
                );
                confined::exit(confined::MISDECIDED);
            }
            confined::exit(0);
        }
        // The filter is a filter: a call nobody stated ends the process.
        #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
        "confined-unstated" => {
            confined::to_the_stated_calls(None);
            // SAFETY: getppid takes no argument and touches no memory.
            #[allow(unsafe_code)]
            unsafe {
                libc::syscall(libc::SYS_getppid)
            };
            confined::exit(0);
        }
        other => panic!("{STATED_CALLS}={other}: not a mode of this test"),
    }
}

/// Where a session whose file access is confined binds its socket: a
/// directory its parent made, and removes.
const SOCKET_DIRECTORY: &str = "RTI_SOCKET_DIRECTORY";

/// A session's whole life in a process whose file access is confined
/// (Landlock) to what the transport states it reads
/// (`v4::syscalls::READS`) and, when `with_its_sockets_directory`, what a
/// listener does in the directory its socket is bound in
/// (`v4::syscalls::SOCKET_DIRECTORY`).
#[cfg(target_os = "linux")]
fn landlocked_session(with_its_sockets_directory: bool) {
    let dir = std::path::PathBuf::from(std::env::var(SOCKET_DIRECTORY).expect("the session is told where to bind"));
    landlocked::to_what_is_stated(with_its_sockets_directory.then_some(dir.as_path()));
    // The confinement is one: a file the transport does not state is not
    // read.
    let unstated = std::fs::File::open("/proc/self/status").map(drop).map_err(|error| error.kind());
    assert_eq!(unstated, Err(std::io::ErrorKind::PermissionDenied), "a file not stated is opened under the ruleset");

    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().expect("a runtime");
    init_tracing();
    runtime.block_on(a_whole_session(&dir));
}

/// A session's whole life in a process whose task holds the io_uring
/// restriction the transport states (`v4::syscalls::io_uring`): every ring
/// it creates afterwards, a connection's included, is held to it by the
/// kernel. Exits [`io_uring_restricted::UNSUPPORTED`] where the kernel
/// takes no task restriction (before Linux 7.0).
#[cfg(target_os = "linux")]
fn io_uring_restricted_session() {
    if !io_uring_restricted::to_what_is_stated() {
        std::process::exit(io_uring_restricted::UNSUPPORTED);
    }
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().expect("a runtime");
    let dir = tempfile::tempdir().expect("a directory");
    init_tracing();
    runtime.block_on(a_whole_session(dir.path()));
}

/// A session's whole life, both ends, in a process whose io_uring rings
/// the kernel holds to what the transport states it submits and
/// registers: a ring of the transport that registers or submits anything
/// else ends the session.
#[cfg(target_os = "linux")]
#[test]
fn a_session_runs_with_its_rings_restricted_to_what_the_transport_states() {
    init_tracing();
    let (status, said) = run_again("io-uring-restricted", &[]);
    if status.code() == Some(io_uring_restricted::UNSUPPORTED) {
        tracing::warn!("this kernel takes no task io_uring restriction: nothing is shown");
        return;
    }
    assert!(status.success(), "the session under the restriction ended {status}:\n{said}");
}

/// The task's io_uring restriction of what the transport states, entered
/// by hand: the kernel's own interface (`include/uapi/linux/io_uring.h`
/// `struct io_uring_task_restriction`, Linux 7.0), whose header no binding
/// carries, followed by rustix's `io_uring_restriction` entries.
#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
mod io_uring_restricted {
    use rekindle_transport_ipc::v4::syscalls::io_uring::{FLAGS, OPERATIONS, REGISTRATIONS};
    use rustix::io_uring::{io_uring_restriction, register_or_sqe_op_or_sqe_flags_union as Union, IoringRegisterOp, IoringRestrictionOp};

    /// The exit status of a process whose kernel takes no task restriction.
    pub const UNSUPPORTED: i32 = 71;

    /// `struct io_uring_task_restriction`'s fixed part.
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Header {
        flags: u16,
        nr_res: u16,
        resv: [u32; 3],
    }

    /// One 16-byte unit: the header, then each entry.
    #[repr(C)]
    #[derive(Clone, Copy)]
    union Slot {
        header: Header,
        entry: io_uring_restriction,
    }

    const _: () = assert!(size_of::<Header>() == 16 && size_of::<io_uring_restriction>() == 16);

    /// Restrict every ring this task and its threads create from now on to
    /// the transport's statement; false where the kernel takes no task
    /// restriction (`EINVAL` from 6.13, `EBADF` before it).
    pub fn to_what_is_stated() -> bool {
        let entry = |opcode, union| {
            let mut restriction = io_uring_restriction::default();
            restriction.opcode = opcode;
            restriction.register_or_sqe_op_or_sqe_flags = union;
            Slot { entry: restriction }
        };
        let entries: Vec<Slot> = OPERATIONS
            .iter()
            .map(|&sqe_op| entry(IoringRestrictionOp::SqeOp, Union { sqe_op }))
            .chain(REGISTRATIONS.iter().map(|&register_op| entry(IoringRestrictionOp::RegisterOp, Union { register_op })))
            .chain(std::iter::once(entry(IoringRestrictionOp::SqeFlagsAllowed, Union { sqe_flags: FLAGS })))
            .collect();
        let header = Header { flags: 0, nr_res: u16::try_from(entries.len()).expect("a handful of entries"), resv: [0; 3] };
        let argument: Vec<Slot> = std::iter::once(Slot { header }).chain(entries).collect();
        let opcode = IoringRegisterOp::RegisterRestrictions as libc::c_uint;
        // SAFETY: prctl with these arguments reads no memory; the kernel
        // reads the header and its entries from `argument` while it lives.
        unsafe {
            assert_eq!(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0), 0, "{}", std::io::Error::last_os_error());
            if libc::syscall(libc::SYS_io_uring_register, -1_i32, opcode, argument.as_ptr(), 1_u32) == 0 {
                return true;
            }
        }
        let error = std::io::Error::last_os_error();
        match error.raw_os_error() {
            Some(libc::EINVAL | libc::EBADF) => false,
            _ => panic!("the kernel refused the restriction: {error}"),
        }
    }
}

/// This test binary run again for `under_the_stated_calls` in `mode`,
/// told `told` beside it: how it ended, and what it wrote to its standard
/// error.
#[cfg(target_os = "linux")]
fn run_again(mode: &str, told: &[(&str, &std::path::Path)]) -> (std::process::ExitStatus, String) {
    let ran = std::process::Command::new(std::env::current_exe().expect("this test binary"))
        .args(["--exact", "socket_e2e::lifecycle::under_the_stated_calls", "--nocapture", "--test-threads=1"])
        .env(STATED_CALLS, mode)
        .envs(told.iter().copied())
        .output()
        .expect("the test binary runs again");
    (ran.status, String::from_utf8_lossy(&ran.stderr).into_owned())
}

/// A session's whole life, both ends, in a process that may read only the
/// directories the transport states and make and remove a socket only in
/// the directory its listener binds in.
#[cfg(target_os = "linux")]
#[test]
fn a_session_runs_with_its_file_access_confined_to_what_the_transport_states() {
    init_tracing();
    if !landlocked::available() {
        tracing::warn!("Landlock is not available here: nothing is shown");
        return;
    }
    let dir = tempfile::tempdir().expect("a directory");
    let (status, said) = run_again("landlocked", &[(SOCKET_DIRECTORY, dir.path())]);
    assert!(status.success(), "the session under the ruleset ended {status}:\n{said}");
}

/// What a listener is stated to need of its socket's directory, it needs:
/// the same process without it does not bind.
#[cfg(target_os = "linux")]
#[test]
fn a_listener_without_the_rights_stated_for_its_sockets_directory_does_not_bind() {
    init_tracing();
    if !landlocked::available() {
        tracing::warn!("Landlock is not available here: nothing is shown");
        return;
    }
    let dir = tempfile::tempdir().expect("a directory");
    let (status, said) = run_again("landlocked-elsewhere", &[(SOCKET_DIRECTORY, dir.path())]);
    assert!(!status.success(), "a listener bound in a directory it has no right to make a socket in:\n{said}");
    assert!(said.contains("server bind failed"), "it ended at its bind:\n{said}");
}

/// A Landlock ruleset of what the transport states, entered by hand: the
/// kernel's own interface (`include/uapi/linux/landlock.h`), with no
/// library between the statement and what enforces it.
#[cfg(target_os = "linux")]
#[allow(unsafe_code)]
mod landlocked {
    use std::os::fd::AsRawFd;

    use rekindle_transport_ipc::v4::syscalls;

    /// `LANDLOCK_CREATE_RULESET_VERSION`.
    const VERSION: u32 = 1;
    /// `LANDLOCK_RULE_PATH_BENEATH`.
    const PATH_BENEATH: libc::c_int = 1;
    /// Every right of Landlock's first version (`LANDLOCK_ACCESS_FS_EXECUTE`
    /// through `MAKE_SYM`, bits 0 to 12): what the ruleset handles, so
    /// what it denies wherever no rule allows it, on every kernel that has
    /// Landlock at all.
    const HANDLED: u64 = (1 << 13) - 1;
    const READ_FILE: u64 = 1 << 2;
    const READ_DIR: u64 = 1 << 3;

    /// The bit of the right the transport states as `name`.
    fn right(name: &str) -> u64 {
        match name {
            "REMOVE_FILE" => 1 << 5,
            "MAKE_SOCK" => 1 << 9,
            other => panic!("{other} is stated and this test has no bit for it"),
        }
    }

    /// `struct landlock_ruleset_attr`, as its first version has it.
    #[repr(C)]
    struct RulesetAttr {
        handled_access_fs: u64,
    }

    /// `struct landlock_path_beneath_attr`.
    #[repr(C, packed)]
    struct PathBeneath {
        allowed_access: u64,
        parent_fd: libc::c_int,
    }

    /// Whether this kernel has Landlock: its version is asked, which a
    /// kernel without it refuses.
    pub fn available() -> bool {
        // SAFETY: with the version flag the kernel reads no attribute.
        let version = unsafe { libc::syscall(libc::SYS_landlock_create_ruleset, std::ptr::null::<libc::c_void>(), 0usize, VERSION) };
        version >= 1
    }

    /// Confine this thread, and every thread it starts, to reading under
    /// the directories the transport states and, in `socket_directory`
    /// when one is given, to what a listener does there; for good.
    pub fn to_what_is_stated(socket_directory: Option<&std::path::Path>) {
        let attr = RulesetAttr { handled_access_fs: HANDLED };
        // SAFETY: the kernel reads `attr`, of the length stated, while it
        // lives.
        let ruleset = unsafe { libc::syscall(libc::SYS_landlock_create_ruleset, &raw const attr, std::mem::size_of::<RulesetAttr>(), 0u32) };
        assert!(ruleset >= 0, "{}", std::io::Error::last_os_error());
        let ruleset = libc::c_int::try_from(ruleset).expect("a descriptor");

        let allow = |path: &std::path::Path, rights: u64| {
            // A directory this machine does not have is one nothing reads.
            let Ok(beneath) = std::fs::File::open(path) else { return };
            let rule = PathBeneath { allowed_access: rights, parent_fd: beneath.as_raw_fd() };
            // SAFETY: the kernel reads `rule` and the directory's
            // descriptor while both live.
            let added = unsafe { libc::syscall(libc::SYS_landlock_add_rule, ruleset, PATH_BENEATH, &raw const rule, 0u32) };
            assert_eq!(added, 0, "{}: {}", path.display(), std::io::Error::last_os_error());
        };
        for read in syscalls::READS {
            allow(std::path::Path::new(read), READ_FILE | READ_DIR);
        }
        if let Some(directory) = socket_directory {
            allow(directory, syscalls::SOCKET_DIRECTORY.iter().copied().map(right).fold(0, |rights, right| rights | right));
        }

        // SAFETY: neither call reads memory of this process; the ruleset's
        // descriptor is this function's and is closed once entered.
        unsafe {
            assert_eq!(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0), 0, "{}", std::io::Error::last_os_error());
            let entered = libc::syscall(libc::SYS_landlock_restrict_self, ruleset, 0u32);
            assert_eq!(entered, 0, "{}", std::io::Error::last_os_error());
            libc::close(ruleset);
        }
    }
}

/// A session's whole life, both ends, in a process allowed the system
/// calls the transport states (`v4::syscalls`) and its own exit, and no
/// other.
#[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
#[test]
fn the_stated_system_calls_carry_a_session_from_its_bind_to_its_goodbye() {
    init_tracing();
    if !confined::available() {
        tracing::warn!("seccomp filters are not available here: nothing is shown");
        return;
    }
    let (status, said) = run_again("confined", &[]);
    assert!(status.success(), "the confined session ended {status}:\n{said}");
}

/// A session's whole life, both ends, in a process whose kernel refuses
/// every io_uring ring, once as podman's default profile does (`ENOSYS`)
/// and once as Docker's does (`EPERM`): the stated calls carry it on
/// blocking reads and writes, and the transport reports the refusal it
/// decided on.
#[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
#[test]
fn a_session_whose_rings_the_kernel_refuses_runs_on_blocking_reads_and_writes() {
    init_tracing();
    if !confined::available() {
        tracing::warn!("seccomp filters are not available here: nothing is shown");
        return;
    }
    for mode in ["refused-enosys", "refused-eperm"] {
        let (status, said) = run_again(mode, &[]);
        assert!(status.success(), "{mode}: the session with its rings refused ended {status}:\n{said}");
    }
}

/// The confinement is one: the same process is ended, naming the call, at
/// one the transport does not state.
#[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
#[test]
fn a_system_call_not_stated_ends_the_confined_process_naming_it() {
    init_tracing();
    if !confined::available() {
        tracing::warn!("seccomp filters are not available here: nothing is shown");
        return;
    }
    let (status, said) = run_again("confined-unstated", &[]);
    assert_eq!(status.code(), Some(confined::UNSTATED), "{status}:\n{said}");
    let named = format!("system call {} is not stated", libc::SYS_getppid);
    assert!(said.contains(&named), "the call is named ({named}):\n{said}");
}

/// A seccomp filter that allows the calls the transport states and traps
/// every other, written by hand: the kernel's own interface
/// (`include/uapi/linux/seccomp.h`, `filter.h`), with no library between
/// the statement and what enforces it.
#[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
#[allow(unsafe_code)]
mod confined {
    use rekindle_transport_ipc::v4::syscalls;

    /// The exit status of a process ended at a call not stated.
    pub const UNSTATED: i32 = 70;

    /// The exit status of a process whose transport decided on another
    /// backend than its kernel's refusal of io_uring calls for.
    pub const MISDECIDED: i32 = 72;

    /// The io_uring calls a refusing filter answers with an errno.
    const IO_URING: &[&str] = &["io_uring_setup", "io_uring_register", "io_uring_enter"];

    /// What the confined process calls that is its own and not a
    /// session's: its exit.
    const HOST: &[&str] = &["exit_group"];

    /// `AUDIT_ARCH_X86_64` (`include/uapi/linux/audit.h`: `EM_X86_64`,
    /// 64-bit, little-endian).
    #[cfg(target_arch = "x86_64")]
    const ARCH: u32 = 0x3E | 0x8000_0000 | 0x4000_0000;

    /// `AUDIT_ARCH_AARCH64` (`include/uapi/linux/audit.h`: `EM_AARCH64`,
    /// 64-bit, little-endian).
    #[cfg(target_arch = "aarch64")]
    const ARCH: u32 = 0xB7 | 0x8000_0000 | 0x4000_0000;

    /// The number of the call `name` on this architecture; `None` for a
    /// call this architecture does not have, whose other form is stated
    /// beside it (`syscalls::UNCOUNTED`) and allowed by its own name.
    #[cfg_attr(target_arch = "x86_64", expect(clippy::unnecessary_wraps, reason = "x86_64 has every call stated; aarch64 lacks five"))]
    fn number(name: &str) -> Option<libc::c_long> {
        // The calls the generic table (`include/uapi/asm-generic/
        // unistd.h`), which aarch64 uses, left out for their `*at` and
        // `p*` forms.
        #[cfg(target_arch = "x86_64")]
        match name {
            "epoll_wait" => return Some(libc::SYS_epoll_wait),
            "poll" => return Some(libc::SYS_poll),
            "chmod" => return Some(libc::SYS_chmod),
            "unlink" => return Some(libc::SYS_unlink),
            "mkdir" => return Some(libc::SYS_mkdir),
            _ => {}
        }
        #[cfg(target_arch = "aarch64")]
        if matches!(name, "epoll_wait" | "poll" | "chmod" | "unlink" | "mkdir") {
            return None;
        }
        Some(match name {
            "mmap" => libc::SYS_mmap,
            "munmap" => libc::SYS_munmap,
            "mprotect" => libc::SYS_mprotect,
            "madvise" => libc::SYS_madvise,
            "memfd_create" => libc::SYS_memfd_create,
            "ftruncate" => libc::SYS_ftruncate,
            "clone3" => libc::SYS_clone3,
            "set_robust_list" => libc::SYS_set_robust_list,
            "rseq" => libc::SYS_rseq,
            "sigaltstack" => libc::SYS_sigaltstack,
            "rt_sigprocmask" => libc::SYS_rt_sigprocmask,
            "prctl" => libc::SYS_prctl,
            "gettid" => libc::SYS_gettid,
            "sched_getaffinity" => libc::SYS_sched_getaffinity,
            "sched_setaffinity" => libc::SYS_sched_setaffinity,
            "sched_yield" => libc::SYS_sched_yield,
            "futex" => libc::SYS_futex,
            "restart_syscall" => libc::SYS_restart_syscall,
            "exit" => libc::SYS_exit,
            "exit_group" => libc::SYS_exit_group,
            "io_uring_setup" => libc::SYS_io_uring_setup,
            "io_uring_register" => libc::SYS_io_uring_register,
            "io_uring_enter" => libc::SYS_io_uring_enter,
            "epoll_ctl" => libc::SYS_epoll_ctl,
            "epoll_pwait" => libc::SYS_epoll_pwait,
            "ppoll" => libc::SYS_ppoll,
            "pipe2" => libc::SYS_pipe2,
            "read" => libc::SYS_read,
            "write" => libc::SYS_write,
            "writev" => libc::SYS_writev,
            "close" => libc::SYS_close,
            "fcntl" => libc::SYS_fcntl,
            "socket" => libc::SYS_socket,
            "sendto" => libc::SYS_sendto,
            "recvfrom" => libc::SYS_recvfrom,
            "sendmsg" => libc::SYS_sendmsg,
            "recvmsg" => libc::SYS_recvmsg,
            "socketpair" => libc::SYS_socketpair,
            "getsockopt" => libc::SYS_getsockopt,
            "setsockopt" => libc::SYS_setsockopt,
            "shutdown" => libc::SYS_shutdown,
            "getpid" => libc::SYS_getpid,
            "getuid" => libc::SYS_getuid,
            "getrandom" => libc::SYS_getrandom,
            "clock_gettime" => libc::SYS_clock_gettime,
            "openat" => libc::SYS_openat,
            "statx" => libc::SYS_statx,
            "fstat" => libc::SYS_fstat,
            "newfstatat" => libc::SYS_newfstatat,
            "bind" => libc::SYS_bind,
            "listen" => libc::SYS_listen,
            "accept4" => libc::SYS_accept4,
            "fchmodat" => libc::SYS_fchmodat,
            "unlinkat" => libc::SYS_unlinkat,
            "connect" => libc::SYS_connect,
            "mkdirat" => libc::SYS_mkdirat,
            other => panic!("{other} is stated and this test has no number for it"),
        })
    }

    /// Whether this kernel takes a seccomp filter at all: asked as
    /// systemd asks (`src/shared/seccomp-util.c`, `is_seccomp_available`),
    /// by a filter that cannot be read.
    pub fn available() -> bool {
        // SAFETY: the kernel is given a null filter, which it refuses
        // with EFAULT when it has filters and EINVAL when it has none;
        // nothing is installed and no memory is read.
        let refused = unsafe { libc::prctl(libc::PR_SET_SECCOMP, libc::SECCOMP_MODE_FILTER, 0, 0, 0) };
        refused == -1 && std::io::Error::last_os_error().raw_os_error() == Some(libc::EFAULT)
    }

    /// The filter's program: the architecture checked, then the call's
    /// number against each refused, each answered with its errno, then
    /// against each allowed, then the trap.
    fn program(refused: &[(libc::c_long, i32)], allowed: &[libc::c_long]) -> Vec<libc::sock_filter> {
        let code = |bits: u32| u16::try_from(bits).expect("an instruction's code is sixteen bits");
        let (load, if_equal, give) = (
            code(libc::BPF_LD | libc::BPF_W | libc::BPF_ABS),
            code(libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K),
            code(libc::BPF_RET | libc::BPF_K),
        );
        let does = |code: u16, k: u32| libc::sock_filter { code, jt: 0, jf: 0, k };
        let field = |offset: usize| u32::try_from(offset).expect("a field of seccomp_data");

        let mut program = vec![
            does(load, field(std::mem::offset_of!(libc::seccomp_data, arch))),
            libc::sock_filter { code: if_equal, jt: 1, jf: 0, k: ARCH },
            does(give, libc::SECCOMP_RET_KILL_PROCESS),
            does(load, field(std::mem::offset_of!(libc::seccomp_data, nr))),
        ];
        for &(number, errno) in refused {
            // Equal: on to the errno. Otherwise: over it, to the next check.
            let number = u32::try_from(number).expect("a system call's number");
            let errno = u32::try_from(errno).expect("an errno is positive") & libc::SECCOMP_RET_DATA;
            program.push(libc::sock_filter { code: if_equal, jt: 0, jf: 1, k: number });
            program.push(does(give, libc::SECCOMP_RET_ERRNO | errno));
        }
        for (checked, number) in allowed.iter().enumerate() {
            // Over the checks still to come and the trap, to the allow.
            let to_allow = u8::try_from(allowed.len() - checked).expect("a jump reaches 255 instructions");
            let number = u32::try_from(*number).expect("a system call's number");
            program.push(libc::sock_filter { code: if_equal, jt: to_allow, jf: 0, k: number });
        }
        program.push(does(give, libc::SECCOMP_RET_TRAP));
        program.push(does(give, libc::SECCOMP_RET_ALLOW));
        program
    }

    /// Runs on the thread that made a call not stated: names the call on
    /// standard error and ends the process. Only what a signal handler
    /// may do: no allocation, no lock.
    extern "C" fn unstated(_signal: libc::c_int, info: *mut libc::siginfo_t, _context: *mut libc::c_void) {
        // `_sifields._sigsys._syscall` (`include/uapi/asm-generic/
        // siginfo.h`): three ints and their padding, then the calling
        // instruction's address, then the call's number.
        const SYSCALL_AT: usize = 24;
        // SAFETY: the kernel hands a SIGSYS handler a siginfo of that
        // layout, 128 bytes long.
        let number = unsafe { info.cast::<u8>().add(SYSCALL_AT).cast::<libc::c_int>().read_unaligned() };
        // A u32 has at most ten decimal digits.
        let mut digits = [0u8; 10];
        let mut first = digits.len();
        let mut left = u32::try_from(number).unwrap_or(0);
        loop {
            first -= 1;
            digits[first] = b'0' + u8::try_from(left % 10).unwrap_or(0);
            left /= 10;
            if left == 0 {
                break;
            }
        }
        let said: [&[u8]; 3] = [b"system call ", &digits[first..], b" is not stated\n"];
        // SAFETY: writes from buffers of this frame and of the binary;
        // ends the process.
        unsafe {
            for part in said {
                libc::write(2, part.as_ptr().cast(), part.len());
            }
            libc::_exit(UNSTATED);
        }
    }

    /// Confine every thread of this process to the stated calls and
    /// [`HOST`], for good; with `refusing`, the io_uring calls answered
    /// with that errno instead.
    pub fn to_the_stated_calls(refusing: Option<i32>) {
        let refused: Vec<(libc::c_long, i32)> = refusing
            .map(|errno| IO_URING.iter().filter_map(|&name| number(name)).map(|call| (call, errno)).collect())
            .unwrap_or_default();
        let allowed: Vec<libc::c_long> = syscalls::stated().chain(HOST.iter().copied()).filter_map(number).collect();
        let mut program = program(&refused, &allowed);
        let filter = libc::sock_fprog { len: u16::try_from(program.len()).expect("a filter's length"), filter: program.as_mut_ptr() };
        // SAFETY: the handler is installed before the filter, with calls
        // the filter need not allow; the filter is read by the kernel
        // while `program` lives; `TSYNC` puts every thread under it.
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = unstated as extern "C" fn(libc::c_int, *mut libc::siginfo_t, *mut libc::c_void) as usize;
            action.sa_flags = libc::SA_SIGINFO;
            libc::sigemptyset(&raw mut action.sa_mask);
            assert_eq!(libc::sigaction(libc::SIGSYS, &raw const action, std::ptr::null_mut()), 0, "{}", std::io::Error::last_os_error());
            assert_eq!(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0), 0, "{}", std::io::Error::last_os_error());
            let installed =
                libc::syscall(libc::SYS_seccomp, libc::SECCOMP_SET_MODE_FILTER, libc::SECCOMP_FILTER_FLAG_TSYNC, std::ptr::from_ref(&filter));
            assert_eq!(installed, 0, "{}", std::io::Error::last_os_error());
        }
    }

    /// End the process as `status`, by the one call of its own it is
    /// allowed.
    pub fn exit(status: i32) -> ! {
        // SAFETY: `_exit` ends the process without running anything of
        // the harness's.
        unsafe { libc::_exit(status) }
    }
}
