use std::path::{Path, PathBuf};

use parking_lot::Mutex;
use rekindle_secrets::locked::LockedBox;
use rekindle_types::domains;
use rekindle_types::unlock::UnlockProof;
use rusqlite::{params, Connection, OptionalExtension};
use zeroize::Zeroizing;

use crate::error::VaultError;
use crate::key::VaultKey;
use crate::{schema, seal};

mod export;
mod keyslots;
mod rekey;

use keyslots::Keyslots;

/// The SQLCipher key of the identity's database (plan D1), derived from the
/// vault's master key, so unlocking the vault opens the database too.
/// Held in locked memory (plan E7.1, roadmap 5.2).
pub struct AppDbKey {
    key: LockedBox<32>,
    previous: Option<LockedBox<32>>,
}

impl AppDbKey {
    /// The raw key, for `PRAGMA key`.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8; 32] {
        self.key.expose()
    }

    /// The key the database may still be under, while the vault's master key
    /// is being replaced. The database is encrypted again under
    /// [`Self::as_bytes`], then [`VaultStore::settle`] ends the change.
    #[must_use]
    pub fn previous(&self) -> Option<&[u8; 32]> {
        self.previous.as_ref().map(LockedBox::expose)
    }

    /// The key the database is to be moved to, while the vault's master key
    /// is being replaced; `None` when nothing is under way.
    #[must_use]
    pub fn moving_to(&self) -> Option<Zeroizing<[u8; 32]>> {
        self.previous
            .as_ref()
            .map(|_| Zeroizing::new(*self.key.expose()))
    }

    fn replacing(self, old: Self) -> Self {
        Self {
            key: self.key,
            previous: Some(old.key),
        }
    }
}

impl std::fmt::Debug for AppDbKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AppDbKey(<redacted>)")
    }
}

/// SQLCipher + per-entry AES-256-GCM keystore.
///
/// One `VaultStore` is one `.vault` file plus its `.hdr` (its keyslots,
/// [`crate::header`]). [`VaultStore::create`] makes a new one;
/// [`VaultStore::open`] never creates anything.
pub struct VaultStore {
    /// The keyslots; `None` for a device vault, which has no header. Locked
    /// before `conn` when both are needed.
    keyslots: Mutex<Option<Keyslots>>,
    conn: Mutex<Connection>,
    /// Locked for the store's lifetime (plan E7.1, roadmap 5.2).
    entry_key: LockedBox<32>,
    path: PathBuf,
}

/// The three keys a master key gives.
struct Keys {
    sqlcipher: Zeroizing<[u8; 32]>,
    entry: LockedBox<32>,
    app_db: AppDbKey,
}

impl VaultStore {
    /// Create a new vault at `path` (and its `.hdr`), owner-only.
    ///
    /// # Errors
    /// [`VaultError::AlreadyExists`] when a vault or header is there; I/O,
    /// KDF or SQLite failures (the header is removed again on failure).
    pub fn create(path: &Path, passphrase: &str) -> Result<(Self, AppDbKey), VaultError> {
        if path.exists() {
            return Err(VaultError::AlreadyExists);
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let made = crate::header::VaultHeader::create(passphrase)?;
        crate::header::write_new(path, &made.header)?;
        let sealing = made.sealing;
        let created = Self::open_with(path, made.header, made.master).and_then(|opened| {
            opened.0.put(&VaultKey::KeyslotSealingKey, &*sealing)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
            }
            Ok(opened)
        });
        if created.is_err() {
            let _ = std::fs::remove_file(crate::header::header_path(path));
            let _ = std::fs::remove_file(path);
        }
        created
    }

    /// Open the existing vault at `path` by one of its factors. Nothing is
    /// created.
    ///
    /// # Errors
    /// [`VaultError::NotFound`], [`VaultError::HeaderMissing`],
    /// [`VaultError::WrongPassphrase`], [`VaultError::NoSuchFactor`],
    /// [`VaultError::Duress`], [`VaultError::Tampered`],
    /// [`VaultError::Damaged`], or I/O, KDF and SQLite failures.
    pub fn open(path: &Path, proof: &UnlockProof) -> Result<(Self, AppDbKey), VaultError> {
        if !path.exists() {
            return Err(VaultError::NotFound);
        }
        let header = crate::header::read(path)?;
        let master = keyslots::master_key(proof, &header)?;
        Self::open_with(path, header, master)
    }

