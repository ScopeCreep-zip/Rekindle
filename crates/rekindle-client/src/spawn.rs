//! Starting `rekindled` on demand.
//!
//! A frontend that needs the daemon starts it, as gpg starts gpg-agent
//! ("automatically started on demand … no reason to start it manually",
//! GnuPG manual). The daemon's node lock settles a race between two
//! frontends starting it at once: the loser exits, and the frontend keeps
//! polling the bus until the winner answers or the deadline passes.
//!
//! A daemon left running by an earlier build is the same daemon to whoever
//! starts a frontend: it is replaced by the one beside the frontend, and
//! nobody is asked to find or stop it ([`OtherBuild::Replace`]).

use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

#[cfg(unix)]
use crate::process;
use crate::{ClientError, DaemonClient};

/// How long a start may take before the bus answers.
pub const DEFAULT_READY_TIMEOUT: Duration = Duration::from_secs(15);
const POLL_INTERVAL: Duration = Duration::from_millis(200);
/// How long a host that was told to stop may take to close its bus.
#[cfg(unix)]
const STOP_TIMEOUT: Duration = Duration::from_secs(15);

/// Where `rekindled` is and how long to wait for it.
#[derive(Debug, Clone)]
pub struct SpawnOpts {
    pub daemon_path: PathBuf,
    pub ready_timeout: Duration,
}

impl SpawnOpts {
    /// `rekindled` beside the running executable, as every package ships it.
    ///
    /// # Errors
    /// The executable path is unknown, or `rekindled` is not beside it.
    pub fn beside_current_exe() -> Result<Self, ClientError> {
        let exe = std::env::current_exe()
            .map_err(|e| ClientError::Spawn(format!("cannot locate this executable: {e}")))?;
        let dir = exe.parent().ok_or_else(|| {
            ClientError::Spawn(format!("{} has no parent directory", exe.display()))
        })?;
        let daemon_path = dir.join(format!("rekindled{}", std::env::consts::EXE_SUFFIX));
        if !daemon_path.is_file() {
            return Err(ClientError::Spawn(format!(
                "rekindled not found at {} — install the rekindle-daemon package",
                daemon_path.display()
            )));
        }
        Ok(Self {
            daemon_path,
            ready_timeout: DEFAULT_READY_TIMEOUT,
        })
    }
}

/// What a detached start found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Started {
    /// A daemon was already answering.
    AlreadyRunning,
    /// This call started one.
    Spawned { pid: u32 },
}

/// What becomes of a running daemon of another build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OtherBuild {
    /// It is stopped and ours takes its place: a person asked for this
    /// frontend. An app with windows that serves the bus is never stopped.
    Replace,
    /// It stays, and the mismatch is the error: a frontend that lost its
    /// link connects again by itself, and two builds doing that would stop
    /// each other's daemon without end.
    Leave,
}

/// Connect to the daemon, starting it first if none is running.
///
/// # Errors
/// The daemon cannot be started or does not answer within the deadline, or
/// another build is running and is not replaced.
pub async fn connect_or_spawn(
    opts: &SpawnOpts,
    other_build: OtherBuild,
) -> Result<DaemonClient, ClientError> {
    match DaemonClient::connect().await {
        Err(mismatch @ ClientError::BuildMismatch { .. }) if other_build == OtherBuild::Replace => {
            replace(mismatch).await?;
            start_detached(opts).await?;
        }
        Ok(client) => {
            // A daemon still starting answers 503 until its subscriber is up.
            client.shutdown().await;
            wait_until_answering(Instant::now() + opts.ready_timeout).await?;
        }
        Err(ClientError::NotRunning { .. }) => {
            start_detached(opts).await?;
        }
        Err(other) => return Err(other),
    }
    DaemonClient::connect().await
}

/// Whether a daemon is up and serving: it answers `Status`.
///
/// # Errors
/// A daemon of another build is serving. Waiting does not change that, so
/// it is said at once and never taken for one that is still starting.
async fn answering() -> Result<bool, ClientError> {
    let client = match DaemonClient::connect().await {
        Ok(client) => client,
        Err(other_build @ ClientError::BuildMismatch { .. }) => return Err(other_build),
        Err(_) => return Ok(false),
    };
    let answered = client
        .request_ok(rekindle_ipc::protocol::IpcRequest::from(
            rekindle_ipc::protocol::node::Status,
        ))
        .await
        .is_ok();
    client.shutdown().await;
    Ok(answered)
}

