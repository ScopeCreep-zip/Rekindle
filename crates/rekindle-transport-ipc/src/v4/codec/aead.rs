//! AEAD construction — seal/open frames with AAD bound to Envelope and Header.
//!
//! `FrameCipher` is the only type that performs AEAD operations. It holds
//! the algorithm, key, and direction_id together — consumers cannot get
//! the direction or algorithm wrong because both are baked in at
//! construction. The algorithm's identity is `rekindle_aead`'s
//! `AeadAlgorithm`; its wire byte is `wire_code`.
//!
//! Algorithm selection is config-driven at handshake time:
//! - Default: AEGIS-128X2 (highest throughput, ~12 GiB/s on AVX2)
//! - Fallback: AEGIS-128L (~8 GiB/s)
//! - Regulatory: AES-256-GCM (FIPS 140-3 / FedRAMP / NIST compliant, ~3.6 GiB/s)
//!
//! AEGIS is provided by rekindle-aead (vendored libaegis), not aws-lc-rs.
//! AES-256-GCM is provided by aws-lc-rs. All algorithms implement the
//! BulkAead trait — FrameCipher is algorithm-agnostic.
//!
//! AAD per RTI-SPEC-001 §10.4:
//!   Data Lane: Envelope (32 bytes) || Header (32 bytes) = 64 bytes
//!   Other Lanes: Envelope (32 bytes) only
//!
//! Nonce layout per RTI-SPEC-001 §10.4:
//!   [direction_id; 4][counter LE; 8] padded to algorithm nonce_len
//!   AES-256-GCM:   12 bytes (direction_id + counter fills exactly)
//!   AEGIS-128L/X2: 16 bytes (direction_id + counter + 4 zero pad)

pub use rekindle_aead::AeadAlgorithm;

use crate::v4::wire::constants::{AEAD_TAG_LEN, ENVELOPE_LEN, STREAM_HEADER_LEN};

/// Errors from AEAD operations.
#[derive(Debug)]
pub enum AeadError {
    VerificationFailed,
    InputTooShort,
    InitFailed,
}

impl std::fmt::Display for AeadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::VerificationFailed => "AEAD verification failed",
            Self::InputTooShort => "input shorter than an AEAD tag",
            Self::InitFailed => "AEAD key setup failed",
        })
    }
}

impl std::error::Error for AeadError {}

/// The byte that names `algorithm` on the wire (HELLO_ACK `agreed_aead`).
#[must_use]
pub const fn wire_code(algorithm: AeadAlgorithm) -> u8 {
    match algorithm {
        AeadAlgorithm::Aes256Gcm => 0x01,
        AeadAlgorithm::Aegis128L => 0x03,
        AeadAlgorithm::Aegis128X2 => 0x04,
    }
}

/// The algorithm a wire byte names, if any.
#[must_use]
pub const fn from_wire_code(code: u8) -> Option<AeadAlgorithm> {
    match code {
        0x01 => Some(AeadAlgorithm::Aes256Gcm),
        0x03 => Some(AeadAlgorithm::Aegis128L),
        0x04 => Some(AeadAlgorithm::Aegis128X2),
        _ => None,
    }
}

/// The one type that seals and opens frames.
///
/// Holds algorithm + key + direction_id, built once per direction per key
/// epoch and shared inside that epoch's keys (`io::encode::EpochKeys`); it
/// is not cloned. The direction and algorithm are fixed at construction:
/// callers pass only a counter.
pub struct FrameCipher {
    cipher: Box<dyn rekindle_aead::BulkAead>,
    direction_id: [u8; 4],
}

impl FrameCipher {
    /// The cipher of `algorithm` keyed with `key` for the direction
    /// `direction_id` (`DIRECTION_ID_D2L` or `DIRECTION_ID_L2D`). The AEGIS
    /// variants take the key's first 128 bits.
    ///
    /// # Errors
    ///
    /// `InitFailed` when the AES-256-GCM key cannot be set up.
    pub fn new(algorithm: AeadAlgorithm, key: &[u8; 32], direction_id: [u8; 4]) -> Result<Self, AeadError> {
        let cipher: Box<dyn rekindle_aead::BulkAead> = match algorithm {
            AeadAlgorithm::Aes256Gcm => {
                Box::new(rekindle_aead::aes_gcm::AesGcmKey::new(key).map_err(|_| AeadError::InitFailed)?)
            }
            AeadAlgorithm::Aegis128L => Box::new(rekindle_aead::aegis128l::Aegis128LKey::from_32(key)),
            AeadAlgorithm::Aegis128X2 => Box::new(rekindle_aead::aegis128x2::Aegis128X2Key::from_32(key)),
        };
        Ok(Self { cipher, direction_id })
    }

