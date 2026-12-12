//! The macOS watchdog over a child whose memory it can predict: `perl`
//! fills a 32 MiB string, four times an 8 MiB cap, whatever the build's
//! optimization (the helper's own decode outran the 10 ms poll once the skin
//! crates were built at opt-level 3).

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use rustix::process::{waitid, Pid, WaitId, WaitIdOptions};

use super::{wait, HelperError, HelperOpts};

const TEST_FOOTPRINT_CAP: u64 = 8 * 1024 * 1024;

fn opts() -> HelperOpts {
    HelperOpts {
        path: PathBuf::from("/usr/bin/perl"),
        timeout: Duration::from_secs(30),
        footprint_cap: TEST_FOOTPRINT_CAP,
    }
}

/// `perl` filling 32 MiB, then running `then`.
fn filling(then: &str) -> Child {
    Command::new("/usr/bin/perl")
        .arg("-e")
        .arg(format!("my $x = \"a\" x (32 << 20); {then}"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

fn pid(child: &Child) -> Pid {
    Pid::from_raw(i32::try_from(child.id()).unwrap()).unwrap()
}

/// A helper that went over its cap and exited 0 before the watchdog first
/// looked is refused all the same, and reaped: the exit is seen first
/// (left unreaped here, as the watchdog leaves it), then its lifetime peak.
/// `validate` returns this error before it reads the helper's answer
/// (`let status = status?;`), so the output is never used.
#[test]
fn a_helper_over_its_cap_that_exits_before_the_first_poll_is_refused() {
    let mut child = filling("exit 0;");
    let exited = waitid(
        WaitId::Pid(pid(&child)),
        WaitIdOptions::EXITED | WaitIdOptions::NOWAIT,
    )
    .unwrap();
    assert!(exited.is_some(), "perl had not exited");
    let out = wait(&mut child, &opts());
    assert!(
        matches!(out, Err(HelperError::MemoryExceeded { cap: TEST_FOOTPRINT_CAP, footprint }) if footprint > TEST_FOOTPRINT_CAP),
        "{out:?}"
    );
    // Reaped: no child of that pid is left to wait for.
    assert!(waitid(
        WaitId::Pid(pid(&child)),
        WaitIdOptions::EXITED | WaitIdOptions::NOHANG,
    )
    .is_err());
}

/// A helper still running over its cap is killed at a poll, not judged only
/// when it exits: this one would sleep 20 s past its fill.
#[test]
fn a_running_helper_over_its_cap_is_killed_at_a_poll() {
    let mut child = filling("sleep 20;");
    let started = Instant::now();
    let out = wait(&mut child, &opts());
    assert!(
        matches!(out, Err(HelperError::MemoryExceeded { cap: TEST_FOOTPRINT_CAP, footprint }) if footprint > TEST_FOOTPRINT_CAP),
        "{out:?}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "not killed while running"
    );
}

/// Under its cap the helper's exit is returned once its final peak is read.
#[test]
fn a_helper_under_its_cap_is_reaped_with_its_status() {
    let mut child = Command::new("/usr/bin/perl")
        .arg("-e")
        .arg("exit 3;")
        .spawn()
        .unwrap();
    let mut roomy = opts();
    roomy.footprint_cap = super::FOOTPRINT_BYTES;
    let status = wait(&mut child, &roomy).unwrap();
    assert_eq!(status.code(), Some(3));
}
