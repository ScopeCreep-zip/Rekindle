//! The last epoch the node began for itself, `state/host-epoch`: of a run, an
//! unlock, a lock, or a stream that starts again. It is kept outside the
//! identities' databases because the node begins one before any is open and
//! after the last is closed. It says when that was, and nothing else.

use std::path::Path;

use rekindle_types::epoch::Epoch;

/// The stored epoch cannot be read or written.
#[derive(Debug, thiserror::Error)]
pub enum HostEpochError {
    #[error("the node's epoch: {0}")]
    Io(#[from] std::io::Error),
    #[error("the node's epoch is not a number: {0}")]
    Malformed(#[from] std::num::ParseIntError),
}

/// The epoch stored at `path`; `None` on a root that never ran.
///
/// # Errors
/// I/O, or a file that holds no epoch.
pub fn load(path: &Path) -> Result<Option<Epoch>, HostEpochError> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(Epoch::restored(text.trim().parse()?))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Store `epoch`. Nothing may carry it before this returns.
///
/// # Errors
/// I/O; the epoch stored before is still there.
pub fn store(path: &Path, epoch: Epoch) -> Result<(), HostEpochError> {
    rekindle_utils::atomic_file::replace(path, epoch.get().to_string().as_bytes())?;
    Ok(())
}

#[cfg(test)]
#[path = "host_epoch_tests.rs"]
mod tests;
