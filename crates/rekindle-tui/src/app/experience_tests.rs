//! What a person, a screen reader and an agent meet beyond one pane of
//! messages: dialogs and notices as things with names, a tab by its number,
//! the next thing that waits, and a link the terminal itself knows.

use super::{is_sent, panes, Driver, SAID};
use crate::a11y::door::{DoorAnswer, Refusal, What};

const LINKED: &str = "the run is at https://example.org/runs/412 now";
const ADDRESS: &str = "https://example.org/runs/412";

/// The lines of the tree that have every one of `words`.
fn lines(tree: &str, words: &[&str]) -> Vec<String> {
    tree.lines()
        .filter(|line| words.iter().all(|word| line.contains(word)))
        .map(str::to_owned)
        .collect()
}

impl Driver {
    async fn let_in(&mut self) {
        self.unlock().await;
        self.until("Bob is listed", |screen| screen.contains("Bob"))
            .await;
    }
}

/// A dialog is not an empty box to whoever cannot see it: it says what it
/// asks, what is typed and what can be chosen, and it alone has the
/// keyboard. A notice is said too, and takes nothing.
#[tokio::test]
async fn a_dialog_says_what_it_shows_and_a_notice_is_heard() {
    let mut ann = Driver::start(false).await;
    ann.let_in().await;
    ann.keys("space g");
    ann.until_tree("the picker is in the tree", |tree| {
        !lines(tree, &[" dialog ", "Go to"]).is_empty()
    })
    .await;
    let tree = ann.shown.tree.borrow().clone();
    let dialog = tree.find(" dialog ").expect("a dialog");
    let (behind, inside) = tree.split_at(dialog);
    assert!(
        inside.contains(" item ") && inside.contains("Bob"),
        "{tree}"
    );
    assert!(inside.contains(" composer "), "what is typed: {tree}");
    assert_eq!(tree.matches("*focused").count(), 1, "{tree}");
    assert!(inside.contains("*focused"), "the dialog has it: {tree}");
    assert!(
        !behind.contains("act:"),
        "nothing behind is offered: {tree}"
    );

    ann.write("bo");
    ann.until_tree("what is typed is said", |tree| {
        !lines(tree, &[" composer ", "= \"bo\""]).is_empty()
    })
    .await;
    ann.keys("esc");
    ann.until_tree("the dialog is gone", |tree| !tree.contains(" dialog "))
        .await;

    // Zooming with no pane open is refused, in a notice.
    ann.keys("ctrl-w z");
    ann.until_tree("the refusal is a node", |tree| {
        !lines(tree, &[" status ", "No pane is open"]).is_empty()
    })
    .await;
    let tree = ann.shown.tree.borrow().clone();
    assert_eq!(tree.matches("*focused").count(), 1, "{tree}");
}

/// One action goes to a tab by number. The number is typed before it or is
/// the digit on its key, and with none it says what to type.
#[tokio::test]
async fn a_tab_is_gone_to_by_its_number() {
    let mut ann = Driver::start(false).await;
    ann.let_in().await;
    ann.keys("g t");
    ann.until("it asks for the number", |screen| {
        screen.contains("Type the tab's number first")
    })
    .await;
    ann.keys("esc 9 g t");
    ann.until("the ninth tab is not there", |screen| {
        screen.contains("There is no such tab")
    })
    .await;
    // The first tab is the one shown: going to it refuses nothing.
    ann.keys("esc esc alt-1");
    ann.keys("j enter");
    ann.until("his message is shown", |screen| panes(screen) == 1)
        .await;
}

/// The key that changes how panels are told apart changes it on screen, at
/// once, and the same key changes it back.
#[tokio::test]
async fn frames_are_drawn_and_taken_away_by_one_key() {
    let mut ann = Driver::start(false).await;
    ann.let_in().await;
    ann.keys("j enter");
    ann.until("his message is shown", |screen| panes(screen) == 1)
        .await;
    // The pane with the keys has a bar before its name.
    let framed = |screen: &str| screen.contains("+- Sidebar -") && screen.contains("+- >Bob -");
    assert!(!framed(&ann.shown.text.borrow()));
    ann.keys("space Y");
    ann.until("every panel is in a frame", framed).await;
    ann.keys("space Y");
    ann.until("no panel is", |screen| !framed(screen)).await;
}

