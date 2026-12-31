//! The same session in front of different terminals: narrow, at the
//! measure and wide; with no colour and plain marks, and on every shipped
//! theme with all of both. What a person needs is there on each.

use super::{Driver, Terminal, SAID};
use crate::tokens::{Chrome, Depth, Glyphs, SHIPPED};

/// The widths a pane is judged at: the smallest drawn, one pane at its
/// measure, and room for two.
const WIDTHS: [u16; 3] = [40, 84, 120];

/// Open the conversation with Bob and check what every terminal owes: his
/// message, the mode in words, one thing with the keyboard, and his
/// message in the tree as someone else's words.
async fn conversation_is_usable(on: Terminal, what: &str) -> String {
    let mut ann = Driver::start_on(false, on).await;
    ann.unlock().await;
    ann.until(&format!("Bob is listed, {what}"), |screen| {
        screen.contains("Bob")
    })
    .await;
    ann.keys("j enter");
    ann.until(&format!("his message is shown, {what}"), |screen| {
        screen.contains(SAID)
    })
    .await;
    let screen = ann.shown.text.borrow().clone();
    assert!(
        screen.contains("NORMAL"),
        "{what}: the mode is said\n{screen}"
    );
    let (columns, rows) = on.size;
    assert_eq!(screen.lines().count(), usize::from(rows), "{what}");
    for line in screen.lines() {
        let cells = crate::text::width(line).0;
        assert!(cells <= columns, "{what}: a row of {cells} cells\n{line}");
    }
    let tree = ann.shown.tree.borrow().clone();
    assert_eq!(tree.matches("*focused").count(), 1, "{what}\n{tree}");
    let said = tree.lines().find(|line| line.contains(SAID));
    assert!(
        said.is_some_and(|line| line.contains(" message ") && line.contains("*relayed")),
        "{what}\n{tree}"
    );
    screen
}

#[tokio::test]
async fn a_conversation_is_usable_at_every_width_with_no_colour() {
    for chrome in [Chrome::Quiet, Chrome::Pipes] {
        for columns in WIDTHS {
            let on = Terminal {
                size: (columns, 24),
                theme: None,
                depth: Depth::NoColour,
                glyphs: Glyphs::ASCII,
                chrome,
            };
            let what = format!("{columns} columns, {}", chrome.name());
            let screen = conversation_is_usable(on, &what).await;
            // Framed or not is seen with no colour and plain marks: a
            // frame has corners, and the quiet look has none.
            let framed = screen.contains("+-");
            assert_eq!(framed, chrome == Chrome::Pipes, "{what}\n{screen}");
        }
    }
}

#[tokio::test]
async fn a_conversation_is_usable_on_every_shipped_theme() {
    for chrome in [Chrome::Quiet, Chrome::Pipes] {
        for (name, _) in SHIPPED {
            for depth in [Depth::TrueColour, Depth::Ansi256, Depth::Ansi16] {
                let on = Terminal {
                    size: (84, 24),
                    theme: Some(*name),
                    depth,
                    glyphs: Glyphs::UNICODE,
                    chrome,
                };
                let what = format!("{name} at {depth:?}, {}", chrome.name());
                conversation_is_usable(on, &what).await;
            }
        }
    }
}

/// The framed look says in a pane's frame what the quiet one says in a
/// line: the pane's name is in the edge above it, and the frame is one
/// line wherever two panels meet.
#[tokio::test]
async fn a_frame_carries_the_name_of_its_pane_and_shares_its_seams() {
    let on = Terminal {
        size: (84, 24),
        theme: Some("rekindle-dark"),
        depth: Depth::TrueColour,
        glyphs: Glyphs::UNICODE,
        chrome: Chrome::Pipes,
    };
    let screen = conversation_is_usable(on, "framed").await;
    let named = screen.lines().find(|line| line.contains("Bob ─"));
    assert!(
        named.is_some_and(|line| line.contains('╮')),
        "his name is in a top edge:\n{screen}"
    );
    // What can be done in his pane is in its bottom edge, and not again in
    // the last line, which keeps what is about the client.
    let last = screen.lines().last().unwrap_or_default();
    let edge = screen.lines().find(|line| line.contains("i write"));
    assert!(
        edge.is_some_and(|line| line.contains('╰') && line.contains('╯')),
        "writing is offered in a bottom edge:\n{screen}"
    );
    assert!(
        !last.contains("i write") && last.contains(crate::input::action::Action::Menu.label()),
        "each is said once:\n{screen}"
    );
    assert!(
        !screen.contains("││") && !screen.contains("╮╭"),
        "no seam is drawn twice:\n{screen}"
    );
    for corner in ['╭', '╰', '╯'] {
        assert!(
            screen.contains(corner),
            "{corner} closes a frame:\n{screen}"
        );
    }
}

