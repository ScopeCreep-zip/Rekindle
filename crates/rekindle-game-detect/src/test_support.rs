//! Test-only coordination shared by this crate's tests.

use parking_lot::{Mutex, MutexGuard};

/// Acquired by the process table for every scan in the unit test binary.
/// A scan opens `/proc/<pid>/stat` files while it runs, so a test counting
/// open stat handles could otherwise count another test's in-flight scan.
static PROCESS_SCAN: Mutex<()> = Mutex::new(());

/// Serialises process-table scans for the guard's lifetime.
pub(crate) fn process_scan() -> MutexGuard<'static, ()> {
    PROCESS_SCAN.lock()
}
