//! Noise IK handshake and transport tests.

use super::super::noise_keys::generate_keypair;
use super::*;

const BUS: &str = "/run/user/1000/rekindle/daemon.sock";

fn peer(local_uid: u32, remote_uid: u32) -> HandshakePeer<'static> {
    HandshakePeer {
        local_uid,
        remote_uid,
        socket_path: Path::new(BUS),
    }
}

#[test]
fn prologue_v2_is_canonical_and_pid_free() {
    let a = build_prologue(1000, 1001, Path::new(BUS));
    assert_eq!(a, build_prologue(1001, 1000, Path::new(BUS)));
    let mut expected = b"REKINDLE-IPC-v5".to_vec();
    expected.extend_from_slice(&1000u32.to_be_bytes());
    expected.extend_from_slice(&1001u32.to_be_bytes());
    expected.extend_from_slice(BUS.as_bytes());
    assert_eq!(a, expected);
}

/// Two transports over an in-memory duplex: (client, server, client
/// stream halves, server stream halves).
async fn pair(
    client_peer: HandshakePeer<'_>,
    server_peer: HandshakePeer<'_>,
) -> (
    Result<NoiseTransport>,
    Result<NoiseTransport>,
    (
        tokio::io::ReadHalf<tokio::io::DuplexStream>,
        tokio::io::WriteHalf<tokio::io::DuplexStream>,
    ),
    (
        tokio::io::ReadHalf<tokio::io::DuplexStream>,
        tokio::io::WriteHalf<tokio::io::DuplexStream>,
    ),
) {
    let server_kp = generate_keypair().unwrap();
    let client_kp = generate_keypair().unwrap();
    let server_pub: [u8; 32] = server_kp.public().try_into().unwrap();
    let (cs, ss) = tokio::io::duplex(1024 * 1024);
    let (mut cr, mut cw) = tokio::io::split(cs);
    let (mut sr, mut sw) = tokio::io::split(ss);
    let (client, server) = tokio::join!(
        client_handshake(
            &mut cr,
            &mut cw,
            &server_pub,
            client_kp.as_inner(),
            client_peer
        ),
        server_handshake(&mut sr, &mut sw, server_kp.as_inner(), server_peer),
    );
    (client, server, (cr, cw), (sr, sw))
}

/// Read one frame the way the I/O loops do: whole messages in, frame out.
async fn read_frame<R: AsyncRead + Unpin>(t: &mut NoiseTransport, r: &mut R) -> Vec<u8> {
    loop {
        let message = read_noise_message(r).await.unwrap();
        if let Some(frame) = t.read_message(&message).unwrap() {
            return frame;
        }
    }
}

#[tokio::test]
async fn handshake_and_transport_roundtrip() {
    let (client, server, (mut cr, mut cw), (mut sr, mut sw)) =
        pair(peer(1000, 1000), peer(1000, 1000)).await;
    let (mut client, mut server) = (client.unwrap(), server.unwrap());

    client
        .write_frame(&mut cw, b"hello encrypted world")
        .await
        .unwrap();
    assert_eq!(
        read_frame(&mut server, &mut sr).await,
        b"hello encrypted world"
    );
    server.write_frame(&mut sw, b"acknowledged").await.unwrap();
    assert_eq!(read_frame(&mut client, &mut cr).await, b"acknowledged");
}

#[tokio::test]
async fn large_and_empty_frames() {
    let (client, server, (_cr, mut cw), (mut sr, _sw)) =
        pair(peer(1000, 1000), peer(1000, 1000)).await;
    let (mut client, mut server) = (client.unwrap(), server.unwrap());

    let large = vec![0xABu8; 200 * 1024];
    let messages = client.encrypt_frame(&large).unwrap();
    assert_eq!(messages.len(), 4);
    for message in &messages {
        write_noise_message(&mut cw, message).await.unwrap();
    }
    cw.flush().await.unwrap();
    assert_eq!(read_frame(&mut server, &mut sr).await, large);

    client.write_frame(&mut cw, b"").await.unwrap();
    assert_eq!(read_frame(&mut server, &mut sr).await, [] as [u8; 0]);
}

/// Both ends run the I/O loops' shape — a reader task feeding a
/// `select!` that also writes — and exchange 10 000 frames each way
/// concurrently, varied in size so frames span several messages. Every
/// frame arrives intact and in order: no select ever loses part of a
/// message or desynchronises a nonce (WS12.1).
#[tokio::test]
async fn duplex_interleave_soak() {
    const FRAMES: usize = 10_000;
    let (client, server, (cr, cw), (sr, sw)) = pair(peer(1000, 1000), peer(1000, 1000)).await;

    fn frame(i: usize) -> Vec<u8> {
        let len = if i.is_multiple_of(97) {
            70_000
        } else {
            i % 300
        };
        let mut f = u32::try_from(i).unwrap().to_be_bytes().to_vec();
        f.resize(4 + len, u8::try_from(i % 251).unwrap());
        f
    }

    async fn run<R, W>(mut t: NoiseTransport, reader: R, mut writer: W) -> usize
    where
        R: AsyncRead + Unpin + Send + 'static,
        W: AsyncWrite + Unpin,
    {
        let (mut inbound, reader_task) = crate::framing::spawn_reader(reader);
        let (mut sent, mut received) = (0usize, 0usize);
        while received < FRAMES || sent < FRAMES {
            tokio::select! {
                message = inbound.recv(), if received < FRAMES => {
                    if let Some(f) = t.read_message(&message.unwrap()).unwrap() {
                        assert_eq!(f, frame(received), "frame {received}");
                        received += 1;
                    }
                }
                () = std::future::ready(()), if sent < FRAMES => {
                    t.write_frame(&mut writer, &frame(sent)).await.unwrap();
                    sent += 1;
                }
            }
        }
        reader_task.abort();
        received
    }

    let (a, b) = tokio::join!(run(client.unwrap(), cr, cw), run(server.unwrap(), sr, sw));
    assert_eq!((a, b), (FRAMES, FRAMES));
}

