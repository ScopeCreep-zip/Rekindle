use rekindle_types::epoch::{Epoch, StreamPlace};
use rekindle_types::history_place::{HistoryPage, HistoryPlace};
use rekindle_types::hybrid_time::HybridTime;

use super::{parts, NotInside, Step};
use crate::pane::list::Move;
use crate::pane::timeline::Timeline;
use crate::store::conversation::Conversation;
use crate::store::message::Message;

const EPOCH: Epoch = Epoch::restored(1);

fn message(nth: u64, text: &str) -> Message {
    let stream = StreamPlace {
        epoch: EPOCH,
        seq: nth,
    };
    let place = HistoryPlace::of(HybridTime::unordered(nth), "ann", Some(stream), 0);
    Message::reply(place, format!("m{nth}"), "ann".into(), false, text)
}

fn conversation(texts: &[&str]) -> Conversation {
    let mut held = Conversation::default();
    let messages = (1u64..).zip(texts).map(|(nth, text)| message(nth, text));
    held.take(HistoryPage::Messages {
        epoch: EPOCH,
        messages: messages.collect(),
    });
    held
}

fn steps(timeline: &mut Timeline, held: &Conversation, steps: &[Step]) {
    for step in steps {
        timeline
            .select_inside(*step, held)
            .expect("one message with text");
    }
}

#[test]
fn what_is_copied_is_the_bytes_between_the_two_ends_as_written() {
    let held = conversation(&["first", "see **the tag** now"]);
    let mut timeline = Timeline::default();
    timeline.select(true, &held);
    assert_eq!(timeline.selected_text(&held), ["see **the tag** now"]);
    steps(&mut timeline, &held, &[Step::WordRight]);
    assert_eq!(timeline.selected_text(&held), ["see"]);
    // The other end moves in from the left, to what is in the middle.
    steps(
        &mut timeline,
        &held,
        &[
            Step::WordRight,
            Step::WordRight,
            Step::WordRight,
            Step::WordRight,
        ],
    );
    steps(
        &mut timeline,
        &held,
        &[Step::OtherEnd, Step::WordRight, Step::Right],
    );
    let [copied] = &timeline.selected_text(&held)[..] else {
        panic!("one text");
    };
    assert!(copied.starts_with("**the"), "{copied:?}");
    assert!(
        copied.contains("**"),
        "the markup between the ends is copied"
    );
}

#[test]
fn an_end_moves_by_what_is_seen_as_one_character() {
    let held = conversation(&["e\u{301}日x"]);
    let mut timeline = Timeline::default();
    timeline.select(true, &held);
    steps(&mut timeline, &held, &[Step::Right]);
    assert_eq!(timeline.selected_text(&held), ["e\u{301}"]);
    steps(&mut timeline, &held, &[Step::Right]);
    assert_eq!(timeline.selected_text(&held), ["e\u{301}日"]);
    steps(&mut timeline, &held, &[Step::Left, Step::Left, Step::Left]);
    assert_eq!(timeline.selected_text(&held), [""], "the start is the end");
}

#[test]
fn only_one_message_with_text_is_selected_inside() {
    let held = conversation(&["one", "two"]);
    let mut timeline = Timeline::default();
    timeline.select(true, &held);
    timeline.go(Move::Previous, &held);
    assert_eq!(
        timeline.select_inside(Step::Right, &held),
        Err(NotInside::NotOne)
    );
    assert_eq!(timeline.selected_text(&held), ["one", "two"]);
}

#[test]
fn going_to_another_message_ends_the_selection_inside() {
    let held = conversation(&["one", "two"]);
    let mut timeline = Timeline::default();
    timeline.select(true, &held);
    steps(&mut timeline, &held, &[Step::Right]);
    assert_eq!(timeline.selected_text(&held), ["t"]);
    timeline.select(false, &held);
    timeline.go(Move::Previous, &held);
    assert_eq!(timeline.selected_text(&held), ["one"]);
    assert_eq!(
        timeline.selected_inside(&held.rows().next().unwrap().place),
        None
    );
}

#[test]
fn a_piece_is_cut_where_the_selection_ends_only_when_it_shows_its_bytes() {
    // "the tag" shows bytes 6..13 of the text one for one.
    let shown = parts("the tag", Some(&(6..13)), &(8..11));
    assert_eq!(shown, [("th", false), ("e t", true), ("ag", false)]);
    assert_eq!(
        parts("the tag", Some(&(6..13)), &(0..6)),
        [("the tag", false)]
    );
    assert_eq!(
        parts("the tag", Some(&(6..13)), &(0..99)),
        [("the tag", true)]
    );
    assert_eq!(parts("the tag", None, &(0..99)), [("the tag", false)]);
    // `&` shows the five bytes of `&amp;`: all of it or none.
    assert_eq!(parts("&", Some(&(4..9)), &(5..6)), [("&", true)]);
    assert_eq!(parts("&", Some(&(4..9)), &(9..12)), [("&", false)]);
}
