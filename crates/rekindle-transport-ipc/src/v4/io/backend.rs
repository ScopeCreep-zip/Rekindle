//! Which I/O a connection's read and write tasks run on.
//!
//! On Linux the tasks run on io_uring rings where the kernel admits them,
//! and on blocking reads and writes where it refuses them. On every other
//! Unix they run on blocking reads and writes. The process decides once,
//! the first time it sets up a connection, by creating one ring with the
//! setup flags every connection's ring takes, and never enabling it.
//!
//! The kernel refuses a ring in three ways. Each is a fact of the host for
//! the process's life, so the decision is kept:
//! - `ENOSYS`: the kernel has no io_uring, or a seccomp filter answers for
//!   it. Lix's build sandbox and podman's default profile answer so.
//! - `EPERM` or `EACCES`: `kernel.io_uring_disabled`, a seccomp filter or
//!   a security module refuses it. Docker's default profile answers so.
//! - `EINVAL`, or a ring without `IORING_FEAT_SUBMIT_STABLE`: the kernel's
//!   io_uring lacks a setup flag every connection's ring takes
//!   (`IORING_SETUP_R_DISABLED`, Linux 5.10; `IORING_SETUP_SINGLE_ISSUER`,
//!   6.0).
//!
//! Any other failure, such as no memory or no free descriptor, decides
//! nothing. The connection then sets up its own ring, and if that fails
//! too the session ends naming the failure. The next connection probes
//! again.
//!
//! A host that refuses io_uring through its own seccomp filter answers the
//! probe with an errno. A filter that traps or kills on `io_uring_setup`
//! ends the process at the probe, as it would at any connection's ring.

use std::fmt;

/// The I/O a connection's read and write tasks run on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IoBackend {
    /// One io_uring ring per task (`io::uring_read_task`,
    /// `io::uring_write_task`).
    #[cfg(target_os = "linux")]
    Ring,
    /// Blocking reads and writes on the tasks' own threads
    /// (`io::read_task::run`, `io::write_task::run`).
    Blocking(Blocked),
}

/// Why a connection's tasks run on blocking reads and writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blocked {
    /// The target has no io_uring.
    #[cfg(not(target_os = "linux"))]
    NoRing,
    /// The kernel refused the probe's ring.
    #[cfg(target_os = "linux")]
    Refused(RingRefusal),
}

/// How the kernel refused a ring.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RingRefusal {
    /// `io_uring_setup` returned `ENOSYS`.
    Absent,
    /// `io_uring_setup` returned `errno`, which is `EPERM` or `EACCES`.
    Forbidden { errno: i32 },
    /// `io_uring_setup` returned `EINVAL`, or the ring lacks
    /// `IORING_FEAT_SUBMIT_STABLE`.
    Lacking,
}

impl RingRefusal {
    /// The refusal that `errno` from `io_uring_setup` states. `None` for
    /// an errno that refuses nothing for good.
    #[must_use]
    pub fn of_errno(errno: i32) -> Option<Self> {
        match errno {
            libc::ENOSYS => Some(Self::Absent),
            libc::EPERM | libc::EACCES => Some(Self::Forbidden { errno }),
            libc::EINVAL => Some(Self::Lacking),
            _ => None,
        }
    }
}

impl fmt::Display for RingRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Absent => f.write_str(
                "io_uring_setup returned ENOSYS: the kernel has no io_uring, or a seccomp filter answers for it",
            ),
            Self::Forbidden { errno } => {
                let name = if *errno == libc::EACCES { "EACCES" } else { "EPERM" };
                write!(
                    f,
                    "io_uring_setup returned {name}: kernel.io_uring_disabled, a seccomp filter or a security module refuses it"
                )
            }
            Self::Lacking => f.write_str(
                "the kernel's io_uring lacks a setup flag every connection's ring takes \
                 (IORING_SETUP_R_DISABLED, Linux 5.10; IORING_SETUP_SINGLE_ISSUER, 6.0; \
                 IORING_FEAT_SUBMIT_STABLE, 5.4)",
            ),
        }
    }
}

impl fmt::Display for Blocked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            #[cfg(not(target_os = "linux"))]
            Self::NoRing => f.write_str("this target has no io_uring"),
            #[cfg(target_os = "linux")]
            Self::Refused(refusal) => refusal.fmt(f),
        }
    }
}