/// A PID-less peer handshakes: the prologue carries no PID.
#[tokio::test]
async fn handshake_needs_no_pid() {
    let (client, server, _, _) = pair(peer(1000, 1000), peer(1000, 1000)).await;
    assert!(client.is_ok() && server.is_ok());
}

/// [RC-4] A different UID or bus path on either end fails the handshake.
#[tokio::test]
async fn prologue_mismatch_fails_handshake() {
    let (client, server, _, _) = pair(peer(1000, 1000), peer(1000, 9999)).await;
    assert!(client.is_err() || server.is_err(), "uid mismatch");

    let other = HandshakePeer {
        socket_path: Path::new("/tmp/other.sock"),
        ..peer(1000, 1000)
    };
    let (client, server, _, _) = pair(peer(1000, 1000), other).await;
    assert!(client.is_err() || server.is_err(), "path mismatch");
}

/// Ends built from different protocol sources refuse each other with a
/// typed error naming both builds, on both sides.
#[tokio::test]
async fn a_build_mismatch_is_a_typed_error_on_both_ends() {
    let server_kp = generate_keypair().unwrap();
    let client_kp = generate_keypair().unwrap();
    let server_pub: [u8; 32] = server_kp.public().try_into().unwrap();
    let (cs, ss) = tokio::io::duplex(1024 * 1024);
    let (mut cr, mut cw) = tokio::io::split(cs);
    let (mut sr, mut sw) = tokio::io::split(ss);
    let (client, server) = tokio::join!(
        client_handshake_as(
            &mut cr,
            &mut cw,
            &server_pub,
            client_kp.as_inner(),
            peer(1000, 1000),
            "client-build",
        ),
        server_handshake_as(
            &mut sr,
            &mut sw,
            server_kp.as_inner(),
            peer(1000, 1000),
            "host-build"
        ),
    );
    for result in [client, server] {
        match result {
            Err(IpcError::BuildMismatch { client, host }) => {
                assert_eq!(
                    (client, host),
                    (
                        build_identity::current("client-build").to_string(),
                        build_identity::current("host-build").to_string()
                    )
                );
            }
            Err(other) => panic!("expected BuildMismatch, got {other}"),
            Ok(_) => panic!("expected BuildMismatch, got a transport"),
        }
    }
}

/// The total length is authenticated: a frame whose messages run past
/// it is refused, and a length over the cap is refused before any
/// allocation for the frame.
#[test]
fn assembler_enforces_the_authenticated_length() {
    let mut assembler = FrameAssembler::default();
    let mut first = 3u32.to_be_bytes().to_vec();
    first.extend_from_slice(b"ab");
    assert_eq!(assembler.push(&first).unwrap(), None);
    assert!(matches!(
        assembler.push(b"cd"),
        Err(IpcError::FrameLengthMismatch { .. })
    ));

    let mut assembler = FrameAssembler::default();
    assert!(matches!(
        assembler.push(&(MAX_APP_FRAME + 1).to_be_bytes()),
        Err(IpcError::FrameTooLarge { .. })
    ));
    assert!(matches!(
        FrameAssembler::default().push(b"ab"),
        Err(IpcError::InvalidChunkHeader { got: 2 })
    ));
}

