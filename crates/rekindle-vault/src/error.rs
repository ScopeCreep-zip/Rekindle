#[derive(Debug, thiserror::Error)]
pub enum VaultError {
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("AES-GCM error: {0}")]
    Aead(String),
    #[error("Argon2 KDF error: {0}")]
    Kdf(String),
    #[error("Vault schema error: {0}")]
    Schema(String),
    #[error("Vault I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// The passphrase does not decrypt this vault, or the file is corrupt.
    /// SQLCipher reports a page that will not decrypt as `SQLITE_NOMEM`
    /// ("out of memory") or `SQLITE_NOTADB` once the codec errs
    /// (`sqlite3Codec` returns NULL; the pager's `CODEC1`/`CODEC2` map that
    /// to NOMEM), so the keying phase of `open` reports it as this.
    #[error("wrong passphrase or corrupt vault")]
    WrongPassphrase,
    /// The vault's `.hdr` file is absent (`open` never creates one).
    #[error("vault header missing")]
    HeaderMissing,
    /// No vault file at the path (`open` never creates one).
    #[error("no vault at this path")]
    NotFound,
    /// `create` found a vault or header already there.
    #[error("a vault already exists at this path")]
    AlreadyExists,
    /// The header's bytes changed since it was written: a damaged file, not
    /// a wrong passphrase.
    #[error("the vault header is damaged")]
    Damaged,
    /// The header was changed, or an older one was put back, by something
    /// other than this vault.
    #[error("the vault header was changed from outside Rekindle")]
    Tampered,
    /// No factor with this id opens the vault.
    #[error("that factor does not open this vault")]
    NoSuchFactor,
    /// The vault's master key is being replaced, and what was asked for has
    /// to wait until that has finished.
    #[error("the vault's keys are being replaced; unlock again to finish")]
    Unfinished,
    /// The vault takes no more factors.
    #[error("the vault takes no more factors")]
    TooManyFactors,
    /// The passphrase is the armed duress passphrase (plan E7.1): the
    /// caller wipes the data root and answers nothing further.
    #[error("duress passphrase")]
    Duress,
}