#[tokio::test]
async fn dialogs_keep_their_controls_and_restore_the_conversation() {
    for chrome in [Chrome::Quiet, Chrome::Pipes] {
        for columns in WIDTHS {
            let mut ann = Driver::start_on(
                false,
                Terminal {
                    size: (columns, 24),
                    theme: None,
                    depth: Depth::NoColour,
                    glyphs: Glyphs::ASCII,
                    chrome,
                },
            )
            .await;
            ann.unlock().await;
            ann.until("Bob is listed", |screen| screen.contains("Bob"))
                .await;
            ann.keys("j enter");
            ann.until("the conversation is shown", |screen| screen.contains(SAID))
                .await;
            ann.keys("space g");
            ann.until("the picker explains filtering", |screen| {
                screen.contains("Type to filter")
            })
            .await;
            let screen = ann.shown.text.borrow().clone();
            let controls = screen
                .lines()
                .find(|line| line.contains("Esc back"))
                .expect("local dismissal");
            assert!(
                controls.contains("Enter"),
                "{columns}, {chrome:?}: {screen}"
            );
            assert!(!screen.lines().last().expect("footer").contains("Esc"));
            if chrome == Chrome::Pipes {
                assert!(
                    controls.contains('+'),
                    "controls are in the bottom frame: {screen}"
                );
            }
            ann.write("bo");
            ann.until("the filter is shown", |screen| screen.contains("> bo"))
                .await;
            ann.keys("esc");
            ann.until("the conversation returns", |screen| {
                screen.contains(SAID) && !screen.contains("Esc back")
            })
            .await;
            assert_eq!(ann.shown.tree.borrow().matches("*focused").count(), 1);
        }
    }
}

#[tokio::test]
async fn preferences_keep_their_place_while_appearance_changes() {
    let mut ann = Driver::start_on(
        false,
        Terminal {
            size: (84, 24),
            theme: Some("rekindle-dark"),
            depth: Depth::TrueColour,
            glyphs: Glyphs::UNICODE,
            chrome: Chrome::Quiet,
        },
    )
    .await;
    ann.unlock().await;
    ann.until("Bob is listed", |screen| screen.contains("Bob"))
        .await;
    ann.keys("j enter");
    ann.until("the conversation is shown", |screen| screen.contains(SAID))
        .await;
    ann.keys("space C");
    ann.until("local preferences open", |screen| {
        screen.contains("Settings") && screen.contains("Appearance")
    })
    .await;
    ann.keys("/");
    ann.write("Theme");
    ann.keys("enter");
    ann.until("theme choices open above preferences", |screen| {
        screen.contains("light") && screen.contains("dark")
    })
    .await;
    ann.keys("esc");
    ann.until("preferences retain their filter", |screen| {
        screen.contains("Settings") && screen.contains("Theme")
    })
    .await;
    ann.keys("ctrl-u");
    ann.write("Panel style");
    ann.keys("enter");
    ann.until("both panel styles are offered in the page", |screen| {
        screen.contains("Accessibility") && screen.contains("  Quiet") && screen.contains("  Pipes")
    })
    .await;
    ann.keys("j enter");
    ann.until("chrome changes without leaving settings", |screen| {
        screen.contains("Panel style saved") && screen.contains('╭')
    })
    .await;
    // The tab stays, and the conversation is behind it as it was.
    ann.keys("esc");
    ann.until("the same conversation returns", |screen| {
        screen.contains(SAID) && !screen.contains("Appearance")
    })
    .await;
    assert_eq!(ann.shown.tree.borrow().matches("*focused").count(), 1);
}

#[tokio::test]
async fn sheet_navigation_search_and_semantic_activation_preserve_the_draft() {
    use crate::a11y::door::{DoorAnswer, What};

    let mut ann = Driver::start(false).await;
    ann.unlock().await;
    ann.until("Bob is listed", |screen| screen.contains("Bob"))
        .await;
    ann.keys("j enter");
    ann.until("conversation owns input", |screen| screen.contains(SAID))
        .await;
    ann.keys("i");
    ann.write("draft survives navigation");
    ann.keys("ctrl-space");
    ann.until("compact task sheet", |screen| {
        screen.contains("Actions") && screen.contains("People and communities")
    })
    .await;
    assert!(ann.shown.tree.borrow().contains("Compact"));
    // Writing kept the pane while the menu was opened: that is asked for
    // once, so nothing is refused, and its answer leaves the menu open.
    let notices = ann.shown.tree.borrow().matches(" alert ").count();
    assert_eq!(notices, 0, "{}", ann.shown.tree.borrow());
    ann.keys("pagedown");
    ann.until_tree("expanded category columns", |tree| {
        tree.contains("Expanded")
    })
    .await;
    ann.until("people category actions", |screen| {
        screen.contains("About this community")
    })
    .await;
    ann.keys("/");
    ann.until("explicit search field", |screen| {
        screen.contains("Type to filter")
    })
    .await;
    ann.write("switch-chrome");
    ann.until("technical action alias is searchable", |screen| {
        screen.contains("Frames")
    })
    .await;
    ann.keys("esc");
    ann.until("search returns to its task group", |screen| {
        screen.contains("About this community")
    })
    .await;
    ann.keys("esc l l l l");
    ann.until_tree("compact task sheet returns", |tree| {
        tree.contains("Compact")
            && tree
                .lines()
                .any(|line| line.contains("\"Active profile\"") && line.contains("*focused"))
    })
    .await;
    let node = ann.node(&[" item ", "\"Settings\""]);
    let answer = ann
        .request(
            ann.shown.revision.get(),
            What::Act {
                node,
                action: "accept".to_owned(),
            },
        )
        .await;
    assert!(matches!(answer, DoorAnswer::Done { .. }), "{answer:?}");
    ann.until("preferences opened once", |screen| {
        screen.contains("Appearance") && screen.contains("Accessibility")
    })
    .await;
    ann.keys("esc");
    ann.until("original draft and insertion mode return", |screen| {
        screen.contains("draft survives navigation")
            && screen.contains("INSERT")
            && !screen.contains("Appearance")
    })
    .await;
    assert_eq!(ann.shown.tree.borrow().matches("*focused").count(), 1);
}
