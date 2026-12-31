use opaline::OpalineColor;
use ratatui::style::{Color, Modifier};

use super::derive::{solve, step, Stated, CURSOR_ROW};
use super::*;

const DEPTHS: [Depth; 5] = [
    Depth::NoTty,
    Depth::NoColour,
    Depth::Ansi16,
    Depth::Ansi256,
    Depth::TrueColour,
];

fn grey(level: u8) -> OpalineColor {
    OpalineColor::new(level, level, level)
}

/// A theme of greys with one blue and one red, on `ground` with `body` text.
fn stated(ground: OpalineColor, body: OpalineColor) -> Stated {
    let dark = ground.luminance() < body.luminance();
    let (blue, red) = if dark {
        (
            OpalineColor::new(0x8c, 0xc4, 0xff),
            OpalineColor::new(0xff, 0xae, 0xa1),
        )
    } else {
        (
            OpalineColor::new(0x0b, 0x4f, 0x8a),
            OpalineColor::new(0x8a, 0x00, 0x00),
        )
    };
    // Muted is stated as a theme must state it: readable on the fill
    // furthest from the ground.
    let furthest = step(ground, body, CURSOR_ROW);
    Stated {
        ground,
        body,
        muted: body
            .lerp(ground, 0.3)
            .ensure_contrast(furthest, floors::TEXT_FLOOR),
        accent: blue,
        attention: red,
        own: blue,
        error: red,
        warning: red,
        success: blue,
        line: body.lerp(ground, 0.4),
        link: blue,
    }
}

#[test]
fn every_shipped_theme_meets_every_floor() {
    for (name, _) in SHIPPED {
        for depth in DEPTHS {
            if let Err(error) = Theme::load(name, depth, Glyphs::UNICODE) {
                panic!("{name} at {depth:?}: {error}");
            }
        }
    }
}

/// Every theme opaline ships can be named and is never refused: none was
/// written for these floors.
#[test]
fn every_theme_opaline_ships_loads_at_every_depth() {
    let theirs = opaline::builtins::builtin_names();
    assert!(theirs.len() >= 30, "{} themes", theirs.len());
    let mut refused = Vec::new();
    for (name, _) in theirs {
        assert!(names().contains(name), "{name} can be named");
        for depth in DEPTHS {
            if let Err(error) = Theme::load(name, depth, Glyphs::UNICODE) {
                refused.push(format!("{name} at {depth:?}: {error}"));
            }
        }
    }
    assert_eq!(refused, Vec::<String>::new());
}

/// Such a theme is shown in its author's colours, and says each floor those
/// colours miss. A theme of ours misses none.
#[test]
fn a_theme_from_elsewhere_keeps_its_colours_and_says_what_it_misses() {
    let load = |name: &str| Theme::load(name, Depth::TrueColour, Glyphs::UNICODE).expect("loads");
    let nord = load("nord");
    assert_eq!(nord.rgb(Token::Ground), [0x2e, 0x34, 0x40]);
    assert_eq!(nord.rgb(Token::Body), [0xd8, 0xde, 0xe9]);
    assert_eq!(nord.rgb(Token::Accent), [0x88, 0xc0, 0xd0]);
    assert_eq!(nord.rgb(Token::Error), [0xbf, 0x61, 0x6a]);
    // Solarized's body is under the text floor on a lifted fill.
    let missed = load("solarized-dark").missed().to_vec();
    assert!(
        missed.iter().any(|said| said.starts_with("body on ")),
        "{missed:?}"
    );
    for (name, _) in SHIPPED {
        assert_eq!(load(name).missed(), [] as [String; 0], "{name}");
    }
}

#[test]
fn a_theme_solved_from_either_polarity_meets_every_floor() {
    for (ground, body) in [
        (grey(0), grey(255)),
        (grey(255), grey(0)),
        (grey(0x0a), grey(0xe7)),
        (grey(0xfa), grey(0x1a)),
        (
            OpalineColor::new(0x1d, 0x1f, 0x21),
            OpalineColor::new(0xc5, 0xc8, 0xc6),
        ),
        (
            OpalineColor::new(0xfd, 0xf6, 0xe3),
            OpalineColor::new(0x07, 0x36, 0x42),
        ),
    ] {
        let colours = solve(&stated(ground, body));
        if let Err(error) = floors::check(&colours) {
            panic!("{ground} with {body}: {error}");
        }
    }
}

