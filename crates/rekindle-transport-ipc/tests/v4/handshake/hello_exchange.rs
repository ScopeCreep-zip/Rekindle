use rekindle_transport_ipc::fixture::Handshake;
use rekindle_transport_ipc::v4::codec::envelope::{build_envelope, parse_envelope, EnvelopeError, EnvelopeInfo};
use rekindle_transport_ipc::v4::crypto::noise::generate_keypair;
use rekindle_transport_ipc::v4::session::admission::peer_id_of;
use rekindle_transport_ipc::v4::session::handshake::HandshakeConfig;
use rekindle_transport_ipc::v4::wire::constants::WIRE_VERSION;
use rekindle_transport_ipc::v4::wire::lane::Lane;

use super::all_keys;

#[tokio::test]
async fn both_sides_agree_on_the_session() {
    let dialler = generate_keypair().unwrap();
    let dialler_id = peer_id_of(&dialler.public);
    let (d, l) = Handshake::new(HandshakeConfig::default(), HandshakeConfig::default())
        .dialler_keypair(dialler)
        .run()
        .await
        .established();
    assert_ne!(d.handshake_hash, [0; 32]);
    assert_eq!(d.handshake_hash, l.handshake_hash);
    assert_eq!(d.session_id, l.session_id);
    assert_eq!(all_keys(&d.keys), all_keys(&l.keys));
    assert_eq!(l.remote_peer_id, dialler_id);
    assert_eq!(d.local_peer_id, dialler_id);
    assert_eq!(d.remote_peer_id, l.local_peer_id);
}

#[tokio::test]
async fn an_envelope_sealed_by_one_side_verifies_on_the_other_in_its_direction_only() {
    let (d, l) = Handshake::new(HandshakeConfig::default(), HandshakeConfig::default())
        .run()
        .await
        .established();
    let info = EnvelopeInfo { wire_version: WIRE_VERSION, lane: Lane::Control, flags: 0, body_len: 100, session_seq: 1 };
    let envelope = build_envelope(&info, &d.keys.envelope_d2l);
    assert_eq!(parse_envelope(&envelope, &l.keys.envelope_d2l).unwrap(), info);
    assert!(matches!(parse_envelope(&envelope, &l.keys.envelope_l2d), Err(EnvelopeError::MacFailed)));
}