#[test]
fn resolver_keeps_legacy_noise_ik_handshake_and_transport_bytes() {
    use curve25519_dalek::montgomery::MontgomeryPoint;

    let client = [1; 32];
    let server = [2; 32];
    let public = MontgomeryPoint::mul_base_clamped(server).to_bytes();
    let prologue = b"Rekindle resolver interoperability";
    let mut initiator = crate::noise_resolver::builder()
        .unwrap()
        .local_private_key(&client)
        .unwrap()
        .remote_public_key(&public)
        .unwrap()
        .fixed_ephemeral_key_for_testing_only(&[3; 32])
        .prologue(prologue)
        .unwrap()
        .build_initiator()
        .unwrap();
    let mut responder = crate::noise_resolver::builder()
        .unwrap()
        .local_private_key(&server)
        .unwrap()
        .fixed_ephemeral_key_for_testing_only(&[4; 32])
        .prologue(prologue)
        .unwrap()
        .build_responder()
        .unwrap();

    // Recorded from the original Snow default resolver with Dalek 4.1.3.
    let mut frame = [0; 256];
    let mut clear = [0; 256];
    let n = initiator.write_message(b"first", &mut frame).unwrap();
    assert_eq!(
        hex::encode(&frame[..n]),
        concat!(
            "5dfedd3b6bd47f6fa28ee15d969d5bb0ea53774d488bdaf9df1c6e0124b3ef224",
            "391bcfef3f1b0f051873c2103356110f8056ef928c4354783347c74dc7b71b7c",
            "d532576800578aa53e98c490ba24c24896b8812e2a2845a90b0779b827cabcf98af27eda0"
        )
    );
    let n = responder.read_message(&frame[..n], &mut clear).unwrap();
    assert_eq!(&clear[..n], b"first");

    let n = responder.write_message(b"second", &mut frame).unwrap();
    assert_eq!(
        hex::encode(&frame[..n]),
        "ac01b2209e86354fb853237b5de0f4fab13c7fcbf433a61c019369617fecf10bda88fdc9defa564320602ba284a17a1f2a2290a6c429"
    );
    let n = initiator.read_message(&frame[..n], &mut clear).unwrap();
    assert_eq!(&clear[..n], b"second");

    let mut transport = initiator.into_transport_mode().unwrap();
    let n = transport.write_message(b"transport", &mut frame).unwrap();
    assert_eq!(
        hex::encode(&frame[..n]),
        "628d0a12cae9ba282d599dccf4de6a5259ada7d01f07ceeeaf"
    );
}

/// Published Cacophony Noise IK vector distributed in snow's tests/vectors/cacophony.txt.
#[test]
fn cacophony_noise_ik_transcript_matches() {
    let decode = |bytes| hex::decode(bytes).unwrap();
    let prologue = decode("4a6f686e2047616c74");
    let client = decode("e61ef9919cde45dd5f82166404bd08e38bceb5dfdfded0a34c8df7ed542214d1");
    let server = decode("4a3acbfdb163dec651dfa3194dece676d437029c62a408b4c5ea9114246e4893");
    let server_public = decode("31e0303fd6418d2f8c0e78b91f22e8caed0fbe48656dcf4767e4834f701b8f62");
    let client_ephemeral =
        decode("893e28b9dc6ca8d611ab664754b8ceb7bac5117349a4439a6b0569da977c464a");
    let server_ephemeral =
        decode("bbdb4cdbd309f1a1f2e1456967fe288cadd6f712d65dc7b7793d5e63da6b375b");
    let mut initiator = crate::noise_resolver::builder()
        .unwrap()
        .local_private_key(&client)
        .unwrap()
        .remote_public_key(&server_public)
        .unwrap()
        .fixed_ephemeral_key_for_testing_only(&client_ephemeral)
        .prologue(&prologue)
        .unwrap()
        .build_initiator()
        .unwrap();
    let mut responder = crate::noise_resolver::builder()
        .unwrap()
        .local_private_key(&server)
        .unwrap()
        .fixed_ephemeral_key_for_testing_only(&server_ephemeral)
        .prologue(&prologue)
        .unwrap()
        .build_responder()
        .unwrap();

    let mut frame = [0; 256];
    let mut clear = [0; 256];
    let messages = [
        (
            "4c756477696720766f6e204d69736573",
            "ca35def5ae56cec33dc2036731ab14896bc4c75dbb07a61f879f8e3afa4c79440b03ddc7aac5123d06a1b23b71670e32e76c28239a7ca4ac8f784de7e44c1adbfc6e83fef7352a58d9d56157400c0a737b1d171ce368229c7b752ac25b8faf4eca690f6d896f543be02c996ab2b86b76",
        ),
        (
            "4d757272617920526f746862617264",
            "95ebc60d2b1fa672c1f46a8aa265ef51bfe38e7ccb39ec5be34069f144808843d9b5a8927f0ac9655ef76833bc7e5561f42e691ac8404efd6fbd6308b6a27c",
        ),
    ];
    for (index, (payload, expected)) in messages.into_iter().enumerate() {
        let (sender, recipient) = if index == 0 {
            (&mut initiator, &mut responder)
        } else {
            (&mut responder, &mut initiator)
        };
        let n = sender.write_message(&decode(payload), &mut frame).unwrap();
        assert_eq!(&frame[..n], decode(expected));
        let n = recipient.read_message(&frame[..n], &mut clear).unwrap();
        assert_eq!(&clear[..n], decode(payload));
    }
    assert_eq!(
        initiator.get_handshake_hash(),
        decode("48f3cb8bc9319da4ba1e9933991b1c4ed4034f1f126a76d3a1fbcfd7f94248d4")
    );
    let mut transport = initiator.into_transport_mode().unwrap();
    let n = transport
        .write_message(&decode("462e20412e20486179656b"), &mut frame)
        .unwrap();
    assert_eq!(
        &frame[..n],
        decode("2c256ed08fcd08c2980f954ee4beaccb61c9581340f5dd2fd1cf3b")
    );
}
