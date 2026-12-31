use crossterm::event::{Event as Input, KeyCode, KeyEvent, KeyModifiers};
use rekindle_client::attach::{Event, Refused, State, Update};
use rekindle_client::spawn::Started;

use super::tabs_tests::app;
use crate::input::action::Action;
use crate::jobs::Done;
use crate::overlay::prompt::Asking;
use crate::overlay::Over;

#[tokio::test]
async fn mismatch_prompts_directly_and_no_does_not_repeat_or_restart() {
    let mut app = app();
    let attempt = app.attached.attachment().attempt();
    app.attached
        .step(Event::Refused(attempt, Refused::OtherBuild));
    for _ in 0..2 {
        let update = app.attached.next().await;
        app.update(update);
    }
    let Some(Over::Prompt(prompt)) = app.focus.top() else {
        panic!("mismatch must ask without page navigation")
    };
    assert!(matches!(prompt.asking, Asking::RestartDaemon));
    assert!(!app.jobs.is_restarting());
    app.input(Input::Key(KeyEvent::new(
        KeyCode::Char('n'),
        KeyModifiers::NONE,
    )));
    app.input(Input::Key(KeyEvent::new(
        KeyCode::Enter,
        KeyModifiers::NONE,
    )));
    assert!(app.focus.top().is_none());
    app.update(Update::Attachment);
    assert!(app.focus.top().is_none(), "declining is not a prompt loop");
    assert!(!app.jobs.is_restarting());
}

#[tokio::test]
async fn yes_starts_one_job_and_keeps_progress_in_the_confirmation_surface() {
    let mut app = app();
    app.prompt(Asking::RestartDaemon, "");
    app.input(Input::Key(KeyEvent::new(
        KeyCode::Char('y'),
        KeyModifiers::NONE,
    )));
    app.input(Input::Key(KeyEvent::new(
        KeyCode::Enter,
        KeyModifiers::NONE,
    )));
    assert!(app.jobs.is_restarting());
    let Some(Over::Prompt(prompt)) = app.focus.top() else {
        panic!("progress retains the active surface")
    };
    assert!(prompt.pending);
    let id = prompt.id;
    app.act(Action::Accept);
    let Some(Over::Prompt(prompt)) = app.focus.top() else {
        panic!("duplicate confirmation retains progress")
    };
    assert_eq!(prompt.id, id);
    assert!(prompt.pending);
    // No yield: the real service job is dropped before it can execute.
}

#[tokio::test]
async fn successful_restart_reconnects_without_another_user_action() {
    let mut app = app();
    let attempt = app.attached.attachment().attempt();
    app.attached
        .step(Event::Refused(attempt, Refused::OtherBuild));
    app.prompt(Asking::RestartDaemon, "y");
    app.done(Done::Restarted(Ok(Started::Spawned { pid: 123 })));
    assert!(matches!(
        app.attached.attachment().state(),
        State::Opening { .. }
    ));
    assert!(app.focus.top().is_none());
}

#[tokio::test]
async fn incompatible_replacement_shows_remediation_without_another_restart_prompt() {
    let mut app = app();
    app.prompt(Asking::RestartDaemon, "y");
    app.done(Done::Restarted(Err(
        rekindle_client::ClientError::StaleDaemon {
            daemon: "rekindled".into(),
            client: "client release=0.1.0 commit=abc committed=2026-12-30T00:00:00+00:00 dirty"
                .into(),
            host: "service release=0.1.0 commit=def committed=2026-12-29T00:00:00+00:00 clean"
                .into(),
        },
    )));
    let Some(Over::Prompt(prompt)) = app.focus.top() else {
        panic!("failure must be shown directly")
    };
    let Asking::ServiceError(message) = &prompt.asking else {
        panic!("incompatible installed binaries require repair, not another restart")
    };
    assert!(message.contains("incompatible installed service"));
    assert!(message.contains("commit=abc"));
    assert!(message.contains("commit=def"));
    assert!(message.contains(crate::overlay::page::connection::BUILD));
    assert!(!prompt.takes_text());
    app.act(Action::Accept);
    assert!(app.focus.top().is_none());
    assert!(!app.jobs.is_restarting());
}
