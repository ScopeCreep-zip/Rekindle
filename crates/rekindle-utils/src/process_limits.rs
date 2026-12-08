//! Bounds descriptors allocated by vendored libdbus on Linux.

use rustix::process::{getrlimit, setrlimit, Resource};

const FD_SETSIZE: u64 = 1024;

/// Keep newly opened descriptors within the fd_set used by vendored
/// libdbus 0.2.7 when its build omits HAVE_POLL.
///
/// Call at process entry, before starting Veilid or another D-Bus client.
pub fn cap_descriptors_below_fd_setsize() -> rustix::io::Result<()> {
    let mut limit = getrlimit(Resource::Nofile);
    if limit.current.is_some_and(|current| current <= FD_SETSIZE) {
        return Ok(());
    }
    limit.current = Some(FD_SETSIZE);
    setrlimit(Resource::Nofile, limit)
}

#[cfg(test)]
#[path = "process_limits_tests.rs"]
mod tests;
