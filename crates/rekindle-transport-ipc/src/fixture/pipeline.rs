//! A loopback through the real frame encoder and decoder (EMAC, HeaderMAC,
//! AEAD) in one process, for tests of the packet pipeline: tampering,
//! replay, truncation, epochs.
//!
//! Both ends use the dialler-to-listener keys, so what the encoder builds
//! the decoder accepts. A connection never does this: its two directions
//! have separate keys (`io::connection`).

use crate::v4::codec::aead::AeadAlgorithm;
use crate::v4::crypto::keys::DerivedKeys;
use crate::v4::io::decode::{DecodeError, FrameDecoder};
use crate::v4::io::encode::{EncodedFrame, EpochKeys, FrameEncoder};
use crate::v4::wire::constants::ENVELOPE_LEN;
use crate::v4::wire::lane::Lane;
use crate::v4::wire::outbound::OutboundFrame;

/// A packet the decoder accepted.
#[derive(Debug)]
pub struct PipelineFrame {
    pub lane: Lane,
    pub session_seq: u64,
    /// The stream of a Data lane frame.
    pub stream_id: Option<u8>,
    pub payload: bytes::Bytes,
    /// The key epoch the packet names.
    pub key_epoch: u8,
}

/// Why [`FramePipeline::receive`] took no frame from a packet.
#[derive(Debug)]
pub enum ReceiveError {
    /// The packet is shorter than an envelope.
    ShorterThanEnvelope { len: usize },
    /// The decoder refused it.
    Decode(DecodeError),
}

/// The encoder and decoder of one direction, looped back.
pub struct FramePipeline {
    encoder: FrameEncoder,
    decoder: FrameDecoder,
}

impl FramePipeline {
    /// # Panics
    ///
    /// When the AES-256-GCM cipher cannot be built from `keys`.
    #[must_use]
    pub fn new(keys: &DerivedKeys) -> Self {
        let direction = keys.dialler_to_listener();
        let epoch_keys = || EpochKeys::new(AeadAlgorithm::Aes256Gcm, &direction).expect("fixture cipher");
        Self { encoder: FrameEncoder::new(epoch_keys()), decoder: FrameDecoder::new(epoch_keys()) }
    }

    /// The packet carrying `frame`: its wire bytes and session sequence.
    #[must_use]
    pub fn encode(&self, frame: OutboundFrame) -> EncodedFrame {
        self.encoder.encode(frame)
    }

    /// Verify and decode `packet` (envelope then body).
    ///
    /// # Errors
    ///
    /// `ShorterThanEnvelope`, or the decoder's refusal.
    pub fn receive(&mut self, packet: impl AsRef<[u8]>) -> Result<PipelineFrame, ReceiveError> {
        let packet = packet.as_ref();
        let Some((envelope, body)) = packet.split_first_chunk::<ENVELOPE_LEN>() else {
            return Err(ReceiveError::ShorterThanEnvelope { len: packet.len() });
        };
        // The caller keeps its packet: the body is copied to be opened in.
        let decoded = self.decoder.decode_packet(envelope, body.to_vec()).map_err(ReceiveError::Decode)?;
        Ok(PipelineFrame {
            lane: decoded.envelope.lane,
            session_seq: decoded.envelope.session_seq,
            stream_id: decoded.header.map(|header| header.stream_id),
            key_epoch: decoded.envelope.key_epoch(),
            payload: decoded.plaintext,
        })
    }

    /// The encoder, for its session sequence counter.
    #[must_use]
    pub fn encoder(&self) -> &FrameEncoder {
        &self.encoder
    }

    /// The decoder, for its replay state.
    #[must_use]
    pub fn decoder(&self) -> &FrameDecoder {
        &self.decoder
    }

    /// The decoder, to set its replay state up.
    pub fn decoder_mut(&mut self) -> &mut FrameDecoder {
        &mut self.decoder
    }
}
