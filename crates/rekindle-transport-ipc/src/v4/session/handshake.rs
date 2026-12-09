//! Noise IK handshake with encrypted CHANNEL_HELLO exchange,
//! capability/clearance reconciliation, AEAD algorithm negotiation,
//! and construction of ready-to-use FrameEncoder + FrameDecoder.
//!
//! The handshake is the SINGLE SOURCE OF TRUTH for:
//! - Key direction assignment (dialler=d2l outbound, listener=l2d outbound)
//! - AEAD algorithm selection (runtime probe: fastest of AEGIS-128X2/128L, FIPS→AES-256-GCM)
//! - FrameCipher construction with direction_id baked in
//! - FrameEncoder/FrameDecoder construction with correct keys
//!
//! Downstream consumers receive `HandshakeResult` containing ready-to-use
//! encoder and decoder. They never touch a key, direction_id, or algorithm
//! enum. When the handshake changes, zero downstream files change.
//!
//! The handshake has three phases:
//! 1. Noise IK msg1/msg2 exchange (key agreement + mutual authentication)
//! 2. Encrypted CHANNEL_HELLO/HELLO_ACK exchange (via Noise stateless transport)
//! 3. Capability + clearance reconciliation, AEAD algorithm selection, key derivation
//!
//! After phase 3, the Noise transport state is dropped. The session's first
//! epoch secret derives from the handshake's two raw transport keys, salted
//! with its hash (`EpochSecret::of_handshake`); every frame after it is
//! sealed under keys derived from an epoch secret.

use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use rekindle_aead::BulkAead as _;
use crate::v4::bulk::Class;
use crate::v4::codec::aead::{AeadAlgorithm, AeadError};
use crate::v4::codec::channel::{hello, hello_ack};
use crate::v4::crypto::keys::{DerivedKeys, EpochSecret};
use crate::v4::crypto::noise::{
    build_initiator, build_responder, NoiseError, NoiseSuite, StaticKeypair,
};
use crate::v4::session::admission::{
    peer_id_of, AdmissionRequest, Holds, PeerAdmission, PeerPair, Refusal,
};
use crate::v4::socket::PeerCredentials;
use crate::v4::session::SessionRole;
use crate::v4::io::decode::FrameDecoder;
use crate::v4::io::encode::{EpochKeys, FrameEncoder};
use crate::v4::wire::capability::CapabilityBits;
use crate::v4::wire::clearance::Clearance;
use crate::v4::wire::constants::WIRE_VERSION;

/// Configuration for one side of a handshake.
///
/// Construct via [`HandshakeConfig::new`] or [`HandshakeConfig::default`],
/// then use the builder methods to customize. New fields added in future
/// versions will have defaults — existing code is not broken.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct HandshakeConfig {
    pub capabilities: CapabilityBits,
    pub clearance: Clearance,
    /// The AEAD a listener selects in place of its runtime probe; FIPS
    /// mode overrides it. `None` leaves the choice to the probe.
    pub preferred_aead: Option<AeadAlgorithm>,
    /// The users a dialler accepts a listener running as, checked on the
    /// listener's kernel credentials (`socket::PeerCredentials`) before
    /// msg1 is written: a process that bound the socket path as another
    /// user receives nothing from the dialler. Default:
    /// [`ListenerUid::Same`].
    pub listener_uid: ListenerUid,
    /// The class of traffic this end's session carries: a dialler's
    /// own, and a listener's for a dialler its admission policy names no
    /// class for (`session::admission`). Each end's class orders its own
    /// bulk buffers and workers; it is not sent to the peer.
    pub class: Class,
    /// How long the whole handshake may take, from the first message to
    /// the last. Default: [`HANDSHAKE_DEADLINE`].
    pub deadline: std::time::Duration,
    /// The Noise protocol this end handshakes under: a listener's for
    /// every dialler, a dialler's the one its listener states. Ends under
    /// different suites do not complete a handshake. Default:
    /// `NoiseSuite::default()`.
    pub noise: NoiseSuite,
}

/// How long a handshake may take unless its configuration says otherwise:
/// two round trips on a local socket and the listener's admission
/// decision, on a machine however loaded.
pub const HANDSHAKE_DEADLINE: std::time::Duration = std::time::Duration::from_secs(5);

/// The users a dialler accepts a listener running as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ListenerUid {
    /// The dialler's own user.
    #[default]
    Same,
    /// Exactly this uid (a system service the dialler's user reaches).
    Is(u32),
    /// Any user: the listener's Noise key alone identifies it.
    Any,
}

impl ListenerUid {
    /// Whether a listener with `listener` credentials is accepted by a
    /// dialler with `local` credentials.
    #[must_use]
    pub fn admits(self, local: PeerCredentials, listener: PeerCredentials) -> bool {
        match self {
            Self::Same => listener.uid == local.uid,
            Self::Is(uid) => listener.uid == uid,
            Self::Any => true,
        }
    }
}

