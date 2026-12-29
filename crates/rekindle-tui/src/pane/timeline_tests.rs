use rekindle_types::epoch::{Epoch, StreamPlace};
use rekindle_types::history_place::{HistoryPage, HistoryPlace};
use rekindle_types::hybrid_time::HybridTime;

use super::super::list::Move;
use super::Timeline;
use crate::store::conversation::Conversation;
use crate::store::message::{Direct, Message};

fn message(nth: u64, text: &str) -> Message {
    let time = HybridTime {
        wall_ms: 1_000 * nth,
        tick: 0,
    };
    let stream = StreamPlace {
        epoch: Epoch::begin(None, 1),
        seq: nth,
    };
    let place = HistoryPlace::of(time, "ann", Some(stream), i64::try_from(nth).unwrap());
    Message::direct(
        place,
        Direct {
            id: Some(format!("m{nth}")),
            author: "ann".into(),
            own: false,
            at: i64::try_from(1_000 * nth).unwrap(),
            text: Some(text),
            hidden: false,
            reply_to: None,
        },
    )
}

fn conversation() -> Conversation {
    let mut held = Conversation::default();
    let messages: Vec<Message> = [(2, "two"), (4, "FOUR"), (6, "six")]
        .into_iter()
        .map(|(nth, text)| message(nth, text))
        .collect();
    held.take(HistoryPage::Messages {
        epoch: Epoch::begin(None, 1),
        messages,
    });
    held
}

fn selected(timeline: &Timeline, held: &Conversation) -> String {
    let row = timeline.selected(held).expect("a message");
    row.id.clone().expect("its id")
}

#[test]
fn the_cursor_stays_on_its_message_when_others_arrive_around_it() {
    let mut held = conversation();
    let mut timeline = Timeline::default();
    assert_eq!(selected(&timeline, &held), "m6");
    timeline.go(Move::Previous, &held);
    assert_eq!(selected(&timeline, &held), "m4");
    held.put_live(message(3, "late"));
    held.put_live(message(8, "new"));
    assert_eq!(selected(&timeline, &held), "m4");
    timeline.go(Move::Last, &held);
    held.put_live(message(9, "newer"));
    assert_eq!(selected(&timeline, &held), "m9", "at the end it follows");
}

#[test]
fn a_search_ignores_case_and_goes_round() {
    let held = conversation();
    let mut timeline = Timeline::default();
    timeline.search(Some("four".into()));
    assert!(timeline.next_match(true, &held));
    assert_eq!(selected(&timeline, &held), "m4");
    timeline.search(Some("nothing like it".into()));
    assert!(!timeline.next_match(true, &held));
}

#[test]
fn a_selection_is_what_lies_between_its_ends() {
    let held = conversation();
    let mut timeline = Timeline::default();
    timeline.go(Move::First, &held);
    timeline.select(true, &held);
    timeline.go(Move::Next, &held);
    let ids: Vec<_> = timeline
        .selection(&held)
        .into_iter()
        .filter_map(|row| row.id.clone())
        .collect();
    assert_eq!(ids, ["m2", "m4"]);
}
