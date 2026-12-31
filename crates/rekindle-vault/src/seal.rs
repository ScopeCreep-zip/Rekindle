//! AES-256-GCM with a random nonce, for the vault's entries and for the wraps
//! of its master key.

use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes256Gcm, KeyInit, Nonce};
use rand::RngCore;
use zeroize::Zeroizing;

use crate::error::VaultError;

pub(crate) const NONCE_LEN: usize = 12;

/// The nonce, and `plaintext` sealed under it.
pub(crate) fn seal(
    key: &[u8; 32],
    aad: &[u8],
    plaintext: &[u8],
) -> Result<(Vec<u8>, Vec<u8>), VaultError> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|e| VaultError::Aead(e.to_string()))?;
    let mut nonce = Nonce::default();
    rand::rngs::OsRng.fill_bytes(&mut nonce);
    let payload = Payload {
        msg: plaintext,
        aad,
    };
    let sealed = cipher
        .encrypt(&nonce, payload)
        .map_err(|e| VaultError::Aead(e.to_string()))?;
    Ok((nonce.to_vec(), sealed))
}

pub(crate) fn open(
    key: &[u8; 32],
    aad: &[u8],
    nonce: &[u8],
    sealed: &[u8],
) -> Result<Zeroizing<Vec<u8>>, VaultError> {
    if nonce.len() != NONCE_LEN {
        return Err(VaultError::Aead(format!(
            "nonce length {} (expected {NONCE_LEN})",
            nonce.len()
        )));
    }
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|e| VaultError::Aead(e.to_string()))?;
    let nonce = nonce
        .try_into()
        .map_err(|_| VaultError::Aead("invalid AES-GCM nonce".into()))?;
    let opened = cipher
        .decrypt(nonce, Payload { msg: sealed, aad })
        .map_err(|e| VaultError::Aead(e.to_string()))?;
    Ok(Zeroizing::new(opened))
}
