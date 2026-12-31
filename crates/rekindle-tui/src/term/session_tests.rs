use super::{clipboard_write, NotCopied, CLIPBOARD_BYTES, WINDOW_TITLE};

#[test]
fn a_copy_is_one_clipboard_write_and_nothing_else() {
    // The standard alphabet, padded, whatever the length.
    for (text, encoded) in [
        ("", ""),
        ("hi", "aGk="),
        ("foobar", "Zm9vYmFy"),
        ("\u{ff}\u{fe}", "w7/Dvg=="),
    ] {
        let write = clipboard_write(text, false).expect("small");
        assert_eq!(write, format!("\x1b]52;c;{encoded}\x07"), "{text:?}");
    }
    // What is copied cannot end the sequence early: it is only ever digits.
    let hostile = clipboard_write("\x07\x1b\\\x1b]0;owned\x07", false).expect("small");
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
    assert!(clipboard_write(&at, false).is_ok());
    let over = "a".repeat(CLIPBOARD_BYTES + 1);
    assert_eq!(clipboard_write(&over, false), Err(NotCopied::TooLarge));
}

#[test]
fn inside_tmux_the_write_is_passed_through() {
    let write = clipboard_write("hi", true).expect("small");
    assert_eq!(write, "\x1bPtmux;\x1b\x1b]52;c;aGk=\x07\x1b\\");
}

#[test]
fn the_title_is_constant() {
    assert_eq!(WINDOW_TITLE, "Rekindle");
}