impl HandshakeConfig {
    /// Create with explicit capabilities and clearance. All other fields
    /// are set to their defaults.
    pub fn new(capabilities: CapabilityBits, clearance: Clearance) -> Self {
        Self {
            capabilities,
            clearance,
            preferred_aead: None,
            listener_uid: ListenerUid::Same,
            class: Class::default(),
            deadline: HANDSHAKE_DEADLINE,
            noise: NoiseSuite::default(),
        }
    }

    /// Set the Noise protocol this end handshakes under.
    #[must_use]
    pub fn with_noise(mut self, noise: NoiseSuite) -> Self {
        self.noise = noise;
        self
    }

    /// Set the class of traffic this end's session carries.
    #[must_use]
    pub fn with_class(mut self, class: Class) -> Self {
        self.class = class;
        self
    }

    /// Set how long the handshake may take.
    #[must_use]
    pub fn with_deadline(mut self, deadline: std::time::Duration) -> Self {
        self.deadline = deadline;
        self
    }

    /// Set the preferred AEAD algorithm.
    #[must_use]
    pub fn with_preferred_aead(mut self, aead: AeadAlgorithm) -> Self {
        self.preferred_aead = Some(aead);
        self
    }

    /// Set the users a dialler accepts a listener running as.
    #[must_use]
    pub fn with_listener_uid(mut self, listener_uid: ListenerUid) -> Self {
        self.listener_uid = listener_uid;
        self
    }
}

impl Default for HandshakeConfig {
    fn default() -> Self {
        Self::new(CapabilityBits::MANDATORY_V1, Clearance::Internal)
    }
}

/// Successful handshake result.
///
/// Contains everything needed to run a session — including ready-to-use
/// `FrameEncoder` and `FrameDecoder` with correct direction, keys, and
/// algorithm baked in. Consumers never construct ciphers or select directions.
///
/// NOT Clone — encoder/decoder hold AtomicU64 counters and Arc<dyn BulkAead>.
/// Test helpers that need the result's fields should read them before moving
/// the encoder/decoder into tasks.
pub struct HandshakeResult {
    pub session_id: uuid::Uuid,
    /// This peer's id: [`peer_id_of`] its static public key.
    pub local_peer_id: [u8; 32],
    /// The remote peer's id: [`peer_id_of`] the static key Noise
    /// authenticated for it, never a value the peer declares.
    pub remote_peer_id: [u8; 32],
    /// The name the listener's admission policy knows the dialler by
    /// (listener side only; `None` on the dialler and for an unnamed peer).
    pub principal: Option<Arc<str>>,
    /// The quota slots the admission took (listener side only): kept for
    /// the session's life, released when they are dropped.
    pub holds: Holds,
    pub active_capabilities: CapabilityBits,
    pub agreed_clearance: Clearance,
    pub agreed_aead: AeadAlgorithm,
    /// The class of traffic this end's session carries: the dialler's
    /// own; on the listener, the one its admission named for the dialler,
    /// or its configured one.
    pub class: Class,
    /// The Noise transcript hash: both ends' proof they ran the same
    /// handshake, and the audit chains' first anchor. Not a secret.
    pub handshake_hash: [u8; 32],
    /// The first key epoch's secret; a key rotation derives the next from
    /// it.
    pub secret: EpochSecret,
    /// The first epoch's keys, derived from `secret`: the audit chains'
    /// keys and the handoff key (the encoder and decoder hold their own).
    pub keys: DerivedKeys,
    /// Outbound encoder with correct direction + algorithm.
    /// Server: l2d keys, DIRECTION_ID_L2D. Client: d2l keys, DIRECTION_ID_D2L.
    pub encoder: FrameEncoder,
    /// Inbound decoder with correct direction + algorithm.
    /// Server: d2l keys, DIRECTION_ID_D2L. Client: l2d keys, DIRECTION_ID_L2D.
    pub decoder: FrameDecoder,
}

// HandshakeResult needs Debug for tracing/error messages but encoder/decoder
// don't implement Debug, so we implement it manually.
impl std::fmt::Debug for HandshakeResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HandshakeResult")
            .field("session_id", &self.session_id)
            .field("active_capabilities", &self.active_capabilities)
            .field("agreed_clearance", &self.agreed_clearance)
            .field("agreed_aead", &self.agreed_aead)
            .field("class", &self.class)
            .field("principal", &self.principal)
            .field("holds", &self.holds.len())
            .finish_non_exhaustive()
    }
}