    /// Whether `proof` opens the vault at `path`, from its header
    /// alone: the vault itself is neither opened nor changed, so this is safe
    /// beside a store that is open, also while its keys are being replaced.
    ///
    /// # Errors
    /// As [`Self::open`], without the failures of the vault file.
    pub fn proves(path: &Path, proof: &UnlockProof) -> Result<(), VaultError> {
        if !path.exists() {
            return Err(VaultError::NotFound);
        }
        keyslots::master_key(proof, &crate::header::read(path)?).map(drop)
    }

    fn open_with(
        path: &Path,
        header: crate::header::VaultHeader,
        master: LockedBox<32>,
    ) -> Result<(Self, AppDbKey), VaultError> {
        let keys = derive_keys(&master);
        let opened = match header.previous(&master)? {
            // A change of the master key was interrupted.
            Some(old) => Self::resume_keys(path, derive_keys(&old), keys),
            None => {
                Self::keyed(path, &keys.sqlcipher, keys.entry).map(|store| (store, keys.app_db))
            }
        };
        // The master key is the right one, so a file it does not open is not
        // the vault it was.
        let (store, app_db_key) = opened.map_err(|e| match e {
            VaultError::WrongPassphrase => VaultError::Damaged,
            e => e,
        })?;
        store.check_generation(header.generation())?;
        *store.keyslots.lock() = Some(Keyslots { header, master });
        Ok((store, app_db_key))
    }

    /// Open (or, with `create`, make) the store at `path` under keys that
    /// need no KDF: the device vault, whose random 32-byte key the identity
    /// vault holds (plan E3.2 S7d-keys.7, [`crate::device`]).
    pub(crate) fn open_raw(path: &Path, key: &[u8; 32], create: bool) -> Result<Self, VaultError> {
        if create && path.exists() {
            return Err(VaultError::AlreadyExists);
        }
        if !create && !path.exists() {
            return Err(VaultError::NotFound);
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let (sqlcipher, entry) = raw_keys(key);
        let opened = Self::keyed(path, &sqlcipher, entry);
        if create {
            match &opened {
                Ok(_) => {
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
                    }
                }
                Err(_) => {
                    let _ = std::fs::remove_file(path);
                }
            }
        }
        opened
    }

    /// Key the SQLCipher connection at `path` and read it once.
    fn keyed(
        path: &Path,
        sqlcipher: &[u8; 32],
        entry_key: LockedBox<32>,
    ) -> Result<Self, VaultError> {
        Ok(Self::over(connect(path, sqlcipher)?, entry_key, path))
    }

    fn over(conn: Connection, entry_key: LockedBox<32>, path: &Path) -> Self {
        Self {
            keyslots: Mutex::new(None),
            conn: Mutex::new(conn),
            entry_key,
            path: path.to_path_buf(),
        }
    }

