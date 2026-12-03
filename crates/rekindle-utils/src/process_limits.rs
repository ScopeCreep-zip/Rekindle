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
mod tests {
    use super::*;

    #[test]
    fn descriptors_stop_before_fd_setsize() {
        const CHILD: &str = "REKINDLE_TEST_DESCRIPTOR_LIMIT";
        if std::env::var_os(CHILD).is_some() {
            let original = getrlimit(Resource::Nofile);
            cap_descriptors_below_fd_setsize().unwrap();
            let capped = getrlimit(Resource::Nofile);
            assert_eq!(
                capped.current,
                Some(original.current.map_or(FD_SETSIZE, |n| n.min(FD_SETSIZE)))
            );
            assert_eq!(capped.maximum, original.maximum);
            let mut open = Vec::new();
            loop {
                match std::fs::File::open("/dev/null") {
                    Ok(file) => {
                        use std::os::fd::AsRawFd as _;
                        assert!(file.as_raw_fd() < i32::try_from(FD_SETSIZE).unwrap());
                        open.push(file);
                    }
                    Err(error) => {
                        assert_eq!(
                            error.raw_os_error(),
                            Some(rustix::io::Errno::MFILE.raw_os_error())
                        );
                        break;
                    }
                }
            }
        } else {
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "process_limits::tests::descriptors_stop_before_fd_setsize",
                ])
                .env(CHILD, "1")
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stdout)
            );
        }
    }
}
