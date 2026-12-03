//! Snow supplies the Noise IK state machine. The primitives use the
//! workspace's Veilid-aligned cryptographic dependencies.

use blake2::{Blake2s256, Digest};
use chacha20poly1305::{
    aead::{inout::InOutBuf, AeadInOut, KeyInit},
    ChaCha20Poly1305, Nonce, Tag,
};
use curve25519_dalek::montgomery::MontgomeryPoint;
use snow::params::{CipherChoice, DHChoice, HashChoice};
use snow::resolvers::CryptoResolver;
use snow::types::{Cipher, Dh, Hash, Random};
use zeroize::{ZeroizeOnDrop, Zeroizing};

use crate::error::{IpcError, Result};
use crate::noise_keys::NOISE_PARAMS;

const KEY_LEN: usize = 32;

pub(crate) fn builder() -> Result<snow::Builder<'static>> {
    let params = NOISE_PARAMS
        .parse()
        .map_err(|error| IpcError::HandshakeFailed {
            reason: format!("invalid Noise params: {error}"),
        })?;
    Ok(snow::Builder::with_resolver(params, Box::new(Resolver)))
}

struct Resolver;

impl CryptoResolver for Resolver {
    fn resolve_rng(&self) -> Option<Box<dyn Random>> {
        Some(Box::new(OsRandom))
    }

    fn resolve_dh(&self, choice: &DHChoice) -> Option<Box<dyn Dh>> {
        (*choice == DHChoice::Curve25519).then(|| Box::<X25519>::default() as Box<dyn Dh>)
    }

    fn resolve_hash(&self, choice: &HashChoice) -> Option<Box<dyn Hash>> {
        (*choice == HashChoice::Blake2s).then(|| Box::<Blake2s>::default() as Box<dyn Hash>)
    }

    fn resolve_cipher(&self, choice: &CipherChoice) -> Option<Box<dyn Cipher>> {
        (*choice == CipherChoice::ChaChaPoly)
            .then(|| Box::<ChaChaPoly>::default() as Box<dyn Cipher>)
    }
}

struct OsRandom;

impl Random for OsRandom {
    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> std::result::Result<(), snow::Error> {
        getrandom::fill(dest).map_err(|_| snow::Error::Rng)
    }
}

#[derive(Default, ZeroizeOnDrop)]
struct ChaChaPoly([u8; KEY_LEN]);

fn chacha_nonce(counter: u64) -> Nonce {
    let mut nonce = [0; 12];
    nonce[4..].copy_from_slice(&counter.to_le_bytes());
    nonce.into()
}

impl Cipher for ChaChaPoly {
    fn name(&self) -> &'static str {
        "ChaChaPoly"
    }

    fn set(&mut self, key: &[u8; KEY_LEN]) {
        self.0 = *key;
    }

    fn encrypt(&self, nonce: u64, ad: &[u8], plaintext: &[u8], out: &mut [u8]) -> usize {
        // Snow bounds the plaintext and checks the output has space for the tag.
        let (body, suffix) = out.split_at_mut(plaintext.len());
        let buffer = InOutBuf::new(plaintext, body).expect("equal Noise input and output lengths");
        let tag = ChaCha20Poly1305::new((&self.0).into())
            .encrypt_inout_detached(&chacha_nonce(nonce), ad, buffer)
            .expect("Snow messages fit within the ChaCha20Poly1305 length bound");
        suffix[..tag.len()].copy_from_slice(&tag);
        plaintext.len() + tag.len()
    }

    fn decrypt(
        &self,
        nonce: u64,
        ad: &[u8],
        ciphertext: &[u8],
        out: &mut [u8],
    ) -> std::result::Result<usize, snow::Error> {
        let (body, tag) = ciphertext
            .split_last_chunk::<16>()
            .ok_or(snow::Error::Decrypt)?;
        let output = out.get_mut(..body.len()).ok_or(snow::Error::Decrypt)?;
        let buffer = InOutBuf::new(body, output).map_err(|_| snow::Error::Decrypt)?;
        ChaCha20Poly1305::new((&self.0).into())
            .decrypt_inout_detached(&chacha_nonce(nonce), ad, buffer, &Tag::from(*tag))
            .map_err(|_| snow::Error::Decrypt)?;
        Ok(body.len())
    }
}

#[derive(Default, ZeroizeOnDrop)]
struct X25519 {
    private: [u8; KEY_LEN],
    public: [u8; KEY_LEN],
}

impl Dh for X25519 {
    fn name(&self) -> &'static str {
        "25519"
    }

    fn pub_len(&self) -> usize {
        KEY_LEN
    }

    fn priv_len(&self) -> usize {
        KEY_LEN
    }

    fn set(&mut self, private: &[u8]) {
        self.private.copy_from_slice(private);
        self.public = MontgomeryPoint::mul_base_clamped(self.private).to_bytes();
    }

    fn generate(&mut self, rng: &mut dyn Random) -> std::result::Result<(), snow::Error> {
        let mut private = Zeroizing::new([0; KEY_LEN]);
        rng.try_fill_bytes(private.as_mut())?;
        self.set(private.as_ref());
        Ok(())
    }

    fn pubkey(&self) -> &[u8] {
        &self.public
    }

    fn privkey(&self) -> &[u8] {
        &self.private
    }

    fn dh(&self, public: &[u8], out: &mut [u8]) -> std::result::Result<(), snow::Error> {
        let public = public.first_chunk::<KEY_LEN>().ok_or(snow::Error::Dh)?;
        let out = out.first_chunk_mut::<KEY_LEN>().ok_or(snow::Error::Dh)?;
        *out = MontgomeryPoint(*public)
            .mul_clamped(self.private)
            .to_bytes();
        Ok(())
    }
}

#[derive(Default)]
struct Blake2s(Blake2s256);

impl Hash for Blake2s {
    fn name(&self) -> &'static str {
        "BLAKE2s"
    }

    fn block_len(&self) -> usize {
        64
    }

    fn hash_len(&self) -> usize {
        32
    }

    fn reset(&mut self) {
        self.0 = Blake2s256::default();
    }

    fn input(&mut self, data: &[u8]) {
        self.0.update(data);
    }

    fn result(&mut self, out: &mut [u8]) {
        let hasher = std::mem::take(&mut self.0);
        out[..self.hash_len()].copy_from_slice(&hasher.finalize());
    }
}
