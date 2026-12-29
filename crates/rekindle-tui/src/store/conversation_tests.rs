use rekindle_types::attention::Unread;
use rekindle_types::epoch::{Epoch, StreamPlace};
use rekindle_types::history_place::{HistoryPage, HistoryPlace};
use rekindle_types::hybrid_time::HybridTime;

use super::super::message::{Body, Message};
use super::{Conversation, Loaded, MessageChange, PAGE};
use crate::text::Safe;

const EPOCH: Epoch = Epoch::restored(1);

fn message(at: u64, author: &str) -> Message {
    let stream = StreamPlace {
        epoch: EPOCH,
        seq: at,
    };
    let place = HistoryPlace::of(HybridTime::unordered(at), author, Some(stream), 0);
    Message::reply(
        place,
        format!("id{at}"),
        author.into(),
        author == "me",
        "hi",
    )
}

fn page(messages: Vec<Message>) -> HistoryPage<Message> {
    HistoryPage::Messages {
        epoch: EPOCH,
        messages,
    }
}

fn times(conversation: &Conversation) -> Vec<u64> {
    conversation
        .rows()
        .map(|row| row.place.time.wall_ms)
        .collect()
}

#[test]
fn a_row_stands_in_its_place_however_and_however_often_it_comes() {
    let mut conversation = Conversation::default();
    conversation.put_live(message(9, "ann"));
    assert!(conversation.is_empty(), "the first page holds it");
    assert!(conversation.ask_newest());
    assert!(!conversation.ask_newest());
    conversation.take(page(vec![message(5, "ann"), message(9, "ann")]));
    conversation.put_live(message(7, "bob"));
    conversation.put_live(message(9, "ann"));
    assert_eq!(times(&conversation), [5, 7, 9]);
}

#[test]
fn a_page_is_asked_for_once_and_a_reset_starts_over() {
    let mut conversation = Conversation::default();
    conversation.ask_newest();
    let full = (100..100 + u64::from(PAGE)).map(|at| message(at, "ann"));
    conversation.take(page(full.collect()));
    let cursor = conversation.ask_older().expect("there are more");
    assert_eq!(cursor.place.time.wall_ms, 100);
    assert_eq!(conversation.ask_older(), None);
    assert!(conversation.take(HistoryPage::<Message>::Reset));
    assert!(conversation.is_empty());
    conversation.take(page(vec![message(1, "ann")]));
    assert_eq!(conversation.loaded(), &Loaded::All);
}

#[test]
fn the_new_line_stands_before_the_first_message_not_read_and_not_ours() {
    let mut conversation = Conversation::default();
    let rows = vec![message(1, "ann"), message(2, "bob"), message(3, "me")];
    conversation.take(page(rows));
    assert_eq!(conversation.first_unread(), None);
    conversation.set_unread(Unread {
        messages: 1,
        ..Unread::default()
    });
    let first = conversation.first_unread().expect("one is unread");
    assert_eq!(first.time.wall_ms, 2);
}

#[test]
fn a_removed_message_stays_removed_and_an_id_is_its_authors_own() {
    let mut conversation = Conversation::default();
    let mut theirs = message(2, "bob");
    theirs.id = Some("id1".into());
    conversation.take(page(vec![message(1, "ann"), theirs]));
    conversation.change("id1", Some("ann"), MessageChange::RemovedBy("mod".into()));
    let edit = MessageChange::Edited(Some(Safe::block("back")));
    conversation.change("id1", Some("ann"), edit);
    let bodies: Vec<&Body> = conversation.rows().map(|row| &row.body).collect();
    assert_eq!(bodies[0], &Body::RemovedBy("mod".into()));
    assert_eq!(bodies[1], &Body::Text(Safe::block("hi")));
}
