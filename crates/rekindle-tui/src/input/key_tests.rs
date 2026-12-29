use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::{pressed, Key};

fn typed(code: KeyCode, modifiers: KeyModifiers) -> Option<Key> {
    pressed(KeyEvent::new(code, modifiers))
}

#[test]
fn a_terminal_and_a_keymap_agree_however_the_press_is_reported() {
    let ctrl_shift = KeyModifiers::CONTROL | KeyModifiers::SHIFT;
    for (text, code, modifiers) in [
        ("G", KeyCode::Char('G'), KeyModifiers::SHIFT),
        ("G", KeyCode::Char('g'), KeyModifiers::SHIFT),
        ("G", KeyCode::Char('G'), KeyModifiers::NONE),
        ("?", KeyCode::Char('?'), KeyModifiers::SHIFT),
        ("ctrl-shift-h", KeyCode::Char('H'), ctrl_shift),
        ("ctrl-shift-h", KeyCode::Char('h'), ctrl_shift),
        ("shift-tab", KeyCode::BackTab, KeyModifiers::SHIFT),
        ("shift-tab", KeyCode::BackTab, KeyModifiers::NONE),
        ("ctrl-space", KeyCode::Char(' '), KeyModifiers::CONTROL),
        ("-", KeyCode::Char('-'), KeyModifiers::NONE),
        ("alt--", KeyCode::Char('-'), KeyModifiers::ALT),
    ] {
        assert_eq!(Key::parse(text), typed(code, modifiers), "{text}");
        assert!(Key::parse(text).is_some(), "{text}");
    }
}

#[test]
fn what_is_no_key_is_not_read_as_one() {
    for text in ["", "ctrl-", "hyper-x", "f13", "return", "ctrl-ab"] {
        assert_eq!(Key::parse(text), None, "{text}");
    }
}