/// "Next that needs you" goes to what is unread and says why it went there.
#[tokio::test]
async fn the_next_thing_that_waits_is_gone_to_and_says_why() {
    let mut ann = Driver::start(false).await;
    ann.let_in().await;
    // His count comes after his name: until then nothing is known to wait.
    ann.until("Bob has something unread", |screen| {
        let mut sidebar = screen.lines().filter_map(|line| line.split('|').next());
        sidebar.any(|row| row.contains("Bob") && row.trim_end().ends_with('1'))
    })
    .await;
    ann.keys("space a");
    ann.until("Bob's message is shown, with the reason", |screen| {
        panes(screen) == 1 && screen.contains("Here because something is unread")
    })
    .await;
    assert!(ann.shown.text.borrow().contains(SAID));
}

/// What a word can become is offered at the cursor. Tab takes it, Escape
/// leaves the word alone, and neither sends or stops the writing.
#[tokio::test]
async fn a_word_is_finished_from_what_is_offered_and_can_be_left_alone() {
    let mut ann = Driver::start(false).await;
    ann.let_in().await;
    ann.keys("j enter");
    ann.until("his message is shown", |screen| panes(screen) == 1)
        .await;
    ann.keys("i");
    ann.write("yes :tad");
    ann.until_tree("emoji are offered beside the composer", |tree| {
        !lines(tree, &[" list ", "\"Emoji\""]).is_empty()
    })
    .await;
    assert_eq!(ann.shown.tree.borrow().matches("*focused").count(), 1);
    ann.keys("tab");
    ann.until_tree("the name became the emoji", |tree| {
        !lines(tree, &[" composer ", "yes 🎉 "]).is_empty()
            && lines(tree, &[" list ", "\"Emoji\""]).is_empty()
    })
    .await;
    ann.write(":tad");
    ann.until_tree("emoji are offered again", |tree| {
        !lines(tree, &[" list ", "\"Emoji\""]).is_empty()
    })
    .await;
    ann.keys("esc");
    ann.until_tree("the word is left as it is", |tree| {
        !lines(tree, &[" composer ", "🎉 :tad"]).is_empty()
            && lines(tree, &[" list ", "\"Emoji\""]).is_empty()
    })
    .await;
    assert!(ann.shown.text.borrow().contains("INSERT"));
}

/// A message is found from anywhere, and choosing it goes to it.
#[tokio::test]
async fn wheeling_over_completion_changes_the_offer_without_sending_the_draft() {
    use crate::pane::completion::{offers, Kind, Token};
    use crossterm::event::{Event, KeyModifiers, MouseEvent, MouseEventKind};
    use rekindle_types::subscription_events::ConversationRef;

    let choices = offers(
        &Token {
            kind: Kind::Emoji,
            start: 0,
            word: "sm".to_owned(),
        },
        &ConversationRef::dm(&"a".repeat(64)),
        &crate::store::Store::default(),
    );
    assert!(choices.len() > 1);
    let mut ann = Driver::start(false).await;
    ann.let_in().await;
    ann.keys("j enter");
    ann.until("conversation", |screen| panes(screen) == 1).await;
    ann.keys("i");
    ann.write(":sm");
    ann.until_tree("completion", |tree| {
        !lines(tree, &[" list ", "\"Emoji\""]).is_empty()
    })
    .await;
    let name = choices[0]
        .row
        .text
        .split_whitespace()
        .last()
        .expect("shortcode");
    let (x, y) = ann
        .shown
        .text
        .borrow()
        .lines()
        .enumerate()
        .find_map(|(y, line)| {
            let (before, _) = line.split_once(name)?;
            Some((before.chars().count(), y))
        })
        .expect("visible offer");
    ann.typed
        .send(Ok(Event::Mouse(MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: u16::try_from(x).expect("column"),
            row: u16::try_from(y).expect("row"),
            modifiers: KeyModifiers::NONE,
        })))
        .expect("wheel input");
    ann.keys("tab");
    let completed = choices[1].text.clone();
    ann.until_tree("wheel-selected completion stays in composer", |tree| {
        !lines(tree, &[" composer ", &completed]).is_empty()
            && lines(tree, &[" list ", "\"Emoji\""]).is_empty()
    })
    .await;
    assert_eq!(panes(&ann.shown.text.borrow()), 1);
    assert!(ann.shown.text.borrow().contains("INSERT"));
}

