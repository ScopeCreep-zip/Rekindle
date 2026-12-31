use super::{daemon_command, detached};
use std::ffi::OsStr;
use std::path::Path;

#[test]
fn every_host_launch_removes_terminal_resume_authority() {
    for command in [
        daemon_command(Path::new("rekindled")),
        detached(Path::new("rekindled")),
    ] {
        assert!(
            command
                .get_envs()
                .any(|(name, value)| { name == OsStr::new("OSC7577_TOKEN") && value.is_none() }),
            "Host launch must explicitly remove an inherited resume token"
        );
    }
}
