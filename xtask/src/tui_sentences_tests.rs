use super::is_sentence;

#[test]
fn what_is_said_to_a_person_is_a_sentence() {
    for said in [
        "There is only one pane",
        "Nothing was posted here yet.",
        "Loading the thread",
        "NOT CONNECTED",
        "Reply {where_to}",
        "Failed: {why}",
    ] {
        assert!(is_sentence(said), "{said}");
    }
}

#[test]
fn keys_logs_formats_and_single_words_are_not() {
    for other in [
        "Loading",
        "Rekindle",
        "ctrl-c",
        "not answered",
        "a request broke off",
        "the frame has no tree",
        "{} {}",
        "{before} {text} {after}",
        "  {text}",
        "focus-left",
        "",
        " ",
    ] {
        assert!(!is_sentence(other), "{other}");
    }
}
