use rekindle_types::epoch::{Epoch, StreamPlace};
use rekindle_types::history_place::{HistoryPage, HistoryPlace};
use rekindle_types::hybrid_time::HybridTime;
use rekindle_types::message::SendState;

use super::{About, Waiting, MOST_WAITING};
use crate::store::conversation::{Conversation, MessageChange};
use crate::store::message::{Body, Message};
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

fn loaded(messages: Vec<Message>) -> Conversation {
    let mut conversation = Conversation::default();
    conversation.take(HistoryPage::Messages {
        epoch: EPOCH,
        messages,
    });
    conversation
}

fn reacted(who: &str) -> MessageChange {
    MessageChange::Reacted {
        emoji: "+1".into(),
        who: who.into(),
        added: true,
    }
}

#[test]
fn a_change_that_comes_before_its_message_is_applied_when_the_message_comes() {
    let mut conversation = loaded(vec![message(1, "ann")]);
    conversation.change("id2", None, reacted("cy"));
    let edit = MessageChange::Edited(Some(Safe::block("later")));
    conversation.change("id2", Some("bob"), edit);
    assert_eq!(conversation.early(), (2, 0));

    conversation.put_live(message(2, "bob"));
    let row = conversation.find("id2").expect("it arrived");
    assert_eq!(row.body, Body::Text(Safe::block("later")));
    assert!(row.edited);
    assert_eq!(row.reactions.len(), 1);
    assert_eq!(conversation.early(), (0, 0), "nothing waits once applied");
}

#[test]
fn a_change_for_another_author_of_the_same_id_goes_on_waiting() {
    let mut conversation = loaded(vec![message(1, "ann")]);
    conversation.change("id2", Some("ann"), MessageChange::Pinned(true));
    conversation.put_live(message(2, "bob"));
    assert!(!conversation.find("id2").expect("bob's").pinned);
    assert_eq!(conversation.early(), (1, 0));
}

#[test]
fn a_message_deleted_before_it_came_does_not_stay() {
    let mut conversation = loaded(vec![message(1, "ann")]);
    conversation.change("id2", None, MessageChange::Deleted);
    conversation.put_live(message(2, "bob"));
    assert!(conversation.find("id2").is_none());
}

#[test]
fn the_state_of_a_send_waits_for_our_own_row() {
    let mut conversation = loaded(vec![message(1, "ann")]);
    let sent = MessageChange::Sent {
        state: SendState::Delivered,
        failure: None,
        retry: None,
    };
    conversation.change_own("id2", sent);
    assert_eq!(conversation.early(), (1, 0));
    conversation.put_live(message(2, "me"));
    let row = conversation.find("id2").expect("ours");
    assert_eq!(row.state, SendState::Delivered);
}

#[test]
fn a_page_holds_its_changes_already_and_nothing_waits_before_one() {
    let mut conversation = Conversation::default();
    conversation.change("id2", None, reacted("cy"));
    assert_eq!(conversation.early(), (0, 0), "no history is held yet");

    let mut conversation = loaded(vec![message(1, "ann")]);
    conversation.change("id2", None, reacted("cy"));
    conversation.take(HistoryPage::Messages {
        epoch: EPOCH,
        messages: vec![message(2, "bob")],
    });
    let paged = conversation.find("id2").expect("paged");
    assert_eq!(paged.reactions, [], "the page says what it holds");
    assert_eq!(conversation.early(), (0, 0));

    conversation.change("id9", None, reacted("cy"));
    conversation.take(HistoryPage::<Message>::Reset);
    assert_eq!(conversation.early().0, 0, "a reset forgets what waited");
}

#[test]
fn at_the_limit_the_oldest_gives_way_and_is_counted() {
    let mut waiting = Waiting::default();
    for nth in 0..=MOST_WAITING {
        let about = About::Named {
            id: format!("id{nth}"),
            author: None,
        };
        waiting.hold(about, MessageChange::Pinned(true));
    }
    assert_eq!((waiting.len(), waiting.dropped()), (MOST_WAITING, 1));
    assert!(
        waiting.take(&message(0, "ann")).is_empty(),
        "the oldest went"
    );
    assert_eq!(waiting.take(&message(1, "ann")).len(), 1);
    assert_eq!(waiting.len(), MOST_WAITING - 1);
}
