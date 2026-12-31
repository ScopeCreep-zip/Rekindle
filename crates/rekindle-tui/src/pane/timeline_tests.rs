use rekindle_types::epoch::{Epoch, StreamPlace};
use rekindle_types::history_place::{HistoryPage, HistoryPlace};
use rekindle_types::hybrid_time::HybridTime;

use super::super::list::Move;
use super::{Columns, Timeline, TEXT_KEEPS};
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
fn header_columns_give_way_in_order_as_the_pane_narrows() {
    // A five-cell time and a three-cell name.
    let at = |pane: usize| Columns::of(pane, 5, 3);
    let all = Columns {
        notes: true,
        time: true,
        name: 3,
    };
    let no_notes = Columns {
        notes: false,
        time: true,
        name: 3,
    };
    let name_only = Columns {
        notes: false,
        time: false,
        name: 3,
    };
    assert_eq!(at(120), all);
    assert_eq!(at(TEXT_KEEPS + 8), all);
    assert_eq!(at(TEXT_KEEPS + 7), no_notes);
    assert_eq!(at(TEXT_KEEPS), no_notes);
    assert_eq!(at(TEXT_KEEPS - 1), name_only);
    // The name is cut only when the pane is narrower than it.
    assert_eq!(
        at(2),
        Columns {
            notes: false,
            time: false,
            name: 2
        }
    );
    assert_eq!(at(0).name, 0);
    // Nothing given up comes back at a narrower width.
    let mut before = at(200);
    for pane in (0..200).rev() {
        let now = at(pane);
        assert!(u8::from(now.notes) <= u8::from(before.notes), "{pane}");
        assert!(u8::from(now.time) <= u8::from(before.time), "{pane}");
        assert!(now.name <= before.name, "{pane}");
        before = now;
    }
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