    /// Remove the vault at `path` and its header. Missing files are not an
    /// error.
    ///
    /// # Errors
    /// I/O.
    pub fn delete_files(path: &Path) -> Result<(), VaultError> {
        for p in [path.to_path_buf(), crate::header::header_path(path)] {
            match std::fs::remove_file(&p) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }

    /// Install a vault and its header from an archive at `path`. Refuses to
    /// replace either; nothing is opened (the caller opens it to verify).
    ///
    /// # Errors
    /// [`VaultError::AlreadyExists`], a header that does not parse, or I/O
    /// (the files written are removed again).
    pub fn import_files(path: &Path, vault: &[u8], header: &[u8]) -> Result<(), VaultError> {
        let parsed = crate::header::VaultHeader::decode(header)?;
        if path.exists() {
            return Err(VaultError::AlreadyExists);
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        crate::header::write_new(path, &parsed)?;
        let written = write_private_new(path, vault);
        if written.is_err() {
            let _ = std::fs::remove_file(crate::header::header_path(path));
        }
        written
    }

    /// On-disk path of this vault file (the SQLCipher database; its header
    /// is at `{path}.hdr`).
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Whether the OS locked the entry key's pages for this store's life
    /// (false when the lock budget refused; the store still works).
    #[must_use]
    pub fn entry_key_locked(&self) -> bool {
        self.entry_key.is_locked()
    }

    /// Insert-or-replace the entry addressed by `vault_key`. The value is
    /// sealed with AES-256-GCM under the per-entry key before being stored.
    pub fn put(&self, vault_key: &VaultKey, value: &[u8]) -> Result<(), VaultError> {
        self.put_entry(&self.conn.lock(), vault_key, value)
    }

    /// Store the new device binding and its signed retirement handoff together.
    pub(crate) fn put_pair(
        &self,
        first: (&VaultKey, &[u8]),
        second: (&VaultKey, &[u8]),
    ) -> Result<(), VaultError> {
        let mut conn = self.conn.lock();
        let tx = conn.transaction()?;
        self.put_entry(&tx, first.0, first.1)?;
        self.put_entry(&tx, second.0, second.1)?;
        tx.commit()?;
        Ok(())
    }

    fn put_entry(
        &self,
        conn: &Connection,
        vault_key: &VaultKey,
        value: &[u8],
    ) -> Result<(), VaultError> {
        let namespace = vault_key.namespace();
        let key = vault_key.key();
        let (nonce, ct) = seal::seal(self.entry_key.expose(), &aad(namespace, &key), value)?;
        conn.execute(
            "INSERT OR REPLACE INTO entries (namespace, key, nonce, ciphertext) VALUES (?1, ?2, ?3, ?4)",
            params![namespace, key.as_ref(), nonce, ct],
        )?;
        Ok(())
    }

    /// Look up and decrypt the entry addressed by `vault_key`. Returns
    /// `None` if the row doesn't exist.
    pub fn get(&self, vault_key: &VaultKey) -> Result<Option<Zeroizing<Vec<u8>>>, VaultError> {
        let namespace = vault_key.namespace();
        let key = vault_key.key();
        let conn = self.conn.lock();
        let row: Option<(Vec<u8>, Vec<u8>)> = conn
            .query_row(
                "SELECT nonce, ciphertext FROM entries WHERE namespace = ?1 AND key = ?2",
                params![namespace, key.as_ref()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        match row {
            Some((nonce, ct)) => Ok(Some(seal::open(
                self.entry_key.expose(),
                &aad(namespace, &key),
                &nonce,
                &ct,
            )?)),
            None => Ok(None),
        }
    }

    /// Remove the entry addressed by `vault_key`. Idempotent — no error
    /// if the row didn't exist.
    pub fn delete(&self, vault_key: &VaultKey) -> Result<(), VaultError> {
        let namespace = vault_key.namespace();
        let key = vault_key.key();
        self.conn.lock().execute(
            "DELETE FROM entries WHERE namespace = ?1 AND key = ?2",
            params![namespace, key.as_ref()],
        )?;
        Ok(())
    }

    /// Whether `vault_key` has a stored entry.
    pub fn key_exists(&self, vault_key: &VaultKey) -> Result<bool, VaultError> {
        let namespace = vault_key.namespace();
        let key = vault_key.key();
        let conn = self.conn.lock();
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM entries WHERE namespace = ?1 AND key = ?2",
            params![namespace, key.as_ref()],
            |r| r.get(0),
        )?;
        Ok(count > 0)
    }

    /// Every stored key in `namespace` that parses as a [`VaultKey`].
    ///
    /// # Errors
    /// SQLite.
    pub fn list(&self, namespace: &str) -> Result<Vec<VaultKey>, VaultError> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare("SELECT key FROM entries WHERE namespace = ?1 ORDER BY key")?;
        let keys = stmt
            .query_map(params![namespace], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(keys
            .iter()
            .filter_map(|k| VaultKey::parse(namespace, k))
            .collect())
    }

    /// Diagnostic: number of rows in the entries table.
    pub fn entry_count(&self) -> Result<usize, VaultError> {
        let conn = self.conn.lock();
        let count: i64 = conn.query_row("SELECT COUNT(*) FROM entries", [], |r| r.get(0))?;
        Ok(usize::try_from(count).unwrap_or(0))
    }
}

/// The page key and the entry key of a store that needs no KDF, from its
/// random 32-byte key.
pub(crate) fn raw_keys(key: &[u8; 32]) -> (Zeroizing<[u8; 32]>, LockedBox<32>) {
    let sqlcipher = Zeroizing::new(blake3::derive_key(domains::DEVICE_VAULT_SQLCIPHER_KEY, key));
    let entry = LockedBox::new_with(|buf| {
        let mut hasher = blake3::Hasher::new_derive_key(domains::DEVICE_VAULT_ENTRY_KEY);
        hasher.update(key);
        hasher.finalize_xof().fill(buf);
    });
    (sqlcipher, entry)
}

/// A connection to the store at `path`, keyed and read once.
fn connect(path: &Path, sqlcipher: &[u8; 32]) -> Result<Connection, VaultError> {
    // A concurrent first open could key before SQLCipher's own
    // initialization ends (finding DB1b; `rekindle_asql::init_sqlite`).
    rekindle_asql::init_sqlite();
    let conn = Connection::open(path)?;
    // Keying, then the first read, which makes SQLCipher decrypt the
    // header. A key that does not decrypt it surfaces as NOMEM or
    // NOTADB (`VaultError::WrongPassphrase` says why).
    conn.pragma_update(None, "key", raw_key(sqlcipher))
        .and_then(|()| conn.pragma_update(None, "cipher_page_size", 4096_i64))
        .and_then(|()| {
            conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
                r.get::<_, i64>(0)
            })
        })
        .map_err(VaultError::Sqlite)
        .and_then(|_| schema::ensure(&conn))
        .map_err(wrong_key_or)?;
    Ok(conn)
}

/// A raw key, as SQLCipher's `key` and `rekey` pragmas take it.
fn raw_key(key: &[u8; 32]) -> String {
    format!("x'{}'", hex::encode(key))
}

/// Write `bytes` to a new owner-only file at `path`, synced.
fn write_private_new(path: &Path, bytes: &[u8]) -> Result<(), VaultError> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => VaultError::AlreadyExists,
        _ => e.into(),
    })?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    if let Err(e) = written {
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err(e.into());
    }
    Ok(())
}

