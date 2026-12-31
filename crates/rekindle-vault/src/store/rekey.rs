//! Revoking a factor, which replaces the vault's master key.
//!
//! Dropping the factor from the header is not enough: whoever kept an older
//! header can still open the master key it sealed. So everything under that
//! key is encrypted again under a new one. The order makes an interruption
//! harmless, as in a LUKS2 re-encryption:
//!
//! 1. The new header is written, whole or not at all. It seals the new master
//!    key to every factor that stays, and carries the old one sealed under the
//!    new. This one write is the change committed.
//! 2. The entries are sealed again, in one transaction, then every page of the
//!    file is encrypted again, in another. Each can be done twice.
//! 3. The caller does the same to what else hangs on the master key: this
//!    device's vault ([`crate::device::rekey`]) and the identity's database,
//!    which is under [`AppDbKey::previous`] until then.
//! 4. [`VaultStore::settle`] drops the old master key from the header.
//!
//! Stopped anywhere, the next open finds the old master key in the header,
//! finishes step 2, and hands the caller an [`AppDbKey`] that says step 3 and
//! 4 are still to do. A step that fails stops the change where it is: the
//! caller locks the identity, and the next unlock goes on from there.

use std::path::Path;

use rusqlite::params;

use rekindle_secrets::locked::LockedBox;
use rekindle_types::unlock::FactorId;

use super::keyslots::{name_of, Keyslots};
use super::{aad, connect, derive_keys, AppDbKey, Keys, VaultStore};
use crate::{header, seal, VaultError};

impl VaultStore {
    /// Take the factor `id` away for good: afterwards neither it nor any
    /// header kept from before opens this vault. Every other factor goes on
    /// working, and none of them is asked for anything.
    ///
    /// The key returned opens the identity's database once that is encrypted
    /// again; until then it is under [`AppDbKey::previous`].
    ///
    /// # Errors
    /// [`VaultError::NoSuchFactor`]; [`VaultError::Unfinished`] when an
    /// earlier replacement has not settled; or a file was not written, in
    /// which case the next open finishes the change.
    pub fn revoke_factor(&mut self, id: &FactorId) -> Result<AppDbKey, VaultError> {
        let sealing = self.sealing_key()?;
        let keyslots = self
            .keyslots
            .get_mut()
            .as_ref()
            .ok_or(VaultError::NoSuchFactor)?;
        let (header, master) = keyslots.header.renewed(id, &keyslots.master, &sealing)?;
        let from = derive_keys(&keyslots.master);
        let to = derive_keys(&master);
        header::rewrite(&self.path, &header)?;

        let generation = header.generation();
        *self.keyslots.get_mut() = Some(Keyslots { header, master });
        self.encrypt_again(&from.sqlcipher, &to.sqlcipher, to.entry)?;
        self.check_generation(generation)?;
        match id {
            FactorId::SshKey(id) => self.delete(&name_of(id))?,
            FactorId::Keyring => {}
        }
        Ok(to.app_db.replacing(from.app_db))
    }

    /// Whether the master key is being replaced: [`Self::settle`] is still to
    /// be called.
    #[must_use]
    pub fn is_unfinished(&self) -> bool {
        let keyslots = self.keyslots.lock();
        keyslots
            .as_ref()
            .is_some_and(|keyslots| keyslots.header.is_unfinished())
    }

    /// Nothing is under the master key before this one any more: drop it.
    ///
    /// # Errors
    /// The header or vault was not written.
    pub fn settle(&self) -> Result<(), VaultError> {
        self.change_keyslots(|header, master| {
            header.settle(master);
            Ok(())
        })
    }

    /// Open the store at `path` that was on its way from one pair of keys to
    /// another, and bring it there.
    pub(crate) fn resume(
        path: &Path,
        from: (&[u8; 32], LockedBox<32>),
        to: (&[u8; 32], LockedBox<32>),
    ) -> Result<Self, VaultError> {
        // The pages are encrypted last, so they tell how far it came.
        let (conn, pages_done) = match connect(path, to.0) {
            Ok(conn) => (conn, true),
            Err(VaultError::WrongPassphrase) => (connect(path, from.0)?, false),
            Err(e) => return Err(e),
        };
        let mut store = Self::over(conn, from.1, path);
        store.seal_again(&to.1)?;
        store.entry_key = to.1;
        if !pages_done {
            store.encrypt_pages(from.0, to.0)?;
        }
        Ok(store)
    }

    /// [`Self::resume`] for an identity's vault.
    pub(super) fn resume_keys(
        path: &Path,
        from: Keys,
        to: Keys,
    ) -> Result<(Self, AppDbKey), VaultError> {
        let store = Self::resume(
            path,
            (&from.sqlcipher, from.entry),
            (&to.sqlcipher, to.entry),
        )?;
        Ok((store, to.app_db.replacing(from.app_db)))
    }

    /// Put everything in this store under `to` and `entry`.
    pub(crate) fn encrypt_again(
        &mut self,
        from: &[u8; 32],
        to: &[u8; 32],
        entry: LockedBox<32>,
    ) -> Result<(), VaultError> {
        self.seal_again(&entry)?;
        self.entry_key = entry;
        self.encrypt_pages(from, to)
    }

    /// Encrypt every page under `to`. On failure the connection is back under
    /// `from`, and the change can be finished later.
    fn encrypt_pages(&mut self, from: &[u8; 32], to: &[u8; 32]) -> Result<(), VaultError> {
        let conn = self.conn.get_mut();
        let rekeyed = conn.pragma_update(None, "rekey", super::raw_key(to));
        // SQLCipher goes over to the new key whether or not its commit went
        // through (`sqlite3_rekey_v2` ignores what `sqlite3BtreeCommit`
        // answers), so this connection proves nothing. What another one reads
        // does.
        match rekeyed
            .map_err(VaultError::from)
            .and_then(|()| connect(&self.path, to))
        {
            Ok(fresh) => {
                *conn = fresh;
                Ok(())
            }
            Err(e) => {
                *conn = connect(&self.path, from)?;
                Err(e)
            }
        }
    }

    /// Seal every entry under `entry`, all or none. An entry already under it
    /// is left alone, so an interrupted change is finished by doing this
    /// again.
    fn seal_again(&mut self, entry: &LockedBox<32>) -> Result<(), VaultError> {
        let old = self.entry_key.expose();
        let tx = self.conn.get_mut().transaction()?;
        {
            let mut rows = tx.prepare("SELECT namespace, key, nonce, ciphertext FROM entries")?;
            let rows = rows
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Vec<u8>>(2)?,
                        r.get::<_, Vec<u8>>(3)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            let mut write = tx.prepare(
                "UPDATE entries SET nonce = ?3, ciphertext = ?4 WHERE namespace = ?1 AND key = ?2",
            )?;
            for (namespace, key, nonce, sealed) in rows {
                let aad = aad(&namespace, &key);
                if seal::open(entry.expose(), &aad, &nonce, &sealed).is_ok() {
                    continue;
                }
                let value = seal::open(old, &aad, &nonce, &sealed)?;
                let (nonce, sealed) = seal::seal(entry.expose(), &aad, &value)?;
                write.execute(params![namespace, key, nonce, sealed])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "rekey_tests.rs"]
mod tests;