#[test]
fn a_theme_under_a_floor_is_refused_and_says_which() {
    // Text a hair off its ground.
    let error = floors::check(&solve(&stated(grey(0x20), grey(0x60))))
        .expect_err("grey on grey does not read");
    let ThemeError::Contrast {
        on, ratio, floor, ..
    } = error
    else {
        panic!("a contrast error names the pair: {error}");
    };
    assert_eq!(floor, Floor::Text);
    assert!(ratio < floors::TEXT_FLOOR, "{ratio}");
    assert!(Token::FILLS.contains(&on));
    // Text equal to its ground.
    assert!(floors::check(&solve(&stated(grey(0x80), grey(0x80)))).is_err());
    // One hue for two questions.
    let mut one_hue = stated(grey(0), grey(255));
    one_hue.attention = one_hue.accent;
    assert!(matches!(
        floors::check(&solve(&one_hue)),
        Err(ThemeError::SameHue { .. })
    ));
}

#[test]
fn the_text_floor_is_held_on_both_sides() {
    // #767676 on white is 4.54:1; #777777 is 4.48:1.
    let on_white = |level| {
        let mut theme = stated(grey(255), grey(0));
        theme.link = grey(level);
        solve(&theme).link.contrast_ratio(grey(255))
    };
    assert!(on_white(0x76) >= floors::TEXT_FLOOR);
    assert!(on_white(0x77) < floors::TEXT_FLOOR);
}

#[test]
fn roles_must_be_the_stated_tokens_each_once() {
    let all: Vec<(&str, [u8; 3])> = Token::STATED
        .iter()
        .map(|token| {
            let rgb = match token {
                Token::Ground => [0, 0, 0],
                Token::Accent | Token::Own | Token::Success | Token::Link => [0x8c, 0xc4, 0xff],
                Token::Attention | Token::Error | Token::Warning => [0xff, 0xae, 0xa1],
                Token::Muted | Token::Line => [0xa0, 0xa0, 0xa0],
                _ => [0xff, 0xff, 0xff],
            };
            (token.name(), rgb)
        })
        .collect();
    let load = |roles: Vec<(&str, [u8; 3])>| {
        Theme::from_roles("skin", false, roles, Depth::TrueColour, Glyphs::UNICODE)
    };
    let theme = load(all.clone()).expect("every role once loads");
    assert_eq!(
        theme.text(Token::Accent).fg,
        Some(Color::Rgb(0x8c, 0xc4, 0xff))
    );
    let mut short = all.clone();
    short.pop();
    assert!(matches!(load(short), Err(ThemeError::Missing(names)) if names == ["link"]));
    let mut twice = all.clone();
    twice.push(("ground", [1, 1, 1]));
    assert!(matches!(load(twice), Err(ThemeError::Unknown(_))));
    let mut stray = all;
    stray.push(("well", [1, 1, 1]));
    assert!(matches!(load(stray), Err(ThemeError::Unknown(names)) if names == ["well"]));
}

#[test]
fn a_theme_that_is_not_there_names_the_ones_that_are() {
    let error = Theme::load("no-such-theme", Depth::TrueColour, Glyphs::UNICODE)
        .expect_err("no such theme");
    let said = error.to_string();
    for (name, _) in SHIPPED {
        assert!(said.contains(name), "{said}");
    }
}

#[test]
fn host_text_is_adapted_to_derived_surfaces_without_changing_the_ground() {
    let original =
        Theme::load("rekindle-light", Depth::TrueColour, Glyphs::UNICODE).expect("light theme");
    let ground = original.rgb(Token::Ground);
    let body = original.rgb(Token::Body);
    // A desktop link can read on the window but fail on the darker cursor row.
    let link = (0..=255)
        .map(grey)
        .find(|colour| {
            colour.contrast_ratio(OpalineColor::from(ground)) >= floors::TEXT_FLOOR
                && colour.contrast_ratio(original.colours.cursor_row) < floors::TEXT_FLOOR
        })
        .expect("a link between the two contrast boundaries");
    let roles = Token::STATED.iter().map(|token| {
        let rgb = if *token == Token::Link {
            [link.r, link.g, link.b]
        } else {
            original.rgb(*token)
        };
        (token.name(), rgb)
    });
    let adapted = Theme::from_roles("host", true, roles, Depth::TrueColour, Glyphs::UNICODE)
        .expect("desktop palette adapted to terminal surfaces");
    assert_eq!(adapted.rgb(Token::Ground), ground);
    assert_eq!(adapted.rgb(Token::Body), body);
    for fill in Token::FILLS {
        assert!(adapted.contrast(Token::Link, *fill) >= floors::TEXT_FLOOR);
    }
    floors::check(&adapted.colours).expect("all floors still enforced");
}

