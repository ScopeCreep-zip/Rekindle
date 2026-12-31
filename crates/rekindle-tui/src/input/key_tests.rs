use proptest::prelude::*;
use terminput::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use super::{from_terminal, pressed, Key, KeyError};

fn typed(code: KeyCode, modifiers: KeyModifiers) -> Option<Key> {
    pressed(KeyEvent::new(code).modifiers(modifiers))
}

#[test]
fn a_terminal_and_a_keymap_agree_however_the_press_is_reported() {
    let ctrl_shift = KeyModifiers::CTRL | KeyModifiers::SHIFT;
    for (text, code, modifiers) in [
        ("G", KeyCode::Char('G'), KeyModifiers::SHIFT),
        ("G", KeyCode::Char('g'), KeyModifiers::SHIFT),
        ("G", KeyCode::Char('G'), KeyModifiers::NONE),
        ("?", KeyCode::Char('?'), KeyModifiers::SHIFT),
        ("ctrl-shift-h", KeyCode::Char('H'), ctrl_shift),
        ("ctrl-shift-h", KeyCode::Char('h'), ctrl_shift),
        ("ctrl-shift-h", KeyCode::Char('H'), KeyModifiers::CTRL),
        ("shift-tab", KeyCode::Tab, KeyModifiers::SHIFT),
        ("ctrl-space", KeyCode::Char(' '), KeyModifiers::CTRL),
        ("-", KeyCode::Char('-'), KeyModifiers::NONE),
        ("alt--", KeyCode::Char('-'), KeyModifiers::ALT),
        // Letters beyond ASCII have one form too.
        ("Ж", KeyCode::Char('ж'), KeyModifiers::SHIFT),
        ("Ж", KeyCode::Char('Ж'), KeyModifiers::NONE),
        ("ctrl-shift-ж", KeyCode::Char('Ж'), KeyModifiers::CTRL),
        ("alt-é", KeyCode::Char('é'), KeyModifiers::ALT),
    ] {
        assert_eq!(Key::parse(text), typed(code, modifiers), "{text}");
        assert!(Key::parse(text).is_some(), "{text}");
    }
}

#[test]
fn a_back_tab_is_shift_tab_whether_or_not_shift_is_named() {
    use crossterm::event::{KeyCode as Code, KeyEvent as Event, KeyModifiers as Mods};
    for modifiers in [Mods::SHIFT, Mods::NONE] {
        let key = from_terminal(Event::new(Code::BackTab, modifiers)).and_then(pressed);
        assert_eq!(key, Key::parse("shift-tab"), "{modifiers:?}");
    }
    let plain = from_terminal(Event::new(Code::Char('h'), Mods::CONTROL | Mods::SHIFT));
    assert_eq!(plain.and_then(pressed), Key::parse("ctrl-shift-h"));
}

#[test]
fn what_is_no_key_is_not_read_as_one() {
    for text in ["", "ctrl-", "hyper-x", "f13", "return", "ctrl-ab"] {
        assert_eq!(Key::parse(text), None, "{text}");
    }
}

#[test]
fn a_refused_key_says_what_a_key_is() {
    assert_eq!("".parse::<Key>(), Err(KeyError::Empty));
    assert_eq!(
        "return".parse::<Key>(),
        Err(KeyError::Name("return".to_owned()))
    );
    assert_eq!(
        "shift-G".parse::<Key>(),
        Err(KeyError::ShiftTwice("shift-G".to_owned()))
    );
    let said = "return".parse::<Key>().map_err(|error| error.to_string());
    assert!(said.is_err_and(|said| said.contains("enter") && said.contains("f1 to f12")));
}

#[test]
fn a_key_let_go_or_none_by_itself_is_no_key() {
    let let_go = KeyEvent::new(KeyCode::Char('a')).kind(KeyEventKind::Release);
    assert_eq!(pressed(let_go), None);
    assert_eq!(pressed(KeyEvent::new(KeyCode::CapsLock)), None);
    let held = KeyEvent::new(KeyCode::Char('j')).kind(KeyEventKind::Repeat);
    assert_eq!(pressed(held), Key::parse("j"));
}

#[test]
fn a_key_is_shown_as_it_is_printed() {
    for (written, shown) in [
        ("pageup", "PgUp"),
        ("ctrl-pagedown", "Ctrl+PgDn"),
        ("ctrl-w", "^W"),
        ("ctrl-space", "Ctrl+Space"),
        ("esc", "Esc"),
    ] {
        let key = Key::parse(written).map(|key| key.to_string());
        assert_eq!(key.as_deref(), Some(shown), "{written}");
    }
}

#[test]
fn a_bare_digit_is_part_of_a_count() {
    assert_eq!(Key::parse("7").and_then(Key::digit), Some(7));
    assert_eq!(Key::parse("alt-7").and_then(Key::digit), None);
    assert_eq!(Key::parse("j").and_then(Key::digit), None);
}

fn any_code() -> impl Strategy<Value = KeyCode> {
    prop_oneof![
        any::<char>()
            .prop_filter("shown", |c| !c.is_control() && !c.is_whitespace())
            .prop_map(KeyCode::Char),
        Just(KeyCode::Char(' ')),
        (1u8..=12).prop_map(KeyCode::F),
        Just(KeyCode::Enter),
        Just(KeyCode::Tab),
        Just(KeyCode::Backspace),
        Just(KeyCode::Up),
        Just(KeyCode::PageDown),
    ]
}

proptest! {
    #[test]
    fn the_written_form_reads_back_as_the_same_key(code in any_code(), bits in 0u8..64) {
        let Some(key) = typed(code, KeyModifiers::from_bits_truncate(bits)) else {
            return Ok(());
        };
        let written = key.written();
        prop_assert_eq!(written.parse::<Key>(), Ok(key), "{}", written);
    }

    #[test]
    fn the_one_form_is_a_fixed_point(code in any_code(), bits in 0u8..64) {
        let Some(key) = typed(code, KeyModifiers::from_bits_truncate(bits)) else {
            return Ok(());
        };
        let (code, modifiers) = key.parts();
        prop_assert_eq!(typed(code, modifiers), Some(key));
    }
}
