use super::{panes, Driver, SAID};
use crate::a11y::door::{DoorAnswer, What};
use crate::a11y::Asked;

/// The terminal around the client can say that it waits for its person, and
/// that it no longer does.
#[tokio::test]
async fn the_terminal_is_told_that_an_unlock_is_waited_for_and_then_that_it_is_not() {
    use crate::term::{Doing, Wants};

    let mut ann = Driver::start(false).await;
    ann.unlock().await;
    ann.until("Bob is listed", |screen| screen.contains("Bob"))
        .await;
    let told = ann.shown.told.borrow();
    let locked = told
        .iter()
        .position(|(status, _)| status.doing == Doing::Blocked(Wants::Auth))
        .expect("the lock was told");
    assert!(!told[locked].1, "no session is shown while it is locked");
    let (last, attached) = told.last().expect("something was told");
    assert_eq!(last.doing, Doing::Idle);
    assert!(attached, "and there is one to come back to");
}

#[tokio::test]
async fn focusing_a_sidebar_item_selects_without_opening_and_activation_runs_once() {
    let mut ann = Driver::start(false).await;
    ann.unlock().await;
    ann.until_tree("Bob in sidebar", |tree| tree.contains("Bob"))
        .await;
    let bob = ann.node(&[" item ", "Bob"]);
    ann.ask.send(Asked::Focus(bob)).expect("semantic request");
    ann.until_tree("Bob focused", |tree| {
        tree.lines()
            .any(|line| line.contains("Bob") && line.contains("*focused"))
    })
    .await;
    assert_eq!(
        panes(&ann.shown.text.borrow()),
        0,
        "focus must not open a conversation"
    );
    let result = ann
        .request(
            ann.shown.revision.get(),
            What::Act {
                node: bob,
                action: "open".to_owned(),
            },
        )
        .await;
    assert!(
        matches!(result, DoorAnswer::Done { .. } | DoorAnswer::Unchanged),
        "{result:?}"
    );
    ann.until("one conversation opens", |screen| panes(screen) == 1)
        .await;
    let composer = ann.node(&[" composer ", "\"Message\""]);
    ann.ask
        .send(Asked::Focus(composer))
        .expect("focus composer");
    ann.until_tree("composer owns input", |tree| {
        tree.lines()
            .any(|line| line.contains(" composer ") && line.contains("*focused"))
    })
    .await;
    let result = ann
        .request(
            ann.shown.revision.get(),
            What::Text("unsent draft".to_owned()),
        )
        .await;
    assert!(matches!(result, DoorAnswer::Done { .. }), "{result:?}");
    let message = ann.node(&[" message ", SAID]);
    ann.ask.send(Asked::Focus(message)).expect("focus message");
    ann.until_tree("message owns input", |tree| {
        tree.lines()
            .any(|line| line.contains(" message ") && line.contains("*focused"))
    })
    .await;
    assert!(ann.shown.text.borrow().contains("unsent draft"));
    assert_eq!(ann.shown.tree.borrow().matches("*focused").count(), 1);
}
