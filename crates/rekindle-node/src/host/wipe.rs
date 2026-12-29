//! The quick wipe (plan E7.1): everything that says Rekindle held an
//! identity on this device goes.
//!
//! The wipe set is the whole data root: `DataRoot.data` (`state/` with
//! every identity's database, vault, header and file cache, the registry
//! and Veilid's storage; `skins/`; `file_cache/`; the node lock),
//! `DataRoot.config` (`config.toml`, `agent-keys/`), `DataRoot.logs`, and the
//! bus runtime directory's `bus.pub`. The GUI also clears its webview
//! stores (`DataRoot::webview`), which only it holds.
//!
//! It runs in two parts because the node still holds Veilid's storage and
//! the root's node lock while the request is answered:
//! [`sweep_root`] takes everything else at once, and [`finish`] takes the
//! rest once the process's node has stopped (`Host::shutdown` in
//! `rekindled`, the shell's `graceful_shutdown` in the GUI).
//!
//! A path that cannot be removed never keeps the ones after it: each part
//! tries them all and then says what stayed.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// What arming the quick wipe reviews (plan E7.1): exactly what a trigger
/// destroys, and that it cannot be undone.
pub const ARM_REVIEW: &str = "the quick wipe. A trigger (the duress passphrase at any \
passphrase prompt, or the panic shortcut) deletes every identity on this device with its \
messages, keys and files, the settings, logs and skins, Rekindle's network storage and the \
window data, and closes Rekindle. It cannot be undone.";

use rekindle_db::paths::DataRoot;

/// The first path the wipe could not remove, and how many more there were.
#[derive(Debug, thiserror::Error)]
#[error("wipe incomplete: cannot delete {path}: {source} ({others} more could not be deleted)")]
pub struct WipeError {
    pub path: PathBuf,
    pub source: std::io::Error,
    pub others: usize,
}

/// What could not be removed so far.
#[derive(Default)]
struct Failures(Option<WipeError>);

impl Failures {
    /// `path` stays because of `source`. One that was not there is no failure.
    fn note(&mut self, path: &Path, source: std::io::Error) {
        if source.kind() == ErrorKind::NotFound {
            return;
        }
        match &mut self.0 {
            Some(first) => first.others += 1,
            none => {
                *none = Some(WipeError {
                    path: path.to_path_buf(),
                    source,
                    others: 0,
                });
            }
        }
    }

    fn count(&self) -> usize {
        self.0.as_ref().map_or(0, |first| first.others + 1)
    }

    fn result(self) -> Result<(), WipeError> {
        self.0.map_or(Ok(()), Err)
    }
}

/// What the node still holds while it runs: Veilid's storage under
/// `state/`, and the node lock beside `state/` in `DataRoot.data`.
const HELD_IN_STATE: &[&str] = &["veilid"];
const HELD_IN_DATA: &[&str] = &["state", rekindle_db::lock::LOCK_FILE];

/// Remove everything in the wipe set the running node does not hold:
/// `config`, `logs`, all of `state/` but Veilid's storage (every identity,
/// file caches, the registry, the layout stamp), everything else in
/// `DataRoot.data` (`skins/`, `file_cache/`), and `bus_dir/bus.pub`.
///
/// # Errors
/// A path that exists could not be removed. Every other one was still tried.
pub fn sweep_root(root: &DataRoot, bus_dir: &Path) -> Result<(), WipeError> {
    let mut failed = Failures::default();
    destroy_keys(root, &mut failed);
    remove(&root.config, &mut failed);
    remove(&root.logs, &mut failed);
    remove_all_but(&root.state, HELD_IN_STATE, &mut failed);
    remove_all_but(&root.data, HELD_IN_DATA, &mut failed);
    remove(&bus_dir.join("bus.pub"), &mut failed);
    failed.result()
}

/// The keys go first (research cross-check 2026-11-19 §5; NIST SP 800-88
/// Rev. 1 §2.6 "cryptographic erase"): every vault header in `state/`
/// (`{pk}.vault.hdr`, its Argon2id salt and parameters, plan E7.1) is
/// overwritten with zeros, synced and removed before any other file, so a
/// wipe interrupted after this point leaves vaults no passphrase opens,
/// and with them the database keys they hold. The unlocked identity's
/// in-memory keys were released (zeroized) before the sweep
/// (`handle_wipe` → `release_unlock`).
fn destroy_keys(root: &DataRoot, failed: &mut Failures) {
    for path in entries(&root.state, failed) {
        if path.extension().is_some_and(|ext| ext == "hdr") {
            if let Err(source) = overwrite(&path) {
                failed.note(&path, source);
            }
            // Removed even when it could not be overwritten.
            remove(&path, failed);
        }
    }
}

/// Overwrite a header file with zeros and sync it.
fn overwrite(path: &Path) -> std::io::Result<()> {
    use std::io::Write as _;
    let len = usize::try_from(std::fs::symlink_metadata(path)?.len())
        .map_err(|e| std::io::Error::new(ErrorKind::InvalidData, e))?;
    let mut file = std::fs::OpenOptions::new().write(true).open(path)?;
    file.write_all(&vec![0u8; len])?;
    file.sync_all()
}

/// Remove what the node held, once it has stopped: all of `DataRoot.data`
/// (Veilid's storage, the node lock) and the logs again, which `rekindled`
/// wrote until its appender stopped.
///
/// # Errors
/// A path that exists could not be removed. Every other one was still tried.
pub fn finish(root: &DataRoot) -> Result<(), WipeError> {
    remove_paths(&[root.data.clone(), root.logs.clone()])
}

/// Remove each of `paths` (the GUI's webview stores,
/// `DataRoot::webview`), after its webviews are gone.
///
/// # Errors
/// A path that exists could not be removed. Every other one was still tried.
pub fn remove_paths(paths: &[PathBuf]) -> Result<(), WipeError> {
    let mut failed = Failures::default();
    for path in paths {
        remove(path, &mut failed);
    }
    failed.result()
}

/// The paths in `dir`; none when it is not there.
fn entries(dir: &Path, failed: &mut Failures) -> Vec<PathBuf> {
    let read = match std::fs::read_dir(dir) {
        Ok(read) => read,
        Err(source) => {
            failed.note(dir, source);
            return Vec::new();
        }
    };
    let mut paths = Vec::new();
    for entry in read {
        match entry {
            Ok(entry) => paths.push(entry.path()),
            Err(source) => failed.note(dir, source),
        }
    }
    paths
}

fn remove_all_but(dir: &Path, keep: &[&str], failed: &mut Failures) {
    for path in entries(dir, failed) {
        if !keep
            .iter()
            .any(|kept| path.file_name() == Some(kept.as_ref()))
        {
            remove(&path, failed);
        }
    }
}

/// Remove a file or a directory tree; one that is not there is not an
/// error. A symlink is removed, never followed.
fn remove(path: &Path, failed: &mut Failures) {
    let is_dir = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta.is_dir(),
        Err(source) => return failed.note(path, source),
    };
    if !is_dir {
        if let Err(source) = std::fs::remove_file(path) {
            failed.note(path, source);
        }
        return;
    }
    let Err(source) = std::fs::remove_dir_all(path) else {
        return;
    };
    // It stops at the first entry it cannot remove: take the others singly.
    let before = failed.count();
    remove_all_but(path, &[], failed);
    if std::fs::remove_dir(path).is_err() && failed.count() == before {
        failed.note(path, source);
    }
}

#[cfg(test)]
#[path = "wipe_tests.rs"]
mod tests;
