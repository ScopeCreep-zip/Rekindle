//! What a frontend asks the system about the process that serves the bus:
//! whether it is a background `rekindled`, how it is told to stop, and
//! whether it is gone.

use rustix::process::{kill_process, test_kill_process, Pid, Signal};

use crate::ClientError;

/// The name a background host runs under. The desktop app serves the bus
/// too, under its own.
const DAEMON: &str = "rekindled";

fn process(pid: u32) -> Option<Pid> {
    i32::try_from(pid).ok().and_then(Pid::from_raw)
}

/// Send the process `pid` the signal a host stops on.
///
/// # Errors
/// There is no such process, or it is not ours to signal.
pub(crate) fn tell_to_stop(pid: u32) -> Result<(), ClientError> {
    let process =
        process(pid).ok_or_else(|| ClientError::Spawn(format!("{pid} is not a process id")))?;
    kill_process(process, Signal::TERM).map_err(|e| {
        ClientError::Spawn(format!(
            "rekindled (pid {pid}) could not be told to stop: {e}"
        ))
    })
}

/// Whether the process `pid` has ended, so that what it held is free. One
/// that ended and was not yet waited for by its parent holds nothing.
pub(crate) fn is_gone(pid: u32) -> bool {
    let ended = |process| test_kill_process(process) == Err(rustix::io::Errno::SRCH);
    process(pid).is_none_or(ended) || is_unreaped(pid)
}

#[cfg(target_os = "linux")]
fn is_unreaped(pid: u32) -> bool {
    // The state is the first field after the name, which is in brackets
    // and may hold anything.
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        stat.rsplit_once(')')
            .is_some_and(|(_, fields)| fields.trim_start().starts_with('Z'))
    })
}

#[cfg(not(target_os = "linux"))]
fn is_unreaped(pid: u32) -> bool {
    said_of(pid, "stat=").is_some_and(|state| state.starts_with('Z'))
}

/// Whether the process `pid` is a background host, which a frontend may
/// replace, and not an app with windows a person is using.
pub(crate) fn is_daemon(pid: u32) -> bool {
    name(pid).is_some_and(|name| name == DAEMON)
}

#[cfg(target_os = "linux")]
fn name(pid: u32) -> Option<String> {
    let name = std::fs::read_to_string(format!("/proc/{pid}/comm")).ok()?;
    Some(name.trim_end().to_owned())
}

#[cfg(not(target_os = "linux"))]
fn name(pid: u32) -> Option<String> {
    let path = said_of(pid, "comm=")?;
    Some(
        std::path::Path::new(&path)
            .file_name()?
            .to_str()?
            .to_owned(),
    )
}

/// One field `ps` gives of the process `pid`.
#[cfg(not(target_os = "linux"))]
fn said_of(pid: u32, field: &str) -> Option<String> {
    let said = std::process::Command::new("/bin/ps")
        .env_remove("OSC7577_TOKEN")
        .args(["-o", field, "-p", &pid.to_string()])
        .output()
        .ok()?;
    let said = String::from_utf8(said.stdout).ok()?.trim().to_owned();
    (!said.is_empty()).then_some(said)
}

#[cfg(test)]
#[path = "process_tests.rs"]
mod tests;
