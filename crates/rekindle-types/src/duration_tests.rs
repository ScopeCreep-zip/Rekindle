use super::parse;

#[test]
fn a_length_is_read_in_every_unit_it_is_worded_in() {
    for (text, seconds) in [
        ("30s", 30),
        ("5m", 300),
        ("24h", 86_400),
        ("7d", 604_800),
        ("2 weeks", 1_209_600),
        ("1 hour 30 minutes", 5_400),
        (" 1D 6h ", 108_000),
    ] {
        assert_eq!(parse(text), Some(seconds), "{text:?}");
    }
}

#[test]
fn nothing_is_guessed() {
    for text in [
        "",
        " ",
        "5",
        "m",
        "soon",
        "5 parsecs",
        "-1h",
        "1h 5",
        "99999999999999999999h",
        "18446744073709551615w",
    ] {
        assert_eq!(parse(text), None, "{text:?}");
    }
}
