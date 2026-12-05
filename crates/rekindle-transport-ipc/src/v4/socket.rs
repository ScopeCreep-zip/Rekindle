//! OS-level socket plumbing: UCred extraction, socket path resolution,
//! buffer tuning. Self-contained — no dependency on v1 error types or config.

use std::path::PathBuf;

#[derive(Debug)]
pub enum SocketError {
    UcredFailed(std::io::Error),
    /// The kernel reported a negative peer pid.
    PidInvalid(i64),
    DirectoryNotFound(String),
    UnsupportedPlatform,
    Io(std::io::Error),
}

impl std::fmt::Display for SocketError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UcredFailed(e) => write!(f, "peer credential query failed: {e}"),
            Self::PidInvalid(pid) => write!(f, "kernel reported an invalid peer pid: {pid}"),
            Self::DirectoryNotFound(p) => write!(f, "runtime directory not found: {p}"),
            Self::UnsupportedPlatform => write!(f, "unsupported platform for IPC socket"),
            Self::Io(e) => write!(f, "socket I/O error: {e}"),
        }
    }
}

impl std::error::Error for SocketError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::UcredFailed(e) | Self::Io(e) => Some(e),
            Self::PidInvalid(_) | Self::DirectoryNotFound(_) | Self::UnsupportedPlatform => None,
        }
    }
}

/// The credentials of the process at one end of a Unix domain socket: its
/// effective uid and, where the platform reports it, its pid.
///
/// A peer's credentials are the kernel's, latched when it connected: a
/// peer that changes uid or executes another program afterwards keeps
/// them. They come from tokio's `UnixStream::peer_cred`, which queries
/// `SO_PEERCRED` on Linux, Android, OpenBSD, Redox, Haiku and Cygwin;
/// `LOCAL_PEEREPID` and `getpeereid` on macOS, iOS, tvOS, watchOS and
/// visionOS; `LOCAL_PEERCRED` on FreeBSD (the pid from FreeBSD 13);
/// `LOCAL_PEEREID` on NetBSD; `getpeerucred` on Solaris and illumos; and
/// `getpeereid`, which carries no pid, on DragonFly, AIX and QNX.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeerCredentials {
    /// The process id, `None` where the platform does not report a peer's.
    pub pid: Option<u32>,
    pub uid: u32,
}

impl PeerCredentials {
    /// Credentials for the current process, used for Noise prologue construction.
    #[must_use]
    pub fn local() -> Self {
        Self {
            pid: Some(std::process::id()),
            uid: current_uid(),
        }
    }
}

/// The kernel's credentials for the peer of a connected Unix domain socket.
///
/// # Errors
///
/// `UcredFailed` when the kernel query fails; `PidInvalid` when it reports
/// a negative pid.
#[cfg(all(
    unix,
    not(any(
        target_os = "espidf",
        target_os = "fuchsia",
        target_os = "hurd",
        target_os = "nuttx",
        target_os = "vita"
    ))
))]
pub fn extract_ucred(stream: &tokio::net::UnixStream) -> Result<PeerCredentials, SocketError> {
    let cred = stream.peer_cred().map_err(SocketError::UcredFailed)?;
    let pid = match cred.pid() {
        None => None,
        Some(pid) => Some(u32::try_from(pid).map_err(|_| SocketError::PidInvalid(i64::from(pid)))?),
    };
    Ok(PeerCredentials {
        pid,
        uid: cred.uid(),
    })
}

/// On these targets tokio reports uid 0 and no pid for every peer without
/// asking a kernel: there are no peer credentials to admit a peer on.
///
/// # Errors
///
/// Always `UnsupportedPlatform`.
#[cfg(any(
    target_os = "espidf",
    target_os = "fuchsia",
    target_os = "hurd",
    target_os = "nuttx",
    target_os = "vita"
))]
pub fn extract_ucred(_stream: &tokio::net::UnixStream) -> Result<PeerCredentials, SocketError> {
    Err(SocketError::UnsupportedPlatform)
}

#[cfg(unix)]
fn current_uid() -> u32 {
    rustix::process::getuid().as_raw()
}

#[cfg(not(unix))]
fn current_uid() -> u32 {
    0
}

/// Platform-appropriate IPC socket path derived from trusted system variables.
pub fn socket_path() -> Result<PathBuf, SocketError> {
    #[cfg(target_os = "linux")]
    {
        let runtime = std::env::var("XDG_RUNTIME_DIR")
            .map_err(|_| SocketError::DirectoryNotFound("$XDG_RUNTIME_DIR not set".into()))?;
        Ok(PathBuf::from(runtime).join("rekindle/daemon.sock"))
    }

    #[cfg(target_os = "macos")]
    {
        let home = std::env::var("HOME")
            .map_err(|_| SocketError::DirectoryNotFound("$HOME not set".into()))?;
        Ok(PathBuf::from(home).join("Library/Application Support/rekindle/daemon.sock"))
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        Err(SocketError::UnsupportedPlatform)
    }
}

/// Parent directory of the socket path, used for key file storage.
pub fn runtime_dir() -> Result<PathBuf, SocketError> {
    let sock = socket_path()?;
    Ok(sock.parent().expect("socket_path always has a parent").to_owned())
}

/// Set SO_SNDBUF and SO_RCVBUF on a Unix stream. The kernel doubles the value
/// internally and clamps to wmem_max/rmem_max. Errors are silently ignored —
/// the kernel's default is acceptable if the setsockopt fails.
#[cfg(unix)]
#[allow(unsafe_code)]
pub fn apply_socket_options(
    stream: &tokio::net::UnixStream,
    sndbuf: Option<u32>,
    rcvbuf: Option<u32>,
) {
    use std::os::unix::io::AsRawFd;
    let fd = stream.as_raw_fd();
    #[allow(clippy::cast_possible_truncation)]
    let socklen = std::mem::size_of::<libc::c_int>() as libc::socklen_t;

    if let Some(val) = sndbuf {
        // SAFETY: setsockopt with SOL_SOCKET + SO_SNDBUF on a valid fd.
        unsafe {
            #[allow(clippy::cast_possible_wrap)]
            let v = val as libc::c_int;
            libc::setsockopt(
                fd, libc::SOL_SOCKET, libc::SO_SNDBUF,
                (&raw const v).cast::<libc::c_void>(), socklen,
            );
        }
    }
    if let Some(val) = rcvbuf {
        // SAFETY: setsockopt with SOL_SOCKET + SO_RCVBUF on a valid fd.
        unsafe {
            #[allow(clippy::cast_possible_wrap)]
            let v = val as libc::c_int;
            libc::setsockopt(
                fd, libc::SOL_SOCKET, libc::SO_RCVBUF,
                (&raw const v).cast::<libc::c_void>(), socklen,
            );
        }
    }
}