/// Named handshake failures.
#[derive(Debug)]
pub enum HandshakeError {
    Timeout,
    /// The Noise handshake state could not be built from this end's keys.
    NoiseSetup(NoiseError),
    /// Noise refused a handshake message at `step`: a peer holding another
    /// key, a tampered message, a different prologue.
    Noise { step: &'static str, source: snow::Error },
    /// A handshake message's length prefix exceeds a Noise message.
    NoiseMessageTooLarge { len: usize },
    /// Noise authenticated no 32-byte static key for the remote peer.
    RemoteStaticMissing,
    CapabilityMismatch { missing: CapabilityBits },
    /// The listener's admission policy holds no registration for the
    /// dialler's key and admits no unregistered key.
    PeerUnregistered,
    /// The dialler does not run as a user the listener admits.
    PeerUidDisallowed,
    /// The registration of the dialler's key expired.
    PeerKeyExpired,
    /// The dialler already holds as many sessions as its quota allows.
    PeerQuotaExhausted,
    /// The listener agreed a clearance above the one the dialler proposed.
    PeerClearanceMismatch,
    /// A HELLO or HELLO_ACK names a peer id other than [`peer_id_of`] the
    /// static key Noise authenticated for that peer.
    PeerKeyMismatch,
    TranscriptMismatch,
    /// The peer's HELLO or HELLO_ACK names another wire version.
    WireVersionUnsupported,
    /// The peer's HELLO or HELLO_ACK does not decode.
    Malformed(crate::v4::codec::CodecError),
    /// The connection's kernel credentials could not be read or bound into
    /// the prologue (`FailureCode::HandshakeInvalidCredentials`).
    InvalidCredentials(CredentialError),
    /// The stream failed under the handshake (an end-of-stream read is the
    /// dialler's view of a listener closing without answering).
    Substrate(std::io::Error),
    /// A session cipher's key could not be set up.
    CipherInitFailed(AeadError),
}

impl From<AeadError> for HandshakeError {
    fn from(error: AeadError) -> Self {
        Self::CipherInitFailed(error)
    }
}

impl HandshakeError {
    /// The wire's failure code for this failure.
    #[must_use]
    pub fn code(&self) -> crate::v4::wire::failure::FailureCode {
        use crate::v4::wire::failure::FailureCode;
        match self {
            Self::Timeout => FailureCode::HandshakeTimeout,
            Self::NoiseSetup(_) | Self::Noise { .. } | Self::NoiseMessageTooLarge { .. } | Self::RemoteStaticMissing => {
                FailureCode::HandshakeNoiseFailed
            }
            Self::CapabilityMismatch { .. } => FailureCode::CapabilityMismatch,
            Self::PeerUnregistered => FailureCode::PeerUnregistered,
            Self::PeerUidDisallowed => FailureCode::PeerUidDisallowed,
            Self::PeerKeyExpired => FailureCode::PeerKeyExpired,
            Self::PeerQuotaExhausted => FailureCode::PeerQuotaExhausted,
            Self::PeerClearanceMismatch => FailureCode::PeerClearanceMismatch,
            Self::PeerKeyMismatch => FailureCode::PeerKeyMismatch,
            Self::TranscriptMismatch => FailureCode::HandshakeTranscriptMismatch,
            Self::WireVersionUnsupported => FailureCode::WireVersionUnsupported,
            Self::Malformed(_) => FailureCode::FrameMalformed,
            Self::InvalidCredentials(_) => FailureCode::HandshakeInvalidCredentials,
            Self::CipherInitFailed(_) => FailureCode::HandshakeCipherInitFailed,
            Self::Substrate(error) => FailureCode::of_io(error.kind()),
        }
    }
}

/// Why a connection's credentials were refused.
#[derive(Debug)]
pub enum CredentialError {
    /// The kernel did not report the peer's credentials.
    Unavailable(crate::v4::socket::SocketError),
    /// The credentials cannot be bound into the prologue.
    Prologue(crate::v4::crypto::noise::PrologueError),
}

impl std::fmt::Display for CredentialError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unavailable(_) => f.write_str("peer credentials unavailable"),
            Self::Prologue(_) => f.write_str("credentials cannot be bound into the prologue"),
        }
    }
}

impl std::error::Error for CredentialError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Unavailable(e) => Some(e),
            Self::Prologue(e) => Some(e),
        }
    }
}

