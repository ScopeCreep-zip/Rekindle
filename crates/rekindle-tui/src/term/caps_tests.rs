use super::*;

fn env(terminal: bool, vars: &[(&str, &str)]) -> Env {
    Env {
        terminal,
        vars: vars
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect(),
    }
}

fn depth_of(terminal: bool, vars: &[(&str, &str)]) -> Depth {
    depth(&env(terminal, vars), &Answered::default()).0
}

#[test]
fn not_a_terminal_wins_over_everything() {
    assert_eq!(depth_of(false, &[("COLORTERM", "truecolor")]), Depth::NoTty);
    assert_eq!(depth_of(false, &[("FORCE_COLOR", "3")]), Depth::NoTty);
}

#[test]
fn no_color_wins_over_a_forced_level() {
    let vars = [
        ("NO_COLOR", "1"),
        ("FORCE_COLOR", "3"),
        ("TERM", "xterm-256color"),
    ];
    assert_eq!(depth_of(true, &vars), Depth::NoColour);
    // Set and empty is not set.
    assert_eq!(
        depth_of(true, &[("NO_COLOR", ""), ("TERM", "xterm-256color")]),
        Depth::Ansi256
    );
}

#[test]
fn a_forced_level_wins_over_the_terminals_answer() {
    let answered = Answered {
        rgb: true,
        ..Answered::default()
    };
    let forced = env(true, &[("FORCE_COLOR", "2"), ("TERM", "xterm")]);
    assert_eq!(depth(&forced, &answered).0, Depth::Ansi256);
    assert_eq!(depth_of(true, &[("FORCE_COLOR", "0")]), Depth::NoColour);
    assert_eq!(depth_of(true, &[("CLICOLOR_FORCE", "1")]), Depth::Ansi16);
    assert_eq!(
        depth_of(true, &[("CLICOLOR_FORCE", "0"), ("TERM", "xterm-256color")]),
        Depth::Ansi256
    );
}

#[test]
fn the_terminals_answer_wins_over_the_environment() {
    let answered = Answered {
        rgb: true,
        ..Answered::default()
    };
    let (depth, evidence) = depth(&env(true, &[("TERM", "xterm")]), &answered);
    assert_eq!(depth, Depth::TrueColour);
    assert_eq!(evidence, Evidence::Reply("the 24-bit probe"));
}

#[test]
fn the_environment_is_read_last() {
    assert_eq!(
        depth_of(true, &[("COLORTERM", "truecolor"), ("TERM", "xterm")]),
        Depth::TrueColour
    );
    assert_eq!(
        depth_of(true, &[("TERM", "xterm-256color")]),
        Depth::Ansi256
    );
    assert_eq!(depth_of(true, &[("TERM", "xterm")]), Depth::Ansi16);
    assert_eq!(depth_of(true, &[("TERM", "dumb")]), Depth::NoColour);
}

#[test]
fn colorterm_is_not_believed_through_a_multiplexer() {
    let vars = [
        ("COLORTERM", "truecolor"),
        ("TERM", "tmux-256color"),
        ("TMUX", "/tmp/tmux-1000/default,1,0"),
    ];
    assert_eq!(depth_of(true, &vars), Depth::Ansi256);
    let (_, evidence) = depth(&env(true, &vars), &Answered::default());
    assert_eq!(evidence, Evidence::Env("TERM", "tmux-256color".to_owned()));
}

#[test]
fn apple_terminal_is_256() {
    let vars = [
        ("COLORTERM", "truecolor"),
        ("TERM", "xterm-256color"),
        ("TERM_PROGRAM", "Apple_Terminal"),
    ];
    assert_eq!(depth_of(true, &vars), Depth::Ansi256);
}

#[test]
fn the_innermost_multiplexer_is_the_one_named() {
    let both = env(true, &[("TMUX", "x"), ("TUIOS_SESSION", "k9")]);
    assert!(matches!(multiplexer(&both), Some((Multiplexer::Tuios, _))));
    assert!(matches!(
        multiplexer(&env(true, &[("STY", "1.pts")])),
        Some((Multiplexer::Screen, _))
    ));
    assert_eq!(multiplexer(&env(true, &[])), None);
}

