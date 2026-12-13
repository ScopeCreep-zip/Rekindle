//! The macOS footprint watchdog (plan E7.7.1 "Helper process", d4 §2.2).
//!
//! XNU enforces `RLIMIT_AS`, but an arm64 process already maps hundreds of
//! GiB, so any meaningful cap is EINVAL, and the jetsam limits are private
//! SPI. The Host therefore reads the helper's footprint (the figure Activity
//! Monitor shows, compressed memory included) through `libproc`'s safe
//! `pidrusage` on every poll, and the caller kills it over the cap.
//!
//! It reads the lifetime peak (`ri_lifetime_max_phys_footprint`), not the
//! footprint at the poll: a helper that decodes past the cap and exits
//! between two polls (an optimized decode of a 16 MB image takes well under
//! the 10 ms poll) is refused all the same. The helper is reaped only once
//! its exit has been seen without reaping (`waitid` with `WNOWAIT`) and its
//! final peak read, so no spike falls between the last read and the reap.

use std::process::Child;

use libproc::libproc::pid_rusage::{pidrusage, RUsageInfoV4};
use rustix::process::{waitid, Pid, WaitId, WaitIdOptions};

use super::HelperError;

/// Passes while the `child`'s peak footprint is at most `cap`, answering
/// whether it has exited (left unreaped, its peak final), so the caller
/// reaps it only then.
///
/// # Errors
/// [`HelperError::MemoryExceeded`] over the cap; [`HelperError::Pipe`] when
/// the helper's state or footprint cannot be read, so it never runs
/// unwatched.
pub(super) fn check(child: &Child, cap: u64) -> Result<bool, HelperError> {
    let raw = i32::try_from(child.id())
        .map_err(|_| HelperError::Pipe(format!("helper pid {} out of range", child.id())))?;
    let pid = Pid::from_raw(raw)
        .ok_or_else(|| HelperError::Pipe(format!("helper pid {raw} is not a process")))?;
    let exited = waitid(
        WaitId::Pid(pid),
        WaitIdOptions::EXITED | WaitIdOptions::NOWAIT | WaitIdOptions::NOHANG,
    )
    .map_err(|e| HelperError::Pipe(format!("cannot read the helper's state: {e}")))?
    .is_some();
    // An exited helper is a zombie until reaped; its usage is still read.
    let usage = pidrusage::<RUsageInfoV4>(raw)
        .map_err(|e| HelperError::Pipe(format!("cannot read the helper's footprint: {e}")))?;
    judge(
        usage
            .ri_lifetime_max_phys_footprint
            .max(usage.ri_phys_footprint),
        cap,
    )?;
    Ok(exited)
}

/// Whether a helper whose peak footprint read `peak` stayed within `cap`.
/// A process that ran never has a zero footprint, so a zero reading (a
/// macOS that keeps no usage for the exited helper) refuses it as an
/// unreadable footprint does, never passing it unwatched.
///
/// # Errors
/// [`HelperError::MemoryExceeded`] over the cap; [`HelperError::Pipe`] for a
/// zero reading.
pub(super) fn judge(peak: u64, cap: u64) -> Result<(), HelperError> {
    if peak == 0 {
        return Err(HelperError::Pipe(
            "the helper's footprint read as zero".to_owned(),
        ));
    }
    if peak > cap {
        return Err(HelperError::MemoryExceeded {
            footprint: peak,
            cap,
        });
    }
    Ok(())
}