impl fmt::Display for IoBackend {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            #[cfg(target_os = "linux")]
            Self::Ring => f.write_str("io_uring"),
            Self::Blocking(blocked) => write!(f, "blocking reads and writes ({blocked})"),
        }
    }
}

/// The I/O this process's connections run on, decided by the first call
/// and kept from then on.
#[must_use]
pub fn backend() -> IoBackend {
    #[cfg(not(target_os = "linux"))]
    {
        IoBackend::Blocking(Blocked::NoRing)
    }
    #[cfg(target_os = "linux")]
    {
        static DECIDED: std::sync::OnceLock<IoBackend> = std::sync::OnceLock::new();
        if let Some(decided) = DECIDED.get() {
            return *decided;
        }
        match probe() {
            Some(found) => *DECIDED.get_or_init(|| {
                match found {
                    IoBackend::Ring => tracing::debug!("connections run on io_uring"),
                    IoBackend::Blocking(blocked) => {
                        tracing::warn!(%blocked, "connections run on blocking reads and writes");
                    }
                }
                found
            }),
            None => IoBackend::Ring,
        }
    }
}

/// The backend the probe's ring decides: `Ring` when it is created with
/// every connection's setup flags and has `IORING_FEAT_SUBMIT_STABLE`,
/// `Blocking` for a refusal, `None` for a failure that refuses nothing.
#[cfg(target_os = "linux")]
fn probe() -> Option<IoBackend> {
    let created = io_uring::IoUring::<io_uring::squeue::Entry, io_uring::cqueue::Entry>::builder()
        .setup_coop_taskrun()
        .setup_single_issuer()
        .setup_submit_all()
        .setup_r_disabled()
        .build(2);
    decided(created.map(|ring| ring.params().is_feature_submit_stable()).map_err(|error| error.raw_os_error()))
}

/// The backend that a probe ending in `created` decides: whether a ring
/// was created with `IORING_FEAT_SUBMIT_STABLE`, or the errno it failed
/// with.
#[cfg(target_os = "linux")]
fn decided(created: Result<bool, Option<i32>>) -> Option<IoBackend> {
    match created {
        Ok(true) => Some(IoBackend::Ring),
        Ok(false) => Some(IoBackend::Blocking(Blocked::Refused(RingRefusal::Lacking))),
        Err(errno) => errno.and_then(RingRefusal::of_errno).map(|refusal| IoBackend::Blocking(Blocked::Refused(refusal))),
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn each_refusal_of_a_ring_decides_blocking_io_and_a_failure_decides_nothing() {
        let refused = |refusal| Some(IoBackend::Blocking(Blocked::Refused(refusal)));
        assert_eq!(decided(Ok(true)), Some(IoBackend::Ring));
        assert_eq!(decided(Ok(false)), refused(RingRefusal::Lacking));
        assert_eq!(decided(Err(Some(libc::ENOSYS))), refused(RingRefusal::Absent));
        assert_eq!(decided(Err(Some(libc::EPERM))), refused(RingRefusal::Forbidden { errno: libc::EPERM }));
        assert_eq!(decided(Err(Some(libc::EACCES))), refused(RingRefusal::Forbidden { errno: libc::EACCES }));
        assert_eq!(decided(Err(Some(libc::EINVAL))), refused(RingRefusal::Lacking));
        for failure in [libc::ENOMEM, libc::EMFILE, libc::ENFILE, libc::EFAULT] {
            assert_eq!(decided(Err(Some(failure))), None, "errno {failure} refuses nothing for good");
        }
        assert_eq!(decided(Err(None)), None);
    }

    #[test]
    fn a_refusal_names_its_errno_and_the_controls_that_answer_with_it() {
        let absent = RingRefusal::Absent.to_string();
        assert!(absent.contains("ENOSYS") && absent.contains("seccomp"), "{absent}");
        let forbidden = RingRefusal::Forbidden { errno: libc::EPERM }.to_string();
        assert!(forbidden.contains("EPERM") && forbidden.contains("kernel.io_uring_disabled"), "{forbidden}");
        assert!(RingRefusal::Forbidden { errno: libc::EACCES }.to_string().contains("EACCES"));
        assert!(RingRefusal::Lacking.to_string().contains("IORING_SETUP_R_DISABLED"));
        let backend = IoBackend::Blocking(Blocked::Refused(RingRefusal::Absent)).to_string();
        assert!(backend.starts_with("blocking reads and writes (") && backend.contains("ENOSYS"), "{backend}");
    }
}