impl std::fmt::Display for HandshakeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Timeout => f.write_str("handshake timed out"),
            Self::NoiseSetup(_) => f.write_str("noise handshake could not be set up"),
            Self::Noise { step, .. } => write!(f, "noise handshake failed at {step}"),
            Self::NoiseMessageTooLarge { len } => write!(f, "noise message of {len} bytes exceeds {MAX_NOISE_MESSAGE}"),
            Self::RemoteStaticMissing => f.write_str("noise authenticated no remote static key"),
            Self::CapabilityMismatch { missing } => write!(f, "mandatory capabilities missing: {missing:?}"),
            Self::PeerUnregistered => f.write_str("peer key is not registered"),
            Self::PeerUidDisallowed => f.write_str("peer user is not admitted"),
            Self::PeerKeyExpired => f.write_str("peer key registration expired"),
            Self::PeerQuotaExhausted => f.write_str("peer session quota exhausted"),
            Self::PeerClearanceMismatch => f.write_str("listener agreed a clearance above the proposal"),
            Self::PeerKeyMismatch => f.write_str("hello names a peer other than the authenticated key"),
            Self::TranscriptMismatch => f.write_str("handshake transcripts differ"),
            Self::WireVersionUnsupported => f.write_str("peer speaks another wire version"),
            Self::Malformed(e) => write!(f, "malformed hello: {e}"),
            Self::InvalidCredentials(_) => f.write_str("connection credentials refused"),
            Self::Substrate(_) => f.write_str("stream failed during the handshake"),
            Self::CipherInitFailed(_) => f.write_str("session cipher could not be set up"),
        }
    }
}

impl std::error::Error for HandshakeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidCredentials(e) => Some(e),
            Self::Substrate(e) => Some(e),
            Self::Malformed(e) => Some(e),
            Self::CipherInitFailed(e) => Some(e),
            Self::NoiseSetup(e) => Some(e),
            Self::Noise { source, .. } => Some(source),
            Self::Timeout
            | Self::NoiseMessageTooLarge { .. }
            | Self::RemoteStaticMissing
            | Self::CapabilityMismatch { .. }
            | Self::PeerUnregistered
            | Self::PeerUidDisallowed
            | Self::PeerKeyExpired
            | Self::PeerQuotaExhausted
            | Self::PeerClearanceMismatch
            | Self::PeerKeyMismatch
            | Self::TranscriptMismatch
            | Self::WireVersionUnsupported => None,
        }
    }
}

/// The longest Noise message.
const MAX_NOISE_MESSAGE: usize = 65535;

/// A Noise refusal at `step`.
fn noise(step: &'static str) -> impl FnOnce(snow::Error) -> HandshakeError {
    move |source| HandshakeError::Noise { step, source }
}

/// What a finished Noise handshake gives the session: its transcript hash,
/// the first epoch's secret (from the handshake's key agreement, never the
/// hash), and the transport that seals the HELLO exchange.
struct Agreed {
    hash: [u8; 32],
    secret: EpochSecret,
    transport: snow::StatelessTransportState,
}

impl Agreed {
    fn of(mut hs: snow::HandshakeState) -> Result<Self, HandshakeError> {
        let hash: [u8; 32] = hs.get_handshake_hash().try_into().expect("the hash of every NoiseSuite is 32 bytes");
        let split = zeroize::Zeroizing::new(hs.dangerously_get_raw_split());
        let secret = EpochSecret::of_handshake(&split, &hash);
        let transport = hs.into_stateless_transport_mode().map_err(noise("transport mode"))?;
        Ok(Self { hash, secret, transport })
    }
}

/// The peer's kernel credentials on `stream`, and the prologue binding them
/// with this end's `local` credentials, as both ends build it.
///
/// # Errors
///
/// `InvalidCredentials` when the credentials are unavailable or cannot be
/// bound.
pub fn bind_credentials(
    stream: &tokio::net::UnixStream,
    local: PeerCredentials,
) -> Result<(PeerCredentials, Vec<u8>), HandshakeError> {
    let peer = crate::v4::socket::extract_ucred(stream)
        .map_err(|e| HandshakeError::InvalidCredentials(CredentialError::Unavailable(e)))?;
    let prologue = crate::v4::crypto::noise::build_prologue(local, peer)
        .map_err(|e| HandshakeError::InvalidCredentials(CredentialError::Prologue(e)))?;
    Ok((peer, prologue))
}

impl From<NoiseError> for HandshakeError {
    fn from(e: NoiseError) -> Self {
        Self::NoiseSetup(e)
    }
}

impl From<std::io::Error> for HandshakeError {
    fn from(e: std::io::Error) -> Self {
        Self::Substrate(e)
    }
}

impl From<Refusal> for HandshakeError {
    fn from(refusal: Refusal) -> Self {
        match refusal {
            Refusal::Unregistered => Self::PeerUnregistered,
            Refusal::UidDisallowed => Self::PeerUidDisallowed,
            Refusal::Expired => Self::PeerKeyExpired,
            Refusal::QuotaExhausted => Self::PeerQuotaExhausted,
        }
    }
}

/// The 32-byte static public key Noise authenticated for the remote peer.
fn remote_static_key(hs: &snow::HandshakeState) -> Result<[u8; 32], HandshakeError> {
    hs.get_remote_static()
        .and_then(|key| <[u8; 32]>::try_from(key).ok())
        .ok_or(HandshakeError::RemoteStaticMissing)
}

