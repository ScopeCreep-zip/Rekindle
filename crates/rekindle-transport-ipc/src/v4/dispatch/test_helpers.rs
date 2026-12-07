//! Test helpers for dispatch and handler tests.
//!
//! SSOT for test state construction and bulk delivery assertions.
//! When delivery internals change, these helpers change — not 40 test files.
//!
//! Under the lane-sharded architecture, tests construct per-lane state
//! structs (DataState, ControlState, etc.) and call handlers with
//! explicit parameters — the same way dispatch/inbound.rs does.

use std::sync::Arc;

use crate::v4::codec::envelope::EnvelopeInfo;
use crate::v4::codec::header::StreamHeaderInfo;
use crate::v4::config::SessionConfig;
use crate::v4::crypto::keys::{DerivedKeys, EpochSecret};
use crate::v4::bulk::send::InFlight;
use crate::v4::codec::aead::AeadAlgorithm;
use crate::v4::handlers::channel::rotate::KeyRotation;
use crate::v4::io::control_loop::audit_merge::ChainInput;
use crate::v4::io::control_loop::lane::state::{
    AuditState, ControlState, DataState, HandoffState,
};
use crate::v4::io::control_loop::shared_state::{SharedAuditLinks, SharedSessionState, SessionStateHandle};
use crate::v4::io::epoch_gate::{epoch_gate, EpochGate};
use crate::fixture::MockRouter;
use crate::v4::router::ConnectionInfo;
use crate::v4::session::handshake::{build_encoder_decoder, HandshakeResult};
use crate::v4::session::SessionRole;
use crate::v4::io::control_loop::BulkDataSignal;
use crate::v4::wire::capability::CapabilityBits;
use crate::v4::wire::clearance::Clearance;
use crate::v4::wire::constants::WIRE_VERSION;
use crate::v4::wire::frame_class::FrameClass;
use crate::v4::wire::frame_kind::{
    AuditKind, ChannelKind, DatagramKind, HandoffKind, StreamKind,
};
use crate::v4::wire::lane::Lane;

// ── Handshake result factory ────────────────────────────────────

pub fn default_handshake_result(clearance: Clearance) -> HandshakeResult {
    let secret = EpochSecret::new([0xCC; 32]);
    let keys = DerivedKeys::derive(&secret);
    let (encoder, decoder) = build_encoder_decoder(&keys, AeadAlgorithm::Aes256Gcm, SessionRole::Dialler)
        .expect("AES-256-GCM init must succeed");
    HandshakeResult {
        session_id: uuid::Uuid::from_u128(1),
        local_peer_id: [0xAA; 32],
        remote_peer_id: [0xBB; 32],
        principal: None,
        holds: crate::v4::session::admission::Holds::default(),
        agreed_clearance: clearance,
        active_capabilities: CapabilityBits::MANDATORY_V1
            | CapabilityBits::RESUME
            | CapabilityBits::SHARED_ARENA,
        agreed_aead: AeadAlgorithm::Aes256Gcm,
        class: crate::v4::bulk::Class::default(),
        handshake_hash: [0xCC; 32],
        secret,
        keys,
        encoder,
        decoder,
    }
}

// ── Per-lane state factories ────────────────────────────────────

/// A Data lane state, and the application's end of its bulk channel.
pub fn make_test_data_state() -> (DataState, tokio::sync::mpsc::UnboundedReceiver<BulkDataSignal>) {
    make_test_data_state_with_config(SessionConfig::default())
}

/// A Data lane state under `config`, and the application's end of its
/// bulk channel. What it sends the audit chains is dropped: a test of
/// that holds the chains' end itself.
pub fn make_test_data_state_with_config(config: SessionConfig) -> (DataState, tokio::sync::mpsc::UnboundedReceiver<BulkDataSignal>) {
    let (deliveries, delivered) = tokio::sync::mpsc::unbounded_channel();
    let (chains, _) = tokio::sync::mpsc::channel(config.queues.links());
    let state = DataState::new(
        InFlight::default().granter(),
        deliveries,
        Arc::new(SharedAuditLinks::new([0xCC; 32])),
        chains,
        crate::v4::stream::resume::Session { peer: [0xBB; 32], id: uuid::Uuid::from_u128(1), clearance: Clearance::Internal },
        CapabilityBits::MANDATORY_V1,
        Arc::new(config),
        crate::v4::handlers::stream::transfer::Bodies::default(),
    );
    (state, delivered)
}

/// What a test holds of a Control lane state's other ends: what it sends
/// the audit chains, and the read task's side of its rotations.
pub struct ControlEnds {
    pub chains: tokio::sync::mpsc::Receiver<ChainInput>,
    pub epoch_gate: EpochGate,
}

