#![forbid(unsafe_code)]
//! Double-encrypted SQLCipher vault for Rekindle.
//!
//! Replaces Stronghold (`iota_stronghold`) as the on-disk store for
//! identity secrets, MEKs and slot keypairs (the 1:1 ratchet's state is
//! in the identity database, plan E2.3).
//!
//! ## Encryption layers
//!
//! A vault's 32-byte master key is random. BLAKE3 `derive_key` under three
//! labels (`domains::VAULT_{SQLCIPHER,ENTRY,APP_DB}_KEY`) gives:
//!
//! 1. **SQLCipher** key: the whole vault file (AES-256-CBC per page).
//! 2. **Per-entry AES-256-GCM** key: every `entries.ciphertext` row, with
//!    AAD `namespace ‖ 0x00 ‖ key` binding it to its address.
//! 3. The **app-db key** ([`AppDbKey`]): the identity's SQLCipher database
//!    (plan D1), so one unlock opens both.
//!
//! ## Factors
//!
//! The master key is stored only wrapped, once for each factor (what a
//! [`rekindle_types::unlock::UnlockProof`] proves):
//! under `Argon2id(passphrase, salt)`, and under the signature of each SSH key
//! enrolled. The wraps, the salt and the Argon2id parameters live in
//! `{vault}.hdr` ([`header`]), readable before decryption; none is secret.
//! [`VaultStore::create`] writes it; [`VaultStore::open`] never creates.
//!
//! ## Layout
//!
//! ```sql
//! CREATE TABLE entries (
//!   namespace TEXT NOT NULL,
//!   key TEXT NOT NULL,
//!   nonce BLOB NOT NULL,
//!   ciphertext BLOB NOT NULL,
//!   PRIMARY KEY (namespace, key)
//! );
//! ```

pub mod device;
pub mod duress;
pub mod error;
pub mod header;
pub mod key;
pub mod schema;
mod seal;
pub mod store;
pub mod typed;

pub use error::VaultError;
pub use key::VaultKey;
pub use store::{AppDbKey, VaultStore};

/// The unlocked identity's vault, shared by everything that reads or
/// writes secrets for it; `None` while no identity is unlocked (plan D1:
/// one handle type for both hosts).
pub type VaultHandle = std::sync::Arc<parking_lot::Mutex<Option<VaultStore>>>;

/// A handle with no vault open.
#[must_use]
pub fn new_handle() -> VaultHandle {
    std::sync::Arc::new(parking_lot::Mutex::new(None))
}
