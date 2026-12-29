use std::time::Duration;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tokio::time::Instant;

use super::{Burst, Input};

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

/// Type `keys`, `gap` apart, then wait.
fn typed(keys: &[KeyCode], gap: Duration) -> Vec<Input> {
    let mut burst = Burst::default();
    let mut now = Instant::now();
    let mut inputs = Vec::new();
    for code in keys {
        inputs.extend(burst.press(key(*code), now));
        now += gap;
    }
    inputs.extend(burst.release(now + Duration::from_secs(1)));
    inputs
}

#[test]
fn three_pasted_lines_are_one_paste_and_send_nothing() {
    let keys = [
        KeyCode::Char('q'),
        KeyCode::Enter,
        KeyCode::Char('x'),
        KeyCode::Enter,
        KeyCode::Char('q'),
    ];
    assert_eq!(
        typed(&keys, Duration::from_millis(1)),
        [Input::Paste("q\nx\nq".into())]
    );
}

#[test]
fn typing_stays_keys() {
    let keys = [KeyCode::Char('h'), KeyCode::Char('i'), KeyCode::Enter];
    let expected: Vec<Input> = keys.into_iter().map(|code| Input::Key(key(code))).collect();
    assert_eq!(typed(&keys, Duration::from_millis(90)), expected);
}

#[test]
fn enter_just_after_a_paste_belongs_to_it() {
    let mut burst = Burst::default();
    let start = Instant::now();
    for character in ['a', 'b', 'c'] {
        assert_eq!(burst.press(key(KeyCode::Char(character)), start), []);
    }
    let later = start + Duration::from_millis(100);
    assert_eq!(
        burst.press(key(KeyCode::Enter), later),
        [Input::Paste("abc".into()), Input::Paste("\n".into())]
    );
}
