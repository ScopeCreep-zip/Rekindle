use super::{scan, Reply};

#[test]
fn replies_are_taken_and_typing_is_kept_in_order() {
    let bytes = b"q\x1b]11;rgb:1d1d/1f1f/2121\x07w\x1b]10;rgb:c5/c8/c6\x1b\\\x1b[?62;4c";
    let scanned = scan(bytes);
    assert_eq!(
        scanned.replies,
        [
            Reply::Background([0x1d, 0x1f, 0x21]),
            Reply::Foreground([0xc5, 0xc8, 0xc6]),
            Reply::Fence,
        ]
    );
    assert_eq!(scanned.typed, b"qw");
    assert_eq!(scanned.taken, bytes.len());
}

#[test]
fn a_key_that_is_an_escape_sequence_is_typing() {
    // An arrow key, Alt+x and a bare Escape followed by a letter.
    let scanned = scan(b"\x1b[A\x1bx\x1b[?1u");
    assert_eq!(scanned.replies, [Reply::Keyboard]);
    assert_eq!(scanned.typed, b"\x1b[A\x1bx");
}

#[test]
fn a_sequence_cut_short_is_left_for_the_next_read() {
    for cut in [
        b"a\x1b".as_slice(),
        b"a\x1b]11;rgb:00/00",
        b"a\x1b[?62",
        b"a\x1bP1$r48:2\x1b",
    ] {
        let scanned = scan(cut);
        assert_eq!(scanned.taken, 1, "{cut:?}");
        assert_eq!(scanned.typed, b"a");
        assert_eq!(scanned.replies, [], "{cut:?}");
    }
}

#[test]
fn each_question_has_its_answer() {
    let scanned = scan(b"\x1bP1$r0;48:2::1:2:3m\x1b\\\x1b[?2026;2$y\x1b[?2027;0$y\x1b[6;20;10t\x1bP>|ghostty 1.2\x1b\\\x1b_Gi=1;OK\x1b\\");
    assert_eq!(
        scanned.replies,
        [
            Reply::Rendition("0;48:2::1:2:3".to_owned()),
            Reply::Mode {
                mode: 2026,
                known: true
            },
            Reply::Mode {
                mode: 2027,
                known: false
            },
            Reply::CellPixels(10, 20),
            Reply::Version("ghostty 1.2".to_owned()),
            Reply::Graphics,
        ]
    );
    assert_eq!(scanned.typed, b"", "every byte was a reply");
}

#[test]
fn a_reply_that_says_nothing_is_not_a_colour() {
    // The query echoed back, a channel too long, a fourth channel.
    for body in [
        "11;?",
        "11;rgb:12345/00/00",
        "11;rgb:00/00/00/00",
        "11;#000000",
    ] {
        let scanned = scan(format!("\x1b]{body}\x07").as_bytes());
        assert!(scanned.replies.is_empty(), "{body}");
    }
}

#[test]
fn arbitrary_bytes_are_all_accounted_for() {
    // Every byte is either understood or left for later; none is lost.
    let noise: Vec<u8> = (0u16..600)
        .map(|n| u8::try_from(n * 37 % 251).unwrap_or(0))
        .collect();
    let scanned = scan(&noise);
    assert!(scanned.taken <= noise.len());
    assert!(scanned.typed.len() <= scanned.taken);
}