/// A Control lane state in `role` for the session `shared` is the state
/// of, whose first key epoch derives from `secret`.
pub fn make_test_control_state(shared: &SessionStateHandle, role: SessionRole, secret: [u8; 32]) -> (ControlState, ControlEnds) {
    let config = SessionConfig::default();
    let (chains_tx, chains) = tokio::sync::mpsc::channel(config.queues.links());
    let (installer, epoch_gate) = epoch_gate(crate::v4::io::wake::ReadWake::new().expect("a test has descriptors for a wake"));
    let state = ControlState::new(
        KeyRotation::new(
            EpochSecret::new(secret),
            role,
            AeadAlgorithm::Aes256Gcm,
            Arc::clone(shared),
            chains_tx.clone(),
            installer,
            config.deadlines.rotation_commit,
        ),
        crate::v4::handlers::channel::subscribe::PeerInterest::new(config.max_subscriptions),
        // No connection takes what is queued: an answer given finds the
        // session ended.
        crate::v4::wire::outbound::OutboundSender::queue(config.queues.outbound_bytes, config.queues.outbound_reserve_bytes).0.into(),
        crate::v4::handlers::stream::transfer::Bodies::default(),
        Arc::new(SharedAuditLinks::new([0xCC; 32])),
        chains_tx,
        Clearance::Internal,
        Arc::new(config),
    );
    (state, ControlEnds { chains, epoch_gate })
}

pub fn make_test_shared_state() -> SessionStateHandle {
    Arc::new(parking_lot::RwLock::new(SharedSessionState {
        session_state: crate::v4::session::state::SessionState::Established,
    }))
}

pub fn make_test_connection_info() -> ConnectionInfo {
    ConnectionInfo {
        conn_id: 1,
        session_id: uuid::Uuid::from_u128(1),
        peer_id: [0xBB; 32],
        principal: None,
        peer_credentials: crate::v4::socket::PeerCredentials { pid: Some(100), uid: 1000 },
        clearance: Clearance::Internal,
        capabilities: CapabilityBits::MANDATORY_V1,
    }
}

pub fn make_test_audit_state() -> (AuditState, tokio::sync::mpsc::Receiver<ChainInput>) {
    let config = SessionConfig::default();
    let (chains, chains_rx) = tokio::sync::mpsc::channel(config.queues.links());
    (AuditState { chains }, chains_rx)
}

pub fn make_test_handoff_state() -> HandoffState {
    HandoffState {
        #[cfg(target_os = "linux")]
        offered: Vec::new(),
        #[cfg(target_os = "linux")]
        imported: Vec::new(),
        #[cfg(target_os = "linux")]
        proved: Vec::new(),
        #[cfg(target_os = "linux")]
        sidechannel: None,
        #[cfg(target_os = "linux")]
        pending_arena_fds: None,
        conn_id: 1,
    }
}

pub fn assert_no_router_deliveries(router: &MockRouter) {
    assert_eq!(router.requests.lock().len(), 0, "unexpected request");
    assert_eq!(router.notifications.lock().len(), 0, "unexpected notification");
    assert_eq!(router.publishes.lock().len(), 0, "unexpected publish");
    assert_eq!(router.replies.lock().len(), 0, "unexpected reply");
    assert_eq!(router.rejects.lock().len(), 0, "unexpected reject");
    assert_eq!(router.bulk_completes.lock().len(), 0, "unexpected bulk complete");
    assert_eq!(router.bulk_failures.lock().len(), 0, "unexpected bulk failure");
    assert_eq!(router.bulk_acknowledgements.lock().len(), 0, "unexpected bulk acknowledgement");
    assert_eq!(router.bulk_refusals.lock().len(), 0, "unexpected bulk refusal");
    assert_eq!(router.bulk_chunks.lock().len(), 0, "unexpected bulk chunk");
}

// ── Wire format test helpers ────────────────────────────────────

pub fn test_envelope(lane: Lane) -> EnvelopeInfo {
    EnvelopeInfo {
        wire_version: WIRE_VERSION,
        lane, flags: 0, body_len: 100, session_seq: 1,
    }
}

pub fn test_stream_header(kind: StreamKind) -> StreamHeaderInfo {
    StreamHeaderInfo {
        frame_class: FrameClass::Stream,
        frame_kind: kind,
        stream_id: 0, chunk_index: 0, nonce: 0,
    }
}

pub fn make_minimal_channel_payload(kind: ChannelKind) -> Vec<u8> {
    vec![FrameClass::Channel as u8, kind as u8, 0, 0]
}

pub fn make_minimal_stream_payload(kind: StreamKind) -> Vec<u8> {
    vec![FrameClass::Stream as u8, kind as u8, 0, 0]
}

pub fn make_minimal_datagram_payload(kind: DatagramKind) -> Vec<u8> {
    vec![FrameClass::Datagram as u8, kind as u8, 0, 0]
}

pub fn make_minimal_audit_payload(kind: AuditKind) -> Vec<u8> {
    vec![FrameClass::Audit as u8, kind as u8, 0, 0]
}

pub fn make_minimal_handoff_payload(kind: HandoffKind) -> Vec<u8> {
    vec![FrameClass::Handoff as u8, kind as u8, 0, 0]
}
