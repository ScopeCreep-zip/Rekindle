use clap::Parser;

use super::AgentCmd;
use crate::cli::{Cli, Command};

#[test]
fn registration_requires_both_target_key_and_scopes() {
    let key = "ab".repeat(32);
    assert!(Cli::try_parse_from([
        "rekindle",
        "agent",
        "register",
        "reader",
        "--public-key",
        &key,
    ])
    .is_err());
    assert!(Cli::try_parse_from([
        "rekindle",
        "agent",
        "register",
        "reader",
        "--capability",
        "friends:read",
    ])
    .is_err());
    let parsed = Cli::try_parse_from([
        "rekindle",
        "agent",
        "register",
        "reader",
        "--public-key",
        &key,
        "--capability",
        "friends:read,network:read",
    ])
    .unwrap();
    let Some(Command::Agent(AgentCmd::Register {
        public_key,
        capability,
        ..
    })) = parsed.command
    else {
        panic!("expected registration command");
    };
    assert_eq!(public_key, key);
    assert_eq!(capability, ["friends:read", "network:read"]);
}

#[test]
fn worker_script_arguments_cannot_replace_the_scoped_credential() {
    let parsed = Cli::try_parse_from([
        "rekindle",
        "--agent",
        "reader",
        "--no-input",
        "do",
        "--worker",
        "program with spaces.lua",
        "--",
        "--agent",
        "client",
    ])
    .unwrap();
    assert_eq!(parsed.agent.as_deref(), Some("reader"));
    let Some(Command::Do(script)) = parsed.command else {
        panic!("expected Lua command");
    };
    assert!(script.worker);
    assert_eq!(script.args, ["--agent", "client"]);
}