/// The AAD that binds an entry to its address: `namespace ‖ 0x00 ‖ key`,
/// so a ciphertext moved to another key does not open.
fn aad(namespace: &str, key: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(namespace.len() + 1 + key.len());
    out.extend_from_slice(namespace.as_bytes());
    out.push(0);
    out.extend_from_slice(key.as_bytes());
    out
}

fn derive_keys(master: &LockedBox<32>) -> Keys {
    let derive = |label: &str| Zeroizing::new(blake3::derive_key(label, master.expose()));
    // The two keys that outlive the unlock go straight into locked memory.
    let locked = |label: &str| {
        LockedBox::new_with(|buf| {
            let mut hasher = blake3::Hasher::new_derive_key(label);
            hasher.update(master.expose());
            hasher.finalize_xof().fill(buf);
        })
    };
    Keys {
        sqlcipher: derive(domains::VAULT_SQLCIPHER_KEY),
        entry: locked(domains::VAULT_ENTRY_KEY),
        app_db: AppDbKey {
            key: locked(domains::VAULT_APP_DB_KEY),
            previous: None,
        },
    }
}

/// A keying-phase error: a page that will not decrypt under this key is
/// [`VaultError::WrongPassphrase`]; anything else stands.
fn wrong_key_or(error: VaultError) -> VaultError {
    match &error {
        VaultError::Sqlite(e)
            if matches!(
                e.sqlite_error_code(),
                Some(rusqlite::ErrorCode::OutOfMemory | rusqlite::ErrorCode::NotADatabase)
            ) =>
        {
            VaultError::WrongPassphrase
        }
        _ => error,
    }
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