// ── AEAD algorithm negotiation ──────────────────────────────────

/// The AEAD a listener selects for a session with `active` capabilities.
///
/// FIPS mode forces AES-256-GCM. Otherwise, with AEGIS active, the
/// listener's `preferred` algorithm is used, or without one the faster
/// AEGIS variant on this CPU ([`probe_best_aegis`]). Without AEGIS, or
/// with AES-256-GCM preferred, the session uses AES-256-GCM.
fn negotiate_aead(active: CapabilityBits, preferred: Option<AeadAlgorithm>) -> AeadAlgorithm {
    if active.contains(CapabilityBits::FIPS_MODE) {
        return AeadAlgorithm::Aes256Gcm;
    }
    match (preferred, active.contains(CapabilityBits::AEAD_AEGIS128L)) {
        (Some(AeadAlgorithm::Aes256Gcm), _) | (_, false) => AeadAlgorithm::Aes256Gcm,
        (Some(aegis @ (AeadAlgorithm::Aegis128L | AeadAlgorithm::Aegis128X2)), true) => aegis,
        (None, true) => probe_best_aegis(),
    }
}

/// The faster of AEGIS-128L and AEGIS-128X2 on this CPU, measured once per
/// process. X2, the 2-way parallel variant, gains from VAES; on a CPU with
/// one AES execution port its doubled rounds serialize and 128L is faster.
fn probe_best_aegis() -> AeadAlgorithm {
    use std::sync::OnceLock;
    static BEST: OnceLock<AeadAlgorithm> = OnceLock::new();
    *BEST.get_or_init(|| {
        let key_128l = rekindle_aead::aegis128l::Aegis128LKey::new(&[0x42; 16]);
        let key_x2 = rekindle_aead::aegis128x2::Aegis128X2Key::new(&[0x42; 16]);

        // Probe at 64 KiB — the production chunk AEAD size.
        let probe_data = vec![0xAB; 65536];
        let nonce_l = key_128l.build_nonce(0);
        let nonce_x2 = key_x2.build_nonce(0);
        let aad = [0u8; 64];

        // Warmup: 4 rounds each to stabilize CPU frequency + fill caches.
        for _ in 0..4 {
            let mut ct = vec![0u8; probe_data.len()];
            let mut tag = [0u8; 16];
            let _ = key_128l.seal_detached(&nonce_l, &aad, &probe_data, &mut ct, &mut tag);
            let _ = key_x2.seal_detached(&nonce_x2, &aad, &probe_data, &mut ct, &mut tag);
        }

        // Measure: 16 rounds each, take total time.
        let rounds = 16;
        let mut ct = vec![0u8; probe_data.len()];
        let mut tag = [0u8; 16];

        use crate::v4::clock::now;
        let start_l = now();
        for _ in 0..rounds {
            let _ = key_128l.seal_detached(&nonce_l, &aad, &probe_data, &mut ct, &mut tag);
        }
        let elapsed_l = now().saturating_duration_since(start_l);

        let start_x2 = now();
        for _ in 0..rounds {
            let _ = key_x2.seal_detached(&nonce_x2, &aad, &probe_data, &mut ct, &mut tag);
        }
        let elapsed_x2 = now().saturating_duration_since(start_x2);

        if elapsed_x2 < elapsed_l {
            tracing::info!(
                aegis128l_ns = elapsed_l.as_nanos(),
                aegis128x2_ns = elapsed_x2.as_nanos(),
                "AEAD probe: AEGIS-128X2 faster — selecting X2"
            );
            AeadAlgorithm::Aegis128X2
        } else {
            tracing::info!(
                aegis128l_ns = elapsed_l.as_nanos(),
                aegis128x2_ns = elapsed_x2.as_nanos(),
                "AEAD probe: AEGIS-128L faster — selecting 128L"
            );
            AeadAlgorithm::Aegis128L
        }
    })
}

/// The encoder and decoder of a peer in `role` under `algorithm`: it seals
/// with the keys of what it sends and opens with the keys of what it
/// receives (`DerivedKeys::outbound`, `DerivedKeys::inbound`).
///
/// # Errors
///
/// `CipherInitFailed` when a cipher's key cannot be set up.
pub fn build_encoder_decoder(
    keys: &DerivedKeys,
    algorithm: AeadAlgorithm,
    role: SessionRole,
) -> Result<(FrameEncoder, FrameDecoder), HandshakeError> {
    let encoder = FrameEncoder::new(EpochKeys::new(algorithm, &keys.outbound(role))?);
    let decoder = FrameDecoder::new(EpochKeys::new(algorithm, &keys.inbound(role))?);
    Ok((encoder, decoder))
}

// ── Wire-level Noise message framing ──────────────────────────────

