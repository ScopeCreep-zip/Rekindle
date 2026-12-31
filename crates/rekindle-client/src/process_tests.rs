use std::process::Command;

use super::{is_daemon, is_gone, tell_to_stop};

#[test]
fn a_process_is_told_to_stop_and_seen_to_be_gone_before_it_is_waited_for() {
    let mut child = Command::new("sleep").arg("60").spawn().expect("a process");
    let pid = child.id();
    assert!(!is_gone(pid));
    tell_to_stop(pid).expect("it is ours");
    let began = std::time::Instant::now();
    while !is_gone(pid) {
        assert!(began.elapsed().as_secs() < 10, "it ends when it is told");
        std::thread::yield_now();
    }
    assert!(!child.wait().expect("its end").success());
    assert!(is_gone(pid), "and after it is waited for");
}

/// Only the background host is replaced. This process, like the desktop
/// app, is not one.
#[test]
fn only_rekindled_is_the_daemon() {
    assert!(!is_daemon(std::process::id()));
    let dir = tempfile::tempdir().expect("a folder");
    let sleep = std::env::var_os("PATH")
        .and_then(|path| {
            std::env::split_paths(&path)
                .map(|folder| folder.join("sleep"))
                .find(|file| file.is_file())
        })
        .expect("sleep is on the path");
    let named = dir.path().join("rekindled");
    std::os::unix::fs::symlink(sleep, &named).expect("a link");
    // A program that is many in one picks by the name it is run as.
    let mut child = std::os::unix::process::CommandExt::arg0(&mut Command::new(&named), "sleep")
        .arg("60")
        .spawn()
        .expect("a process");
    // The system names a process a moment after it is started.
    let began = std::time::Instant::now();
    while !is_daemon(child.id()) {
        assert!(began.elapsed().as_secs() < 10, "it goes by its name");
        std::thread::yield_now();
    }
    child.kill().expect("it is ours");
    child.wait().expect("its end");
}
