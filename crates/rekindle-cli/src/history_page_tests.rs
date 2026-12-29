use rekindle_types::epoch::{Epoch, StreamPlace};
use rekindle_types::hybrid_time::HybridTime;
use rekindle_types::message::SendState;

use super::*;

fn message(seq: u64) -> DmMessage {
    let in_stream = StreamPlace {
        epoch: Epoch::restored(3),
        seq,
    };
    DmMessage {
        id: 1,
        message_id: None,
        sender_id: "ab".into(),
        body: format!("message {seq}"),
        timestamp: 7,
        place: HistoryPlace::of(HybridTime::unordered(7), "ab", Some(in_stream), 0),
        is_own: false,
        send_state: SendState::Delivered,
        history_gap_through: None,
        expire_seconds: 0,
        expire_at: None,
        timer_notice_seconds: None,
        reply_to_id: None,
    }
}

fn answer(page: &HistoryPage<DmMessage>) -> serde_json::Value {
    serde_json::to_value(page).unwrap()
}

/// What a page prints is what `--before` takes, and it names the oldest
/// message shown, in the epoch the page came in.
#[test]
fn a_page_says_how_to_ask_for_the_one_before_it() {
    let page: ShownPage<DmMessage> = read(answer(&HistoryPage::Messages {
        epoch: Epoch::restored(9),
        messages: vec![message(4), message(5)],
    }))
    .unwrap();
    let older = page.older.expect("two messages are shown");
    assert_eq!(older.epoch, Epoch::restored(9));
    assert_eq!(older.place, message(4).place);

    let line = older_line(&older).unwrap();
    let printed = line.split('\'').nth(1).expect("quoted for a shell");
    assert_eq!(parse_cursor(printed), Ok(older));
}

/// The line is pasted into a shell, so nothing in it may end the quoting.
#[test]
fn a_quote_in_a_cursor_stays_inside_the_shell_quotes() {
    let cursor = HistoryCursor {
        epoch: Epoch::restored(9),
        place: HistoryPlace::of(HybridTime::unordered(7), "a'; echo b", None, 1),
    };
    let line = older_line(&cursor).unwrap();
    assert_eq!(line.matches('\'').count(), 2, "{line}");
    let printed = line.split('\'').nth(1).unwrap();
    assert_eq!(parse_cursor(printed), Ok(cursor));
}

#[test]
fn an_empty_page_has_nothing_older() {
    let page: ShownPage<DmMessage> = read(answer(&HistoryPage::Messages {
        epoch: Epoch::restored(9),
        messages: Vec::new(),
    }))
    .unwrap();
    assert_eq!(page.older, None);
}

/// What `--since` cuts off is also what an older page would hold.
#[test]
fn a_page_cut_at_a_time_has_nothing_older() {
    let at = |seq: u64| DmMessage {
        place: HistoryPlace::of(HybridTime::unordered(seq * 1_000), "ab", None, 0),
        ..message(seq)
    };
    let page = |since| {
        read::<DmMessage>(answer(&HistoryPage::Messages {
            epoch: Epoch::restored(9),
            messages: vec![at(4), at(5)],
        }))
        .unwrap()
        .since(since)
    };
    assert_eq!(page(Some(4_000)), page(None), "all of it is since then");
    let cut = page(Some(4_001));
    assert_eq!((cut.messages.len(), cut.older), (1, None));
}

#[test]
fn a_time_is_read_in_each_form_it_is_written() {
    assert_eq!(parse_since("1700000000000"), Ok(1_700_000_000_000));
    assert_eq!(parse_since("1970-01-01T01:00:00+01:00"), Ok(0));
    let day = parse_since("2026-12-28").unwrap();
    assert_eq!(parse_since("2026-12-28T00:00:05"), Ok(day + 5_000));
    assert!(parse_since("yesterday").is_err());
}

/// A replaced history is an error that says what to do, never an empty page.
#[test]
fn a_reset_is_said_and_is_not_an_empty_page() {
    let error = read::<DmMessage>(answer(&HistoryPage::Reset)).unwrap_err();
    assert!(error.to_string().contains("without --before"), "{error}");
}

#[test]
fn a_time_is_not_a_cursor() {
    assert!(parse_cursor("1700000000000").is_err());
    assert!(parse_cursor("").is_err());
}