#[test]
fn host_adaptation_still_refuses_unreadable_body_text() {
    let original =
        Theme::load("rekindle-light", Depth::TrueColour, Glyphs::UNICODE).expect("light theme");
    let roles = Token::STATED.iter().map(|token| {
        let rgb = original.rgb(if *token == Token::Body {
            Token::Ground
        } else {
            *token
        });
        (token.name(), rgb)
    });
    assert!(matches!(
        Theme::from_roles("host", true, roles, Depth::TrueColour, Glyphs::UNICODE),
        Err(ThemeError::Contrast { .. })
    ));
}

#[test]
fn state_survives_sixteen_colours_and_none() {
    for depth in [Depth::NoColour, Depth::Ansi16] {
        let theme = Theme::load("rekindle-dark", depth, Glyphs::ASCII).expect("loads");
        let rest = theme.state(State::Rest);
        for state in [State::Focused, State::Selected, State::Disabled] {
            let style = theme.state(state);
            assert_ne!(
                style.add_modifier, rest.add_modifier,
                "{state:?} at {depth:?} is told by more than a colour"
            );
        }
        assert!(theme
            .state(State::Selected)
            .add_modifier
            .contains(Modifier::REVERSED));
    }
}

#[test]
fn nothing_but_text_reaches_what_is_not_a_terminal() {
    let theme = Theme::load("rekindle-dark", Depth::NoTty, Glyphs::ASCII).expect("loads");
    for state in [
        State::Rest,
        State::Focused,
        State::Selected,
        State::Disabled,
    ] {
        let style = theme.state(state);
        assert_eq!((style.fg, style.bg), (None, None));
        assert!(style.add_modifier.is_empty(), "{state:?}");
    }
    assert_eq!(theme.on(Token::Body, Token::Well).fg, None);
    assert!(theme.weight(Modifier::BOLD).add_modifier.is_empty());
}

#[test]
fn two_depths_coexist() {
    let load = |depth| Theme::load("rekindle-dark", depth, Glyphs::UNICODE).expect("loads");
    let (full, indexed, scheme) = (
        load(Depth::TrueColour),
        load(Depth::Ansi256),
        load(Depth::Ansi16),
    );
    assert_eq!(
        full.text(Token::Accent).fg,
        Some(Color::Rgb(0x34, 0x91, 0xd8))
    );
    assert!(matches!(
        indexed.text(Token::Accent).fg,
        Some(Color::Indexed(16..))
    ));
    assert_eq!(scheme.text(Token::Error).fg, Some(Color::LightRed));
    // Asked again after the others, the first still answers in its depth.
    assert_eq!(
        full.text(Token::Accent).fg,
        Some(Color::Rgb(0x34, 0x91, 0xd8))
    );
}

#[test]
fn the_terminal_theme_leaves_the_ground_to_the_terminal() {
    let theme = Theme::load("terminal", Depth::TrueColour, Glyphs::UNICODE).expect("loads");
    assert_eq!(theme.fill(Token::Ground).bg, Some(Color::Reset));
    assert_eq!(theme.text(Token::Body).fg, Some(Color::Reset));
    assert!(matches!(theme.fill(Token::Well).bg, Some(Color::Rgb(..))));
}

#[test]
fn css_has_every_token() {
    let css = Theme::load("rekindle-light", Depth::TrueColour, Glyphs::UNICODE)
        .expect("loads")
        .css();
    for token in Token::ALL {
        assert!(
            css.contains(&format!("--rekindle-{}: #", token.name())),
            "{css}"
        );
    }
}

#[test]
fn every_mark_has_a_plain_form() {
    let marks = [
        Glyph::Bar,
        Glyph::Selected,
        Glyph::Unselected,
        Glyph::Checked,
        Glyph::Unchecked,
        Glyph::Cut,
        Glyph::Folded,
        Glyph::Open,
        Glyph::Rule,
        Glyph::Seam,
        Glyph::Thumb,
        Glyph::Quote,
        Glyph::Caret,
        Glyph::Dot,
        Glyph::Level(0),
        Glyph::Level(1),
        Glyph::Level(2),
        Glyph::Level(3),
        Glyph::Level(4),
        Glyph::Silenced,
        Glyph::Waiting,
        Glyph::Sent,
        Glyph::Failed,
    ];
    for mark in marks {
        let plain = Glyphs::ASCII.of(mark);
        assert!(plain.is_ascii() && !plain.is_empty(), "{mark:?}");
        assert!(!Glyphs::UNICODE.of(mark).is_empty(), "{mark:?}");
    }
    assert_eq!(
        crate::text::width(Glyphs::UNICODE.of(Glyph::Cut)),
        crate::text::Cells(1)
    );
    assert_eq!(
        crate::text::width(Glyphs::ASCII.of(Glyph::Cut)),
        crate::text::Cells(1)
    );
    assert_ne!(
        Glyphs::ASCII.of(Glyph::Selected),
        Glyphs::ASCII.of(Glyph::Unselected)
    );
}
