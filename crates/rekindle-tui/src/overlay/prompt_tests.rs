use ratatui::buffer::{Buffer, Cell};
use ratatui::layout::Rect;

use super::{Asking, Prompt};
use crate::overlay::Over;
use crate::tokens::{Chrome, Theme};

#[test]
fn submitted_form_is_read_only_for_text_and_semantic_input() {
    let mut prompt = Prompt::new(Asking::Community, "Kept proposal");
    prompt.pending = true;
    let mut over = Over::Prompt(Box::new(prompt));
    over.insert("unexpected edit");
    let node = over
        .node("form".to_owned(), Rect::new(0, 0, 60, 6), true)
        .expect("form node");
    assert!(!node.actions.contains(&"accept"));
    let answer = &node.children[0];
    assert!(answer.actions.is_empty(), "it offers {:?}", answer.actions);
    assert_eq!(answer.value.as_deref(), Some("Kept proposal"));
}

#[test]
fn refusal_reflows_without_losing_the_proposal_or_recovery() {
    let mut prompt = Prompt::new(Asking::Community, "Kept proposal");
    prompt.error =
        Some("The service is disconnected. Reconnect before submitting again.".to_owned());
    let mut over = Over::Prompt(Box::new(prompt));
    for chrome in [Chrome::Quiet, Chrome::Pipes] {
        let theme = Theme::narrowest().expect("theme").with_chrome(chrome);
        for (width, height) in [(120, 30), (40, 30), (1, 1), (0, 0), (120, 30)] {
            let screen = Rect::new(3, 4, width, height);
            let area = over.area(screen);
            let mut buffer = Buffer::empty(screen);
            if let Some(cursor) = over.draw(&theme, area, &mut buffer) {
                assert!(screen.contains(cursor));
            }
            if width >= 40 {
                let text: String = buffer.content().iter().map(Cell::symbol).collect();
                assert!(text.contains("Kept proposal"), "{text}");
                assert!(text.contains("again."), "recovery truncated: {text}");
            }
        }
    }
}
