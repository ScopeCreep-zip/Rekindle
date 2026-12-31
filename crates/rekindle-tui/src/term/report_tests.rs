use std::ffi::OsStr;
use std::path::Path;

use zeroize::Zeroizing;

use super::{command, Doing, Reporter, Resume, TerminalStatus, Wants};

/// The token, pid and time of the examples the protocol publishes.
const TOKEN: &str = "dummy-token-replace-me";
const PID: u32 = 74877;
const AT: u64 = 1_795_543_200;

const IDLE: TerminalStatus = TerminalStatus {
    doing: Doing::Idle,
    says: None,
};

fn resume(words: &[&str]) -> Resume {
    Resume {
        token: Zeroizing::new(TOKEN.to_owned()),
        command: words.iter().map(|word| (*word).to_owned()).collect(),
    }
}

fn reporter() -> Reporter {
    let command = vec!["rekindle-tui".to_owned()];
    Reporter::new(Some(TOKEN.to_owned()), Some(command))
}

/// The proofs are the ones the protocol's own examples carry.
#[test]
fn a_resume_report_is_proved_as_the_protocol_does_it() {
    let resume = resume(&["nvim"]);
    let argv =
        "argv=bnZpbQ==,LVM=,L2hvbWUvdXNlci8ubG9jYWwvc3RhdGUvbnZpbS9zZXNzaW9ucy84ZjJjMWQudmlt";
    assert_eq!(
        resume.proved(PID, AT, argv),
        format!(
            "\x1b]7577;pid=74877:time=1795543200:{argv}:mac=9dbb99bfb856749a87563839d7ce9062818d78cf25909db93f309e0cd3b1909b\x1b\\"
        )
    );
    assert_eq!(
        resume.cleared(PID, AT),
        "\x1b]7577;pid=74877:time=1795543200:clear=1:mac=c30603369f98fef581a4098be889175b0c74f0641e49f8b25f4326cb38f97c93\x1b\\"
    );
}

#[test]
fn a_status_is_told_as_the_protocol_writes_it() {
    let blocked = TerminalStatus {
        doing: Doing::Blocked(Wants::Auth),
        says: Some("Password required to install updates"),
    };
    assert_eq!(
        blocked.sequence(),
        "\x1b]7501;state=blocked:kind=auth:app=rekindle:msg=UGFzc3dvcmQgcmVxdWlyZWQgdG8gaW5zdGFsbCB1cGRhdGVz\x1b\\"
    );
    assert_eq!(IDLE.sequence(), "\x1b]7501;state=idle:app=rekindle\x1b\\");
}

/// The token proves a report and is never in one.
#[test]
fn only_what_changed_is_told_and_the_token_never_is() {
    let mut reporter = reporter();
    let first = reporter.tell(IDLE, Some("a1"), PID, Some(AT));
    assert!(first.contains("7501") && first.contains("argv="));
    assert!(!first.contains(TOKEN));
    assert_eq!(reporter.tell(IDLE, Some("a1"), PID, Some(AT + 1)), "");
    let moved = reporter.tell(IDLE, Some("b2"), PID, Some(AT + 2));
    assert!(!moved.contains("7501") && moved.contains("argv="));
}

/// A lock takes the session off the screen and not out of the way back.
#[test]
fn a_locked_client_still_comes_back_to_its_session() {
    let mut reporter = reporter();
    reporter.tell(IDLE, Some("a1"), PID, Some(AT));
    let locked = TerminalStatus {
        doing: Doing::Blocked(Wants::Auth),
        says: None,
    };
    let told = reporter.tell(locked, None, PID, Some(AT + 1));
    assert!(told.contains("kind=auth") && !told.contains("7577"));
}

/// A report without the time cannot be proved. It is owed, not dropped.
#[test]
fn a_session_is_told_once_there_is_a_time_to_prove_it_with() {
    let mut reporter = reporter();
    let early = reporter.tell(IDLE, Some("a1"), PID, None);
    assert!(early.contains("7501") && !early.contains("7577"));
    assert!(reporter
        .tell(IDLE, Some("a1"), PID, Some(AT))
        .contains("argv="));
}

#[test]
fn leaving_takes_back_what_was_told_and_nothing_else() {
    let mut reporter = reporter();
    assert_eq!(reporter.leave(PID, Some(AT)), "", "nothing was told");
    reporter.tell(IDLE, Some("a1"), PID, Some(AT));
    let left = reporter.leave(PID, Some(AT));
    assert!(left.contains("7501;state=clear") && left.contains("clear=1"));
}

#[test]
fn regaining_the_terminal_repeats_both_reports_once() {
    let mut reporter = reporter();
    reporter.tell(IDLE, Some("a1"), PID, Some(AT));
    reporter.regained();
    let repeated = reporter.tell(IDLE, Some("a1"), PID, Some(AT + 1));
    assert!(repeated.contains("7501;state=idle"));
    assert!(repeated.contains("argv="));
    assert!(repeated.contains(&format!("time={}", AT + 1)));
    assert_eq!(reporter.tell(IDLE, Some("a1"), PID, Some(AT + 2)), "");
}

#[test]
fn regaining_while_locked_retains_the_session_until_time_is_available() {
    let mut reporter = reporter();
    reporter.tell(IDLE, Some("a1"), PID, Some(AT));
    reporter.regained();
    let locked = TerminalStatus {
        doing: Doing::Blocked(Wants::Auth),
        says: None,
    };
    let early = reporter.tell(locked, None, PID, None);
    assert!(early.contains("kind=auth"));
    assert!(!early.contains("7577"));
    let repeated = reporter.tell(locked, None, PID, Some(AT + 1));
    assert!(repeated.contains("argv="));
    assert!(repeated.contains("YTE="), "retained session argument");
    assert_eq!(reporter.tell(locked, None, PID, Some(AT + 2)), "");
    let left = reporter.leave(PID, Some(AT + 3));
    assert!(left.contains("state=clear") && left.contains("clear=1"));
    reporter.regained();
    assert!(!reporter
        .tell(IDLE, None, PID, Some(AT + 4))
        .contains("argv="));
}

/// A terminal that gives no token, or none that can be one, is told only
/// what the client is doing.
#[test]
fn without_a_token_no_command_is_told() {
    let command = || Some(vec!["rekindle-tui".to_owned()]);
    let long = "a".repeat(65);
    for token in [None, Some(""), Some("too-short"), Some(long.as_str())] {
        let mut reporter = Reporter::new(token.map(str::to_owned), command());
        let told = reporter.tell(IDLE, Some("a1"), PID, Some(AT));
        assert!(told.contains("7501") && !told.contains("7577"), "{token:?}");
    }
}

#[test]
fn a_command_too_long_to_tell_clears_the_earlier_one() {
    let told = resume(&["rekindle-tui", &"x".repeat(2048)]).attaching(PID, AT, "a1");
    assert!(told.contains("clear=1") && !told.contains("argv="));
}

#[test]
fn a_program_is_named_so_that_it_is_found_again() {
    let bare = command(OsStr::new("rekindle-tui"), None);
    assert_eq!(bare, Some(vec!["rekindle-tui".to_owned()]));
    let words = command(
        OsStr::new("target/rekindle-tui"),
        Some(Path::new("mine.toml")),
    )
    .expect("a command");
    assert!(Path::new(&words[0]).is_absolute());
    assert_eq!(words[1], "--config");
    assert!(Path::new(&words[2]).is_absolute());
    for refused in ["", "-rekindle", "rekindle\ntui"] {
        assert_eq!(command(OsStr::new(refused), None), None, "{refused:?}");
    }
}