async fn write_noise_msg<W: AsyncWrite + Unpin>(
    writer: &mut W,
    data: &[u8],
) -> Result<(), HandshakeError> {
    let len = u32::try_from(data.len())
        .expect("noise message exceeds u32 length")
        .to_le_bytes();
    writer.write_all(&len).await?;
    writer.write_all(data).await?;
    writer.flush().await?;
    Ok(())
}

/// A buffer the handshake reads or writes a message in, wiped when it is
/// let go of: what passes through the handshake (the Noise messages, the
/// payloads they open to, the HELLO exchange) is left in no freed memory.
type Wiped = zeroize::Zeroizing<Vec<u8>>;

/// A wiped buffer of `len` zero bytes.
fn wiped(len: usize) -> Wiped {
    zeroize::Zeroizing::new(vec![0u8; len])
}

async fn read_noise_msg<R: AsyncRead + Unpin>(
    reader: &mut R,
) -> Result<Wiped, HandshakeError> {
    let mut len_buf = [0u8; 4];
    reader.read_exact(&mut len_buf).await?;
    let len = u32::from_le_bytes(len_buf) as usize;
    if len > MAX_NOISE_MESSAGE {
        return Err(HandshakeError::NoiseMessageTooLarge { len });
    }
    let mut buf = wiped(len);
    reader.read_exact(&mut buf).await?;
    Ok(buf)
}

/// Encrypt a payload through the Noise stateless transport and send it.
async fn write_encrypted<W: AsyncWrite + Unpin>(
    writer: &mut W,
    transport: &snow::StatelessTransportState,
    nonce: &AtomicU64,
    plaintext: &[u8],
) -> Result<(), HandshakeError> {
    let n = nonce.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut buf = wiped(plaintext.len() + 16);
    let len = transport.write_message(n, plaintext, &mut buf).map_err(noise("hello seal"))?;
    write_noise_msg(writer, &buf[..len]).await
}

/// Read and decrypt a payload through the Noise stateless transport.
async fn read_encrypted<R: AsyncRead + Unpin>(
    reader: &mut R,
    transport: &snow::StatelessTransportState,
    nonce: &AtomicU64,
) -> Result<Wiped, HandshakeError> {
    let ciphertext = read_noise_msg(reader).await?;
    let n = nonce.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut buf = wiped(ciphertext.len());
    let len = transport.read_message(n, &ciphertext, &mut buf).map_err(noise("hello open"))?;
    buf.truncate(len);
    Ok(buf)
}

// ── Dialler-side handshake ────────────────────────────────────────

