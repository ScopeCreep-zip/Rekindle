//! The header's file, `{vault}.hdr`.

use std::path::{Path, PathBuf};

use super::VaultHeader;
use crate::error::VaultError;

/// `{vault}.hdr`.
#[must_use]
pub fn header_path(vault_path: &Path) -> PathBuf {
    let mut p = vault_path.as_os_str().to_owned();
    p.push(".hdr");
    PathBuf::from(p)
}

/// Read a vault's header.
///
/// # Errors
/// [`VaultError::HeaderMissing`] when there is none; I/O or a malformed header.
pub fn read(vault_path: &Path) -> Result<VaultHeader, VaultError> {
    let path = header_path(vault_path);
    match std::fs::read(&path) {
        Ok(bytes) => VaultHeader::decode(&bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(VaultError::HeaderMissing),
        Err(e) => Err(e.into()),
    }
}

/// Write a new vault's header, owner-only. Refuses to replace one.
///
/// # Errors
/// [`VaultError::AlreadyExists`] or I/O.
pub(crate) fn write_new(vault_path: &Path, header: &VaultHeader) -> Result<(), VaultError> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let path = header_path(vault_path);
    let mut file = options.open(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => VaultError::AlreadyExists,
        _ => e.into(),
    })?;
    file.write_all(&header.encode())?;
    file.sync_all()?;
    Ok(())
}

/// Replace an existing vault's header, whole or not at all.
///
/// # Errors
/// [`VaultError::HeaderMissing`] when there is none to replace; I/O.
pub(crate) fn rewrite(vault_path: &Path, header: &VaultHeader) -> Result<(), VaultError> {
    let path = header_path(vault_path);
    if !path.exists() {
        return Err(VaultError::HeaderMissing);
    }
    rekindle_utils::atomic_file::replace(&path, &header.encode())?;
    Ok(())
}