/// Stop the daemon of another build, so that ours can take its place.
///
/// # Errors
/// `mismatch` when what is running is not a background daemon, or this
/// system does not say; otherwise it did not stop.
#[cfg(unix)]
async fn replace(mismatch: ClientError) -> Result<(), ClientError> {
    let Ok(pid) = serving().await else {
        return Err(mismatch);
    };
    if !process::is_daemon(pid) {
        return Err(mismatch);
    }
    tracing::info!(pid, "replacing the daemon of another build");
    stop(pid).await
}

/// This system does not say which process serves the bus.
#[cfg(not(unix))]
async fn replace(mismatch: ClientError) -> Result<(), ClientError> {
    Err(mismatch)
}

/// The process that serves the bus, by the socket's own credentials.
#[cfg(unix)]
async fn serving() -> Result<u32, ClientError> {
    let refused = |why: &str| ClientError::Spawn(why.to_owned());
    let socket = rekindle_ipc::socket_path().map_err(|e| ClientError::Connect(e.to_string()))?;
    let (stream, host) = rekindle_ipc::transport::connect(&socket)
        .await
        .map_err(|e| match &e {
            rekindle_ipc::IpcError::SocketBind { source, .. }
                if matches!(
                    source.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
                ) =>
            {
                ClientError::NotRunning {
                    socket: socket.clone(),
                }
            }
            _ => ClientError::Connect(e.to_string()),
        })?;
    drop(stream);
    if host.uid != rekindle_ipc::PeerCredentials::local().uid {
        return Err(refused("the bus is served by another user"));
    }
    host.pid
        .ok_or_else(|| refused("the system does not say which process serves the bus"))
}

/// Tell the host `pid` to stop, and wait until it is gone: its lock on the
/// data root is free only then.
#[cfg(unix)]
async fn stop(pid: u32) -> Result<(), ClientError> {
    process::tell_to_stop(pid)?;
    let deadline = Instant::now() + STOP_TIMEOUT;
    while !process::is_gone(pid) {
        if Instant::now() > deadline {
            return Err(ClientError::Spawn(format!(
                "rekindled (pid {pid}) was told to stop and still runs after {}s",
                STOP_TIMEOUT.as_secs()
            )));
        }
        tokio::time::sleep(POLL_INTERVAL).await;
    }
    Ok(())
}

/// Stop a running host that cannot be asked to, and return its process id:
/// one of another build, which cannot read a frame of this one, or one that
/// does not answer. It is sent the signal a service manager would send.
///
/// # Errors
/// Nothing serves the bus, another user does, the system does not say
/// which process it is, the signal cannot be sent, or the host is still
/// running at the deadline.
#[cfg(unix)]
pub async fn stop_by_signal() -> Result<u32, ClientError> {
    let pid = serving().await?;
    if !process::is_daemon(pid) {
        return Err(ClientError::Spawn(
            "the service belongs to a desktop app; close that app to stop it".into(),
        ));
    }
    stop(pid).await?;
    Ok(pid)
}

/// Restart the same user's background service, or start it when absent.
/// The caller obtains confirmation before calling this disruptive operation.
/// Socket credentials and the process name are checked before sending SIGTERM.
///
/// # Errors
/// Discovery, ownership, stopping, startup or build compatibility failed.
pub async fn restart(opts: &SpawnOpts) -> Result<Started, ClientError> {
    if !opts.daemon_path.is_file() {
        return Err(ClientError::Spawn(
            "rekindled is missing; install the complete release before restarting".into(),
        ));
    }
    // With nothing to stop, starting is all there is to do, also on a system
    // that gives no way to stop one.
    match DaemonClient::connect().await {
        Err(ClientError::NotRunning { .. }) => return start_detached(opts).await,
        Ok(client) => client.shutdown().await,
        Err(_) => {}
    }
    match stop_by_signal().await {
        Ok(_) | Err(ClientError::NotRunning { .. }) => start_detached(opts).await,
        Err(error) => Err(error),
    }
}

