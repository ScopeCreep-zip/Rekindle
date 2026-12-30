use proptest::prelude::*;
use terminput::{Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEventKind};

use super::{Decoder, Incoming, MOST_PENDING};
use crate::term::reply::Reply;

fn key(code: KeyCode) -> Incoming {
    Incoming::Event(Event::Key(KeyEvent::new(code)))
}

fn all(bytes: &[u8]) -> Vec<Incoming> {
    Decoder::default().feed(bytes, false)
}

#[test]
fn a_reply_between_keys_is_a_reply_and_the_keys_are_keys() {
    let found = all(b"a\x1b]11;rgb:ffff/ffff/ffff\x07b\x1b[?997;2n");
    assert_eq!(
        found,
        [
            Incoming::Reply(Reply::Background([255, 255, 255])),
            Incoming::Reply(Reply::ColoursChanged),
            key(KeyCode::Char('a')),
            key(KeyCode::Char('b')),
        ]
    );
}

#[test]
fn an_escape_alone_is_the_key_only_when_nothing_follows() {
    assert_eq!(all(b"\x1b"), [key(KeyCode::Esc)]);
    // More is waiting: it is the start of something.
    let mut decoder = Decoder::default();
    assert_eq!(decoder.feed(b"\x1b", true), []);
    assert_eq!(decoder.feed(b"[A", false), [key(KeyCode::Up)]);
    // An escape and then a letter is Alt and the letter.
    let alt = Event::Key(KeyEvent::new(KeyCode::Char('x')).modifiers(KeyModifiers::ALT));
    assert_eq!(all(b"\x1bx"), [Incoming::Event(alt)]);
}

#[test]
fn a_sequence_in_pieces_is_one_event() {
    let mut decoder = Decoder::default();
    let mut found = Vec::new();
    for byte in b"\x1b[1;5C\xe6\x97\xa5" {
        found.extend(decoder.feed(&[*byte], true));
    }
    let right = Event::Key(KeyEvent::new(KeyCode::Right).modifiers(KeyModifiers::CTRL));
    assert_eq!(found, [Incoming::Event(right), key(KeyCode::Char('日'))]);
}

#[test]
fn a_paste_is_one_event_however_it_arrives() {
    let mut decoder = Decoder::default();
    assert_eq!(decoder.feed(b"\x1b[200~rm -rf\r", true), []);
    let found = decoder.feed(b"\x1b[A now\x1b[201~z", false);
    let paste = Event::Paste("rm -rf\r\x1b[A now".to_owned());
    assert_eq!(found, [Incoming::Event(paste), key(KeyCode::Char('z'))]);
}

#[test]
fn a_pointer_report_is_read_and_one_naming_no_cell_is_skipped() {
    let found = all(b"\x1b[<0;10;5M");
    let [Incoming::Event(Event::Mouse(mouse))] = found.as_slice() else {
        panic!("one pointer event: {found:?}");
    };
    assert_eq!(mouse.kind, MouseEventKind::Down(MouseButton::Left));
    assert_eq!((mouse.column, mouse.row), (9, 4));
    // Column or row nought: no cell is before the first.
    assert_eq!(all(b"\x1b[<0;0;5Mq"), [key(KeyCode::Char('q'))]);
    assert_eq!(all(b"\x1b[<0;5;0mq"), [key(KeyCode::Char('q'))]);
    assert_eq!(all(b"\x1b[32;0;7Mq"), [key(KeyCode::Char('q'))]);
}

#[test]
fn what_never_ends_is_dropped_whole_and_counted() {
    let mut decoder = Decoder::default();
    assert_eq!(decoder.feed(b"\x1b[200~", true), []);
    let chunk = vec![b'x'; MOST_PENDING / 4 + 1];
    for _ in 0..4 {
        assert_eq!(decoder.feed(&chunk, true), []);
    }
    assert_eq!(decoder.dropped, 1);
    assert_eq!(decoder.feed(b"q", false), [key(KeyCode::Char('q'))]);
}

proptest! {
    /// Any bytes, in any pieces: no panic, and the pieces do not change
    /// what comes out when each piece is known to be followed by the next.
    #[test]
    fn any_bytes_in_any_pieces(
        bytes in prop::collection::vec(any::<u8>(), 0..200),
        cuts in prop::collection::vec(0usize..200, 0..6),
    ) {
        let whole = Decoder::default().feed(&bytes, false);
        let mut cuts: Vec<usize> = cuts.into_iter().map(|cut| cut.min(bytes.len())).collect();
        cuts.push(bytes.len());
        cuts.sort_unstable();
        let mut decoder = Decoder::default();
        let mut pieces = Vec::new();
        let mut from = 0;
        for (nth, cut) in cuts.iter().enumerate() {
            let last = nth + 1 == cuts.len();
            pieces.extend(decoder.feed(&bytes[from..*cut], !last));
            from = *cut;
        }
        let events = |found: &[Incoming]| -> Vec<Incoming> {
            found.iter().filter(|one| matches!(one, Incoming::Event(_))).cloned().collect()
        };
        let replies = |found: &[Incoming]| -> Vec<Incoming> {
            found.iter().filter(|one| matches!(one, Incoming::Reply(_))).cloned().collect()
        };
        prop_assert_eq!(events(&whole), events(&pieces));
        prop_assert_eq!(replies(&whole), replies(&pieces));
    }
}
