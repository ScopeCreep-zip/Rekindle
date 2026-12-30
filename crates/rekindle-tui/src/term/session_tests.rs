use super::{base64, clipboard_write, Multiplexer, NotCopied, CLIPBOARD_BYTES, WINDOW_TITLE};

#[test]
fn base64_is_the_standard_alphabet_with_padding() {
    for (text, encoded) in [
        ("", ""),
        ("f", "Zg=="),
        ("fo", "Zm8="),
        ("foo", "Zm9v"),
        ("foobar", "Zm9vYmFy"),
        ("\u{ff}\u{fe}", "w7/Dvg=="),
    ] {
        assert_eq!(base64(text.as_bytes()), encoded, "{text:?}");
    }
}

#[test]
fn a_copy_is_one_clipboard_write_and_nothing_else() {
    let write = clipboard_write("hi", None).expect("small");
    assert_eq!(write, "\x1b]52;c;aGk=\x07");
    // What is copied cannot end the sequence early: it is only ever digits.
    let hostile = clipboard_write("\x07\x1b\\\x1b]0;owned\x07", None).expect("small");
    let body = hostile
        .strip_prefix("\x1b]52;c;")
        .and_then(|rest| rest.strip_suffix('\x07'))
        .expect("one sequence");
    assert!(body
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || b"+/=".contains(&byte)));
}

#[test]
fn the_size_bound_is_held_on_both_sides() {
    let at = "a".repeat(CLIPBOARD_BYTES);
    assert!(clipboard_write(&at, None).is_ok());
    let over = "a".repeat(CLIPBOARD_BYTES + 1);
    assert_eq!(clipboard_write(&over, None), Err(NotCopied::TooLarge));
}

#[test]
fn inside_tmux_the_write_is_passed_through() {
    let write = clipboard_write("hi", Some(Multiplexer::Tmux)).expect("small");
    assert_eq!(write, "\x1bPtmux;\x1b\x1b]52;c;aGk=\x07\x1b\\");
    let plain = clipboard_write("hi", Some(Multiplexer::Tuios)).expect("small");
    assert_eq!(plain, "\x1b]52;c;aGk=\x07");
}

#[test]
fn the_title_is_constant() {
    assert_eq!(WINDOW_TITLE, "Rekindle");
}