/// Run the dialler (initiator) side of the handshake.
///
/// Returns a `HandshakeResult` with ready-to-use `encoder` (d2l direction)
/// and `decoder` (l2d direction). The caller splits the stream AFTER this
/// returns and passes encoder/decoder to the write/read tasks.
pub async fn dialler_handshake<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    local_keypair: &StaticKeypair,
    remote_public_key: &[u8],
    config: HandshakeConfig,
    prologue: &[u8],
) -> Result<HandshakeResult, HandshakeError> {
    tokio::time::timeout(config.deadline, async {
        let mut hs = build_initiator(config.noise, &local_keypair.private, remote_public_key, prologue)?;

        // Noise msg1: dialler → listener
        let mut msg1_buf = wiped(MAX_NOISE_MESSAGE);
        let msg1_len = hs.write_message(&[], &mut msg1_buf).map_err(noise("msg1 write"))?;
        write_noise_msg(stream, &msg1_buf[..msg1_len]).await?;

        // Noise msg2: listener → dialler
        let msg2 = read_noise_msg(stream).await?;
        let mut payload_buf = wiped(MAX_NOISE_MESSAGE);
        hs.read_message(&msg2, &mut payload_buf).map_err(noise("msg2 read"))?;

        // The Noise transport seals the HELLO exchange.
        let Agreed { hash, secret, transport } = Agreed::of(hs)?;
        let send_nonce = AtomicU64::new(0);
        let recv_nonce = AtomicU64::new(0);

        // CHANNEL_HELLO: dialler → listener (encrypted through Noise transport)
        let local_peer_id = peer_id_of(&local_keypair.public);
        let listener_peer_id = peer_id_of(remote_public_key);
        let session_id = uuid::Uuid::new_v7(uuid::Timestamp::now(uuid::NoContext));

        let hello_payload = hello::HelloPayload {
            session_id_proposal: session_id,
            dialler_peer_id: local_peer_id,
            capabilities: config.capabilities,
            proposed_clearance: config.clearance,
            wire_version: WIRE_VERSION,
            dialler_epoch_ns: crate::v4::clock::wall_now().as_nanos(),
            dialler_handshake_hash: hash,
        };
        let mut hello_bytes = wiped(0);
        hello::encode(&hello_payload, &mut hello_bytes);
        write_encrypted(stream, &transport, &send_nonce, &hello_bytes).await?;

        // CHANNEL_HELLO_ACK: listener → dialler (encrypted through Noise transport)
        let ack_bytes = read_encrypted(stream, &transport, &recv_nonce).await?;
        let ack = hello_ack::decode(&ack_bytes).map_err(HandshakeError::Malformed)?;
        if ack.wire_version != WIRE_VERSION {
            return Err(HandshakeError::WireVersionUnsupported);
        }

        // Verify transcript hashes match
        if ack.listener_handshake_hash != hash {
            return Err(HandshakeError::TranscriptMismatch);
        }

        // The listener's peer id is that of the key this dialler dialled,
        // which Noise IK authenticated in msg2.
        if ack.listener_peer_id != listener_peer_id {
            return Err(HandshakeError::PeerKeyMismatch);
        }

        // The listener may lower the proposed clearance, never raise it.
        if ack.agreed_clearance > config.clearance {
            return Err(HandshakeError::PeerClearanceMismatch);
        }

        // Capability reconciliation
        let active = config.capabilities & ack.capabilities;
        let mandatory = CapabilityBits::MANDATORY_V1;
        if !active.contains(mandatory) {
            let missing = mandatory & !active;
            return Err(HandshakeError::CapabilityMismatch { missing });
        }

        // Noise transport dropped — the session's own keys take over
        drop(transport);
        let keys = DerivedKeys::derive(&secret);

        // The listener selected the AEAD algorithm in HELLO_ACK
        let agreed_aead = ack.agreed_aead;

        // Build encoder (d2l) and decoder (l2d) with correct direction + algorithm
        let (encoder, decoder) = build_encoder_decoder(&keys, agreed_aead, SessionRole::Dialler)?;

        Ok(HandshakeResult {
            session_id: ack.session_id,
            local_peer_id,
            remote_peer_id: listener_peer_id,
            principal: None,
            holds: Holds::default(),
            active_capabilities: active,
            agreed_clearance: ack.agreed_clearance,
            agreed_aead,
            class: config.class,
            handshake_hash: hash,
            secret,
            keys,
            encoder,
            decoder,
        })
    })
    .await
    .map_err(|_| HandshakeError::Timeout)?
}

// ── Listener-side handshake ───────────────────────────────────────