    /// Build the nonce with direction_id prefix, padded to algorithm nonce_len.
    ///
    /// AES-256-GCM (nonce_len=12): [dir_id; 4][counter LE; 8]
    /// AEGIS-128L/X2 (nonce_len=16): [dir_id; 4][counter LE; 8][0; 4]
    ///
    /// The counter is stored as little-endian u64 bytes. The AEAD library
    /// and kernel GCM implementation read the 12-byte IV as big-endian
    /// internally (aesni-intel_glue.c reads bytes 4-7 and 8-11 as
    /// get_unaligned_be32), but this is transparent — both sides of the
    /// connection produce identical byte sequences, so the internal
    /// interpretation is irrelevant to correctness.
    fn build_nonce(&self, counter: u64) -> Nonce {
        let len = self.cipher.nonce_len();
        assert!((12..=MAX_NONCE_LEN).contains(&len), "an AEAD nonce of {len} bytes is not supported");
        let mut bytes = [0u8; MAX_NONCE_LEN];
        bytes[..4].copy_from_slice(&self.direction_id);
        bytes[4..12].copy_from_slice(&counter.to_le_bytes());
        Nonce { bytes, len }
    }

    /// Verify and decrypt a `ciphertext || tag` frame payload where it
    /// lies: on success the plaintext is the first bytes of
    /// `ciphertext_and_tag`, and its length is returned. The one open:
    /// every packet is opened in the buffer it was received into.
    ///
    /// `counter`: per-direction monotonic nonce counter.
    /// `envelope`: 32-byte Envelope bytes (always in AAD).
    /// `header`: 32-byte Stream Header for Data Lane (in AAD), None for other lanes.
    ///
    /// # Errors
    ///
    /// `InputTooShort` for less than a tag; `VerificationFailed` on
    /// tampering, wrong key, wrong nonce, or wrong AAD, after which the
    /// buffer's contents are unspecified.
    pub fn open_in_place(
        &self,
        counter: u64,
        envelope: &[u8; ENVELOPE_LEN],
        header: Option<&[u8; STREAM_HEADER_LEN]>,
        ciphertext_and_tag: &mut [u8],
    ) -> Result<usize, AeadError> {
        if ciphertext_and_tag.len() < AEAD_TAG_LEN {
            return Err(AeadError::InputTooShort);
        }
        let aad = build_aad(envelope, header);
        let nonce = self.build_nonce(counter);
        self.cipher.open_in_place(&nonce, &aad, ciphertext_and_tag).map_err(|_| AeadError::VerificationFailed)
    }

    /// Encrypt plaintext in place: `in_out` holds plaintext on input and
    /// ciphertext, of the same length, on output; the 16-byte tag is
    /// returned for the caller to append. The one seal: every packet is
    /// sealed where its plaintext already lies.
    pub fn seal_in_place(
        &self,
        counter: u64,
        envelope: &[u8; ENVELOPE_LEN],
        header: Option<&[u8; STREAM_HEADER_LEN]>,
        in_out: &mut [u8],
    ) -> [u8; AEAD_TAG_LEN] {
        let aad = build_aad(envelope, header);
        let nonce = self.build_nonce(counter);
        self.cipher.seal_in_place(&nonce, &aad, in_out)
            .expect("seal_in_place failed — key or buffer invariant violated")
    }

    /// The algorithm this cipher uses.
    pub fn algorithm(&self) -> AeadAlgorithm {
        self.cipher.algorithm()
    }
}

/// The longest nonce an algorithm here takes (AEGIS: 16 bytes).
const MAX_NONCE_LEN: usize = 16;

/// A frame's nonce, on the stack: the algorithm's length of `bytes`.
struct Nonce {
    bytes: [u8; MAX_NONCE_LEN],
    len: usize,
}

impl std::ops::Deref for Nonce {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

/// A frame's AAD, on the stack: every seal and open builds one, so it is
/// not allocated.
struct Aad {
    bytes: [u8; ENVELOPE_LEN + STREAM_HEADER_LEN],
    len: usize,
}

impl std::ops::Deref for Aad {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

/// Build the AAD for a frame.
///
/// Header present (Data Lane): `envelope || header` (64 bytes).
/// Header absent (Control/Audit/Handoff): `envelope` only (32 bytes).
fn build_aad(envelope: &[u8; ENVELOPE_LEN], header: Option<&[u8; STREAM_HEADER_LEN]>) -> Aad {
    let mut bytes = [0u8; ENVELOPE_LEN + STREAM_HEADER_LEN];
    bytes[..ENVELOPE_LEN].copy_from_slice(envelope);
    match header {
        Some(header) => {
            bytes[ENVELOPE_LEN..].copy_from_slice(header);
            Aad { bytes, len: ENVELOPE_LEN + STREAM_HEADER_LEN }
        }
        None => Aad { bytes, len: ENVELOPE_LEN },
    }
}

/// Compute body_len for a non-data frame without performing AEAD.
/// `plaintext_len + AEAD_TAG_LEN` — the ciphertext is always
/// plaintext_len bytes of ciphertext + 16-byte tag.
pub const fn non_data_body_len(plaintext_len: usize) -> usize {
    plaintext_len + AEAD_TAG_LEN
}

/// Compute body_len for a data frame without performing AEAD.
/// `STREAM_HEADER_LEN + plaintext_len + AEAD_TAG_LEN`.
pub const fn data_body_len(plaintext_len: usize) -> usize {
    STREAM_HEADER_LEN + plaintext_len + AEAD_TAG_LEN
}