#[test]
fn nothing_is_asked_where_it_must_not_be_written() {
    assert!(asked(&env(true, &[("TERM", "xterm-256color")])));
    assert!(!asked(&env(false, &[("TERM", "xterm-256color")])));
    assert!(!asked(&env(true, &[("TERM", "dumb")])));
    assert!(!asked(&env(true, &[])));
    assert!(!asked(&env(true, &[("TERM", "screen"), ("STY", "1.pts")])));
}

#[test]
fn silence_after_the_fence_is_no_and_silence_without_it_is_unknown() {
    let terminal = env(true, &[("TERM", "xterm-256color"), ("LANG", "en_GB.UTF-8")]);
    let fenced = Caps::decide(
        &terminal,
        &Answered {
            fenced: true,
            keyboard: true,
            ..Answered::default()
        },
    );
    assert_eq!(fenced.keyboard.value(), Some(true));
    assert_eq!(fenced.sync.value(), Some(false));
    assert_eq!(fenced.colours, Known::Unknown);
    assert_eq!(fenced.unicode.value(), Some(true));
    let silent = Caps::decide(&terminal, &Answered::default());
    assert_eq!(silent.keyboard, Known::Unknown);
    assert_eq!(silent.sync, Known::Unknown);
    assert_eq!(silent.depth.value(), Some(Depth::Ansi256));
}

#[test]
fn a_terminal_known_to_lose_keys_is_not_believed_about_its_keyboard() {
    let answered = Answered {
        fenced: true,
        keyboard: true,
        ..Answered::default()
    };
    let code_in_wsl = env(
        true,
        &[
            ("TERM", "xterm-256color"),
            ("WSL_DISTRO_NAME", "Ubuntu"),
            ("TERM_PROGRAM", "vscode"),
        ],
    );
    assert_eq!(
        Caps::decide(&code_in_wsl, &answered).keyboard.value(),
        Some(false)
    );
    // Either fact alone changes nothing.
    let code = env(
        true,
        &[("TERM", "xterm-256color"), ("TERM_PROGRAM", "vscode")],
    );
    assert_eq!(Caps::decide(&code, &answered).keyboard.value(), Some(true));
    let wsl = env(
        true,
        &[("TERM", "xterm-256color"), ("WSL_DISTRO_NAME", "Ubuntu")],
    );
    assert_eq!(Caps::decide(&wsl, &answered).keyboard.value(), Some(true));
}

#[test]
fn every_fact_is_shown_with_its_evidence_and_unknown_is_said() {
    let terminal = env(true, &[("TERM", "xterm-256color"), ("TUIOS_SESSION", "k9")]);
    let caps = Caps::decide(
        &terminal,
        &Answered {
            fenced: true,
            keyboard: true,
            background: Some([0x1d, 0x1f, 0x21]),
            foreground: Some([0xc5, 0xc8, 0xc6]),
            ..Answered::default()
        },
    );
    let rows = caps.rows();
    let row = |what: &str| {
        rows.iter()
            .find(|(name, ..)| *name == what)
            .map(|(_, value, evidence)| (value.as_str(), evidence.as_str()))
    };
    assert_eq!(
        row("Colour"),
        Some(("256 colours", "from TERM=xterm-256color"))
    );
    assert_eq!(row("Multiplexer"), Some(("tuios", "from TUIOS_SESSION=k9")));
    assert_eq!(
        row("Its own colours"),
        Some((
            "text #c5c8c6 on #1d1f21",
            "the terminal answered OSC 10 and 11"
        ))
    );
    assert_eq!(
        row("Keyboard protocol"),
        Some(("yes", "the terminal answered the keyboard protocol query"))
    );
    assert_eq!(
        row("Clipboard"),
        Some(("unknown", "the terminal did not say"))
    );
    assert_eq!(
        row("Cell size"),
        Some(("unknown", "the terminal did not say"))
    );
    assert_eq!(rows.len(), 10);
}

#[test]
fn the_locale_is_read_in_the_order_the_c_library_uses() {
    let caps = |vars: &[(&str, &str)]| Caps::decide(&env(true, vars), &Answered::default()).unicode;
    assert_eq!(
        caps(&[("LC_ALL", "C"), ("LANG", "en_GB.UTF-8")]).value(),
        Some(false)
    );
    assert_eq!(caps(&[("LC_CTYPE", "en_GB.utf8")]).value(), Some(true));
    assert_eq!(caps(&[]), Known::Unknown);
}