/// A message is found from anywhere, and choosing it goes to it.
#[tokio::test]
async fn a_message_is_found_in_any_conversation_and_gone_to() {
    let mut ann = Driver::start(false).await;
    ann.let_in().await;
    ann.keys("space F");
    ann.until("it asks for the words", |screen| {
        screen.contains("Find a message in any conversation")
    })
    .await;
    ann.write("tag");
    ann.keys("enter");
    ann.until("what was found is offered", |screen| {
        screen.contains("Found on this device") && screen.contains(SAID)
    })
    .await;
    ann.keys("enter");
    ann.until_tree("the message has the cursor in its conversation", |tree| {
        !lines(tree, &[" message ", SAID, "*focused"]).is_empty()
    })
    .await;
}

/// An address in a message is a region the terminal is told of, and no
/// longer one once a dialog is drawn over the pane.
#[tokio::test]
async fn a_link_reaches_the_terminal_until_something_covers_it() {
    let mut ann = Driver::start(false).await;
    ann.let_in().await;
    ann.keys("j enter");
    ann.until("his message is shown", |screen| panes(screen) == 1)
        .await;
    ann.keys("i");
    ann.write(LINKED);
    ann.keys("enter esc");
    ann.until("the linked message is in the history", |screen| {
        is_sent(screen, LINKED)
    })
    .await;
    let linked = |ann: &Driver| {
        let links = ann.shown.links.borrow();
        links.iter().filter(|(_, to)| to == ADDRESS).count()
    };
    assert!(linked(&ann) >= 1, "{:?}", ann.shown.links.borrow());
    for (run, _) in ann.shown.links.borrow().iter() {
        assert!(
            run.width > 0 && run.height == 1,
            "a run is cells of one row"
        );
    }

    ann.keys("space g");
    ann.until_tree("a dialog is over the pane", |tree| {
        tree.contains(" dialog ")
    })
    .await;
    assert_eq!(linked(&ann), 0, "nothing behind a dialog is a link");
}

/// An agent acts through the door: on a node it was shown, with an action
/// that node offers, against the tree it saw. It gets one answer after the
/// effect, and a refusal changes nothing.
#[tokio::test]
async fn an_agent_acts_through_the_door_and_is_told_what_happened() {
    let mut ann = Driver::start(false).await;
    ann.let_in().await;
    ann.keys("j enter");
    ann.until("his message is shown", |screen| panes(screen) == 1)
        .await;
    let act = |node, action: &str| What::Act {
        node,
        action: action.to_owned(),
    };
    let message = ann.node(&[" message ", SAID]);
    let seen = ann.shown.revision.get();
    let before = ann.shown.tree.borrow().clone();

    // Each refusal says why, and the tree after it is the tree before.
    let stale = ann.request(seen - 1, act(message, "reply")).await;
    assert_eq!(stale, DoorAnswer::Refused(Refusal::Moved { now: seen }));
    let gone = ann
        .request(seen, act(crate::a11y::NodeId(u64::MAX), "reply"))
        .await;
    assert_eq!(gone, DoorAnswer::Refused(Refusal::NoSuchNode));
    let not_offered = ann.request(seen, act(message, "lock")).await;
    assert!(
        matches!(&not_offered, DoorAnswer::Refused(Refusal::NotOffered { offered }) if offered.contains(&"reply")),
        "{not_offered:?}"
    );
    // Text with nothing taking text is refused: it is never read as keys,
    // so `j` here moves no cursor.
    let typed = ann.request(seen, What::Text("j".to_owned())).await;
    assert_eq!(typed, DoorAnswer::Refused(Refusal::NothingTakesText));
    assert_eq!(*ann.shown.tree.borrow(), before, "four refusals, no change");
    assert_eq!(ann.shown.revision.get(), seen);

    // Replying is offered on his message: it is done, at a later revision,
    // and the tree at that revision shows it.
    let done = ann.request(seen, act(message, "reply")).await;
    let DoorAnswer::Done { revision } = done else {
        panic!("replying is done: {done:?}");
    };
    assert!(revision > seen);
    assert_eq!(ann.shown.revision.get(), revision);
    ann.until("the composer answers him", |screen| {
        screen.contains("Reply")
    })
    .await;

    // The request just answered was made against a tree that is gone.
    let late = ann.request(seen, act(message, "copy")).await;
    assert!(
        matches!(late, DoorAnswer::Refused(Refusal::Moved { .. })),
        "{late:?}"
    );
}
