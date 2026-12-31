use ratatui::{buffer::Buffer, layout::Rect};

use crate::app::tabs_tests::app;
use crate::input::{action::Action, mode::Mode};
use crate::overlay::page::Page;

#[tokio::test]
async fn hiding_completion_clears_pointer_ownership_and_does_not_consume_send() {
    let mut app = app();
    app.focus.enter(Mode::Insert);
    app.completing.bounds = Rect::new(4, 5, 20, 4);
    let area = Rect::new(0, 0, 40, 20);
    app.draw_offers(None, &mut Buffer::empty(area));
    assert!(app.completing.bounds.is_empty());
    assert!(!app.click_offer((5, 6)));
    assert!(!app.complete(Action::Send));
    assert!(!app.complete(Action::LineDown));
}

#[tokio::test]
async fn a_destination_never_offers_completion_for_a_hidden_composer() {
    let mut app = app();
    app.focus.enter(Mode::Insert);
    app.show(Page::Settings);
    assert!(app.offered().is_none());
    assert!(!app.complete(Action::Complete));
    assert!(!app.leave_word());
}
