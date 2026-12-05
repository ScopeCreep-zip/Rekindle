use rekindle_transport_ipc::fixture::Handshake;
use rekindle_transport_ipc::v4::session::handshake::HandshakeConfig;
use rekindle_transport_ipc::v4::wire::capability::CapabilityBits;
use rekindle_transport_ipc::v4::wire::clearance::Clearance;

/// The clearance both sides agree when the dialler proposes `dialler` and
/// the listener allows `listener` (admission ceiling TopSecret).
async fn agreed(dialler: Clearance, listener: Clearance) -> Clearance {
    let config = |clearance| HandshakeConfig::new(CapabilityBits::MANDATORY_V1, clearance);
    let (d, l) = Handshake::new(config(dialler), config(listener)).run().await.established();
    assert_eq!(d.agreed_clearance, l.agreed_clearance);
    d.agreed_clearance
}

#[tokio::test]
async fn the_agreed_clearance_is_the_lower_of_both() {
    for (dialler, listener, expected) in [
        (Clearance::Confidential, Clearance::Internal, Clearance::Internal),
        (Clearance::Internal, Clearance::Internal, Clearance::Internal),
        (Clearance::Secret, Clearance::Public, Clearance::Public),
        (Clearance::Public, Clearance::TopSecret, Clearance::Public),
        (Clearance::Unclassified, Clearance::TopSecret, Clearance::Unclassified),
    ] {
        assert_eq!(agreed(dialler, listener).await, expected, "{dialler:?} / {listener:?}");
    }
}