/// Run the listener (responder) side of the handshake.
///
/// After Noise msg1 authenticates the dialler's static key, `admission`
/// decides on it from that key and `peers`, before msg2 is written: a
/// refused dialler receives no response. The dialler's peer id is
/// [`peer_id_of`] that key; a HELLO naming another is refused. The agreed
/// clearance is the lowest of `config`'s, the dialler's proposal and the
/// admission's ceiling.
///
/// Returns a `HandshakeResult` with ready-to-use `encoder` (l2d direction)
/// and `decoder` (d2l direction), and the admission's principal.
pub async fn listener_handshake<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    local_keypair: &StaticKeypair,
    config: HandshakeConfig,
    admission: &dyn PeerAdmission,
    peers: PeerPair,
    prologue: &[u8],
) -> Result<HandshakeResult, HandshakeError> {
    tokio::time::timeout(config.deadline, async {
        let mut hs = build_responder(config.noise, &local_keypair.private, prologue)?;

        // Noise msg1: dialler → listener
        let msg1 = read_noise_msg(stream).await?;
        let mut payload_buf = wiped(MAX_NOISE_MESSAGE);
        hs.read_message(&msg1, &mut payload_buf).map_err(noise("msg1 read"))?;

        // Admission on the authenticated key, before any response.
        let remote_static = remote_static_key(&hs)?;
        let remote_peer_id = peer_id_of(&remote_static);
        let admitted = admission.admit(&AdmissionRequest {
            remote_static: &remote_static,
            peer_id: remote_peer_id,
            peers,
            now: crate::v4::clock::wall_now().into(),
        })?;

        // Noise msg2: listener → dialler
        let mut msg2_buf = wiped(MAX_NOISE_MESSAGE);
        let msg2_len = hs.write_message(&[], &mut msg2_buf).map_err(noise("msg2 write"))?;
        write_noise_msg(stream, &msg2_buf[..msg2_len]).await?;

        // The Noise transport seals the HELLO exchange.
        let Agreed { hash, secret, transport } = Agreed::of(hs)?;
        let send_nonce = AtomicU64::new(0);
        let recv_nonce = AtomicU64::new(0);

        // CHANNEL_HELLO: dialler → listener (encrypted through Noise transport)
        let hello_bytes = read_encrypted(stream, &transport, &recv_nonce).await?;
        let hello = hello::decode(&hello_bytes).map_err(HandshakeError::Malformed)?;
        if hello.wire_version != WIRE_VERSION {
            return Err(HandshakeError::WireVersionUnsupported);
        }

        // Verify transcript hashes match
        if hello.dialler_handshake_hash != hash {
            return Err(HandshakeError::TranscriptMismatch);
        }

        // The dialler's declared peer id must be that of its Noise key.
        if hello.dialler_peer_id != remote_peer_id {
            return Err(HandshakeError::PeerKeyMismatch);
        }

        // Capability reconciliation
        let active = config.capabilities & hello.capabilities;
        let mandatory = CapabilityBits::MANDATORY_V1;
        if !active.contains(mandatory) {
            let missing = mandatory & !active;
            return Err(HandshakeError::CapabilityMismatch { missing });
        }

        // Clearance reconciliation: the lowest of the listener's, the
        // dialler's proposal and the admission's ceiling.
        let agreed_clearance = config
            .clearance
            .min(hello.proposed_clearance)
            .min(admitted.clearance);

        // AEAD algorithm selection — listener decides, dialler accepts
        let agreed_aead = negotiate_aead(active, config.preferred_aead);

        // CHANNEL_HELLO_ACK: listener → dialler (encrypted through Noise transport)
        let local_peer_id = peer_id_of(&local_keypair.public);

        let ack_payload = hello_ack::HelloAckPayload {
            session_id: hello.session_id_proposal,
            listener_peer_id: local_peer_id,
            capabilities: config.capabilities,
            agreed_clearance,
            agreed_aead,
            wire_version: WIRE_VERSION,
            listener_epoch_ns: crate::v4::clock::wall_now().as_nanos(),
            listener_handshake_hash: hash,
        };
        let mut ack_bytes = wiped(0);
        hello_ack::encode(&ack_payload, &mut ack_bytes);
        write_encrypted(stream, &transport, &send_nonce, &ack_bytes).await?;

        // Noise transport dropped — the session's own keys take over
        drop(transport);
        let keys = DerivedKeys::derive(&secret);

        // Build encoder (l2d) and decoder (d2l) with correct direction + algorithm
        let (encoder, decoder) = build_encoder_decoder(&keys, agreed_aead, SessionRole::Listener)?;

        Ok(HandshakeResult {
            session_id: hello.session_id_proposal,
            local_peer_id,
            remote_peer_id,
            principal: admitted.principal,
            holds: admitted.holds,
            active_capabilities: active,
            agreed_clearance,
            agreed_aead,
            class: admitted.class.unwrap_or(config.class),
            handshake_hash: hash,
            secret,
            keys,
            encoder,
            decoder,
        })
    })
    .await
    .map_err(|_| HandshakeError::Timeout)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v4::crypto::noise::{build_prologue, PrologueError};

    #[tokio::test]
    async fn bind_credentials_reads_the_peer_and_binds_both_ends() {
        let (ours, _theirs) = tokio::net::UnixStream::pair().unwrap();
        let local = PeerCredentials::local();
        let (peer, prologue) = bind_credentials(&ours, local).unwrap();
        // Both ends are this process.
        assert_eq!(peer.uid, local.uid);
        assert_eq!(prologue, build_prologue(local, peer).unwrap());
    }

    #[tokio::test]
    async fn credentials_the_prologue_cannot_bind_are_invalid() {
        let (ours, _theirs) = tokio::net::UnixStream::pair().unwrap();
        let zero = PeerCredentials { pid: Some(0), uid: PeerCredentials::local().uid };
        let refused = bind_credentials(&ours, zero).unwrap_err();
        assert!(matches!(
            refused,
            HandshakeError::InvalidCredentials(CredentialError::Prologue(PrologueError::PidZero { which: "local" }))
        ));
        assert_eq!(refused.code(), crate::v4::wire::failure::FailureCode::HandshakeInvalidCredentials);
    }

    /// What the handshake reads a message into, and what it makes to seal
    /// or open one in, is a buffer that wipes itself when it is let go of.
    /// A buffer cannot be looked at after it is dropped, so the property
    /// is held here by the type each is: one that is not a wiping buffer
    /// does not build this test.
    #[tokio::test]
    async fn the_handshakes_buffers_wipe_themselves_when_let_go_of() {
        let (mut near, mut far) = tokio::io::duplex(64);
        write_noise_msg(&mut far, b"a noise message").await.unwrap();
        let mut read: zeroize::Zeroizing<Vec<u8>> = read_noise_msg(&mut near).await.unwrap();
        assert_eq!(&read[..], b"a noise message");
        let made: zeroize::Zeroizing<Vec<u8>> = wiped(8);
        assert_eq!(&made[..], [0; 8]);

        // What the drop of either does, done to one that can still be
        // looked at.
        zeroize::Zeroize::zeroize(&mut read);
        assert!(read.is_empty());
    }
}