/// End the `rekindled` this process started: told to stop, so that it
/// closes its stores and removes its socket, and ended outright only when
/// it has not stopped by the deadline or cannot be told.
async fn end(child: &mut std::process::Child) {
    #[cfg(unix)]
    if process::tell_to_stop(child.id()).is_ok() {
        let deadline = Instant::now() + STOP_TIMEOUT;
        while Instant::now() < deadline {
            if matches!(child.try_wait(), Ok(Some(_))) {
                return;
            }
            tokio::time::sleep(POLL_INTERVAL).await;
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Stop a running host that cannot be asked to.
///
/// # Errors
/// Always: this system gives no way to find and stop it from here.
#[cfg(not(unix))]
pub async fn stop_by_signal() -> Result<u32, ClientError> {
    Err(ClientError::Spawn(
        "this Rekindle cannot be stopped from here on this system; end rekindled in the task \
         manager"
            .into(),
    ))
}

/// Poll until a daemon answers, or fail at `deadline`.
async fn wait_until_answering(deadline: Instant) -> Result<(), ClientError> {
    while !answering().await? {
        if Instant::now() > deadline {
            return Err(ClientError::Spawn(
                "the daemon is running but did not start answering".into(),
            ));
        }
        tokio::time::sleep(POLL_INTERVAL).await;
    }
    Ok(())
}

/// Start `rekindled` detached and wait until its bus answers. A daemon of
/// another build is replaced: a start is always asked for.
///
/// # Errors
/// The process cannot be spawned, or no daemon answers by the deadline.
pub async fn start_detached(opts: &SpawnOpts) -> Result<Started, ClientError> {
    match answering().await {
        Ok(true) => return Ok(Started::AlreadyRunning),
        Ok(false) => {}
        Err(mismatch) => replace(mismatch).await?,
    }
    let mut child = detached(&opts.daemon_path).spawn().map_err(|e| {
        ClientError::Spawn(format!("cannot start {}: {e}", opts.daemon_path.display()))
    })?;
    let pid = child.id();
    let started = Instant::now();
    let mut exited: Option<ExitStatus> = None;
    loop {
        if exited.is_none() {
            exited = child
                .try_wait()
                .map_err(|e| ClientError::Spawn(format!("rekindled (pid {pid}): {e}")))?;
        }
        let up = match answering().await {
            Ok(up) => up,
            // Another frontend's daemon won the lock, and is another build.
            Err(other_build) if exited.is_some() => return Err(other_build),
            // The `rekindled` beside this executable is another build. The
            // one just started is ended: nothing of this build can use it,
            // and left running it would refuse every later start too.
            Err(ClientError::BuildMismatch { client, host }) => {
                end(&mut child).await;
                return Err(ClientError::StaleDaemon {
                    daemon: opts.daemon_path.clone(),
                    client,
                    host,
                });
            }
            Err(error) => return Err(error),
        };
        if up {
            // Ours exited because another frontend's start won the lock.
            return Ok(match exited {
                Some(_) => Started::AlreadyRunning,
                None => Started::Spawned { pid },
            });
        }
        if started.elapsed() > opts.ready_timeout {
            return Err(ClientError::Spawn(match exited {
                Some(status) => {
                    format!("rekindled exited during startup ({status}); its log says why")
                }
                None => format!(
                    "rekindled (pid {pid}) did not open its bus within {}s",
                    opts.ready_timeout.as_secs()
                ),
            }));
        }
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

/// Become `rekindled` (Unix `exec`), or run it and wait (Windows).
///
/// # Errors
/// The process cannot be started, or exits unsuccessfully.
pub fn run_foreground(daemon_path: &Path) -> Result<(), ClientError> {
    let mut command = daemon_command(daemon_path);
    #[cfg(unix)]
    {
        let error = std::os::unix::process::CommandExt::exec(&mut command);
        Err(ClientError::Spawn(format!(
            "cannot exec {}: {error}",
            daemon_path.display()
        )))
    }
    #[cfg(not(unix))]
    {
        let status = command.status().map_err(|e| {
            ClientError::Spawn(format!("cannot start {}: {e}", daemon_path.display()))
        })?;
        if status.success() {
            Ok(())
        } else {
            Err(ClientError::Spawn(format!(
                "rekindled exited with {status}"
            )))
        }
    }
}

/// Construct either Host launch without the terminal client's resume authority.
fn daemon_command(daemon: &Path) -> Command {
    let mut command = Command::new(daemon);
    // Resume authority belongs to the terminal client, never its background Host.
    command.env_remove("OSC7577_TOKEN");
    command
}

/// A command that outlives this process: no inherited stdio, and its own
/// process group so the terminal's Ctrl-C does not reach it.
fn detached(daemon: &Path) -> Command {
    let mut command = daemon_command(daemon);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    #[cfg(windows)]
    {
        // DETACHED_PROCESS: no console inherited from this terminal.
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        std::os::windows::process::CommandExt::creation_flags(&mut command, DETACHED_PROCESS);
    }
    command
}

#[cfg(test)]
#[path = "spawn_tests.rs"]
mod tests;
