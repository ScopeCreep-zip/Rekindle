//! Replacing a small file whole: a reader, or a start after a crash, finds the
//! old bytes or the new ones, never a part of either.

use std::io::Write as _;
use std::path::Path;

/// Who may read a file besides its owner, who alone may write it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Readers {
    Owner,
    Everyone,
}

/// Write `bytes` to `path`, readable by the owner only. They are on disk, and
/// so is the name they are found by, when this returns.
///
/// # Errors
/// The file or its directory cannot be written; `path` then holds what it
/// held before.
pub fn replace(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    write(path, bytes, Readers::Owner)
}

/// [`replace`], readable by everyone whatever the umask: a public key.
///
/// # Errors
/// As [`replace`].
pub fn replace_public(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    write(path, bytes, Readers::Everyone)
}

fn write(path: &Path, bytes: &[u8], readers: Readers) -> std::io::Result<()> {
    let mut partial = path.as_os_str().to_owned();
    partial.push(".tmp");
    // One left by a crash goes first: opening it would keep its permissions.
    match std::fs::remove_file(&partial) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(&partial)?;
    file.write_all(bytes)?;
    #[cfg(unix)]
    if readers == Readers::Everyone {
        use std::os::unix::fs::PermissionsExt as _;
        file.set_permissions(std::fs::Permissions::from_mode(0o644))?;
    }
    // Elsewhere a file takes its directory's access rules.
    #[cfg(not(unix))]
    let _ = readers;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&partial, path)?;
    settle(path)
}

/// The directory `path` is in: the current one for a bare name.
pub(crate) fn directory(path: &Path) -> &Path {
    path.parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

/// Put the name `path` was just given on disk. A rename is only in the
/// directory, which has its own place there.
pub(crate) fn settle(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    std::fs::File::open(directory(path))?.sync_all()?;
    // Elsewhere a directory cannot be opened to be written out.
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

#[cfg(test)]
#[path = "atomic_file_tests.rs"]
mod tests;
