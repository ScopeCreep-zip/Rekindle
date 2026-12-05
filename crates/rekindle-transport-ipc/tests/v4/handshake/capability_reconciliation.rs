use rekindle_transport_ipc::fixture::Handshake;
use rekindle_transport_ipc::v4::codec::aead::AeadAlgorithm;
use rekindle_transport_ipc::v4::session::handshake::{HandshakeConfig, HandshakeError};
use rekindle_transport_ipc::v4::wire::capability::CapabilityBits;
use rekindle_transport_ipc::v4::wire::clearance::Clearance;

fn caps(capabilities: CapabilityBits) -> HandshakeConfig {
    HandshakeConfig::new(capabilities, Clearance::Internal)
}

#[tokio::test]
async fn the_active_set_is_the_intersection_on_both_sides() {
    let dialler = CapabilityBits::MANDATORY_V1 | CapabilityBits::SHARED_ARENA | CapabilityBits::DEDUP_CACHE;
    let listener = CapabilityBits::MANDATORY_V1 | CapabilityBits::SHARED_ARENA;
    let (d, l) = Handshake::new(caps(dialler), caps(listener)).run().await.established();
    assert_eq!(d.active_capabilities, listener);
    assert_eq!(l.active_capabilities, listener);
}

#[tokio::test]
async fn an_optional_bit_is_active_only_when_both_advertise_it() {
    let with = CapabilityBits::MANDATORY_V1 | CapabilityBits::QUIESCENCE;
    let (d, _) = Handshake::new(caps(with), caps(CapabilityBits::MANDATORY_V1)).run().await.established();
    assert!(!d.active_capabilities.contains(CapabilityBits::QUIESCENCE));
    let (d, _) = Handshake::new(caps(with), caps(with)).run().await.established();
    assert!(d.active_capabilities.contains(CapabilityBits::QUIESCENCE));
}

#[tokio::test]
async fn a_missing_mandatory_bit_is_refused_by_the_listener_naming_it() {
    let lacking = CapabilityBits::MANDATORY_V1 & !CapabilityBits::AUDIT_CHAIN;
    let (d, l) = Handshake::new(caps(CapabilityBits::MANDATORY_V1), caps(lacking)).run().await.answered();
    assert!(
        matches!(l, Err(HandshakeError::CapabilityMismatch { missing }) if missing == CapabilityBits::AUDIT_CHAIN),
        "{l:?}"
    );
    // The listener closes without HELLO_ACK.
    assert!(matches!(&d, Err(HandshakeError::Substrate(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof), "{d:?}");
}

#[tokio::test]
async fn unknown_bits_are_ignored() {
    let unknown = CapabilityBits::MANDATORY_V1 | CapabilityBits::from_bits_retain(1 << 50);
    let (d, _) = Handshake::new(caps(unknown), caps(CapabilityBits::MANDATORY_V1)).run().await.established();
    assert_eq!(d.active_capabilities, CapabilityBits::MANDATORY_V1);
}

/// Which AEGIS variant the cached runtime probe picks depends on the CPU;
/// the contract is an AEGIS variant both sides agree on.
#[tokio::test]
async fn both_sides_agree_on_aegis_when_both_advertise_it() {
    let aegis = CapabilityBits::MANDATORY_V1 | CapabilityBits::AEAD_AEGIS128L;
    let (d, l) = Handshake::new(caps(aegis), caps(aegis)).run().await.established();
    assert_eq!(d.agreed_aead, l.agreed_aead);
    assert!(matches!(d.agreed_aead, AeadAlgorithm::Aegis128L | AeadAlgorithm::Aegis128X2), "{:?}", d.agreed_aead);
}

#[tokio::test]
async fn without_aegis_the_session_uses_aes_256_gcm() {
    let (d, l) = Handshake::new(caps(CapabilityBits::MANDATORY_V1), caps(CapabilityBits::MANDATORY_V1))
        .run()
        .await
        .established();
    assert_eq!((d.agreed_aead, l.agreed_aead), (AeadAlgorithm::Aes256Gcm, AeadAlgorithm::Aes256Gcm));
}

#[tokio::test]
async fn the_listeners_preference_is_honoured_and_fips_overrides_it() {
    let aegis = CapabilityBits::MANDATORY_V1 | CapabilityBits::AEAD_AEGIS128L;
    let prefer_x2 = caps(aegis).with_preferred_aead(AeadAlgorithm::Aegis128X2);
    let (d, _) = Handshake::new(caps(aegis), prefer_x2).run().await.established();
    assert_eq!(d.agreed_aead, AeadAlgorithm::Aegis128X2);

    let fips = aegis | CapabilityBits::FIPS_MODE;
    let prefer_l = caps(fips).with_preferred_aead(AeadAlgorithm::Aegis128L);
    let (d, l) = Handshake::new(caps(fips), prefer_l).run().await.established();
    assert_eq!((d.agreed_aead, l.agreed_aead), (AeadAlgorithm::Aes256Gcm, AeadAlgorithm::Aes256Gcm));
}
