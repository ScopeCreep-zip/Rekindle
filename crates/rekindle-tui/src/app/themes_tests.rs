use crate::tokens::{names, Depth, Glyphs, Theme};
use crate::words::asking as words;

#[test]
fn a_theme_that_misses_nothing_says_nothing_and_one_that_misses_says_how_many() {
    assert_eq!(words::theme_misses(&[]), None);
    let one = ["body on well is 4.38:1, and text asks 4.50:1".to_owned()];
    let said = words::theme_misses(&one).expect("it misses one");
    assert!(
        said.starts_with("1 contrast exception: body on well"),
        "{said}"
    );
    let two = [one[0].clone(), "line on ground is 2.10:1".to_owned()];
    let said = words::theme_misses(&two).expect("it misses two");
    assert!(said.starts_with("2 contrast exceptions"), "{said}");
    assert!(said.contains("body on well"), "the first is said: {said}");
}

/// Every theme offered can be shown: the selection lists none it would
/// then refuse.
#[test]
fn every_theme_offered_loads() {
    for name in names() {
        let loaded = Theme::load(name, Depth::TrueColour, Glyphs::UNICODE);
        assert!(loaded.is_ok(), "{name}: {:?}", loaded.err());
    }
    assert!(names().len() > 40, "ours and opaline's: {}", names().len());
}

fn app() -> super::App {
    let mut app = crate::app::tabs_tests::app();
    app.theme =
        Theme::load(&app.config.theme, Depth::TrueColour, Glyphs::UNICODE).expect("default theme");
    app
}

#[tokio::test]
async fn preview_paints_the_whole_background_and_cancel_restores_it() {
    use crate::input::action::Action;
    use crate::overlay::picker::Look;
    use crate::tokens::{Chrome, Token};
    use ratatui::{buffer::Buffer, layout::Rect, style::Color};

    for chrome in [Chrome::Quiet, Chrome::Pipes] {
        let mut app = app();
        app.theme = Theme::load("terminal", Depth::TrueColour, Glyphs::UNICODE)
            .expect("terminal theme")
            .with_chrome(chrome);
        app.pick_theme();
        for name in ["rekindle-light", "github-light", "rekindle-dark"] {
            highlight(&mut app, &Look::Theme(name.to_owned()));
            let [r, g, b] = app.theme.rgb(Token::Ground);
            for area in [Rect::new(3, 4, 120, 40), Rect::new(3, 4, 40, 60)] {
                let mut buffer = Buffer::empty(area);
                app.draw(area, &mut buffer);
                assert_eq!(
                    buffer[(area.x, area.y + 2)].bg,
                    Color::Rgb(r, g, b),
                    "{name} must paint the workspace behind the chooser in {chrome:?}"
                );
            }
        }
        app.act(Action::Escape);
        let area = Rect::new(0, 0, 120, 40);
        let mut buffer = Buffer::empty(area);
        app.draw(area, &mut buffer);
        assert_eq!(app.theme.name(), "terminal");
        assert_eq!(buffer[(0, 2)].bg, Color::Reset);
    }
}

#[tokio::test]
async fn settings_panels_keep_the_preview_background_in_both_chromes() {
    use crate::overlay::page::Page;
    use crate::overlay::picker::Look;
    use crate::tokens::{Chrome, Token};
    use ratatui::{buffer::Buffer, layout::Rect, style::Color};

    for chrome in [Chrome::Quiet, Chrome::Pipes] {
        let mut app = app();
        app.theme = app.theme.clone().with_chrome(chrome);
        app.show(Page::Settings);
        app.pick_theme();
        for name in ["github-light", "rekindle-dark"] {
            highlight(&mut app, &Look::Theme(name.to_owned()));
            let area = Rect::new(0, 0, 160, 40);
            let mut buffer = Buffer::empty(area);
            app.draw(area, &mut buffer);
            let [r, g, b] = app.theme.rgb(Token::Ground);
            for cell in &buffer.content {
                assert_ne!(
                    cell.bg,
                    Color::Reset,
                    "{name} {chrome:?}: panel canvas must not restore terminal background"
                );
            }
            assert_eq!(buffer[(0, 3)].bg, Color::Rgb(r, g, b));
        }
    }
}

#[tokio::test]
async fn highlighting_previews_the_shared_theme_and_escape_restores_it() {
    let mut app = app();
    let original = app.theme.name().to_owned();
    app.pick_theme();
    let next = names()
        .into_iter()
        .find(|name| *name != original)
        .expect("another theme");
    if let Some(crate::overlay::Over::Picker(picker)) = app.focus.top() {
        let item = picker.listing.item_for(|choice| matches!(choice, crate::overlay::picker::Does::Look(crate::overlay::picker::Look::Theme(name)) if name == next)).expect("theme choice");
        assert!(picker.listing.focus_named(&item.key()));
    }
    app.try_look();
    assert_eq!(
        app.theme.name(),
        next,
        "selection changes the theme used by all surfaces"
    );
    assert_eq!(
        app.config.theme, original,
        "preview is not a committed preference"
    );
    app.act(crate::input::action::Action::Escape);
    app.try_look();
    assert_eq!(app.theme.name(), original);
}

#[tokio::test]
async fn accepting_saves_and_a_failed_save_keeps_the_chooser() {
    let dir = tempfile::tempdir().expect("config directory");
    let path = dir.path().join("config.toml");
    std::fs::write(&path, "# retained\n[tui]\nanimations = false\n").expect("config file");
    let mut app = app();
    app.config_path(Some(path.clone()));
    app.pick_theme();
    let name = app.theme.name().to_owned();
    app.act(crate::input::action::Action::Accept);
    assert!(
        app.focus.top().is_none(),
        "successful save closes the chooser"
    );
    assert_eq!(
        rekindle_client::config::load(Some(&path))
            .expect("reload")
            .tui
            .theme,
        name
    );
    assert!(std::fs::read_to_string(&path)
        .expect("config")
        .contains("# retained"));
    app.pick_theme();
    std::fs::write(&path, "[invalid").expect("invalid file");
    app.act(crate::input::action::Action::Accept);
    assert!(
        matches!(app.focus.top(), Some(crate::overlay::Over::Picker(_))),
        "failed save retains selection"
    );
    assert_eq!(std::fs::read_to_string(path).expect("config"), "[invalid");
}

fn offer(app: &mut super::App, looks: &[crate::overlay::picker::Look]) {
    let choices = looks
        .iter()
        .map(|look| {
            crate::overlay::picker::Choice::new(
                "appearance",
                Ok(crate::overlay::picker::Does::Look(look.clone())),
            )
        })
        .collect();
    app.pick_look("Appearance", choices);
}

fn highlight(app: &mut super::App, look: &crate::overlay::picker::Look) {
    let Some(crate::overlay::Over::Picker(picker)) = app.focus.top() else {
        panic!("appearance chooser")
    };
    let item = picker
        .listing
        .item_for(
            |choice| matches!(choice, crate::overlay::picker::Does::Look(held) if held == look),
        )
        .expect("offered look");
    assert!(picker.listing.focus_named(&item.key()));
    app.try_look();
}

#[tokio::test]
async fn style_and_motion_start_on_current_values_and_cancel_without_writing() {
    use crate::input::action::Action;
    use crate::overlay::picker::Look;
    use crate::tokens::Chrome;

    let dir = tempfile::tempdir().expect("configuration directory");
    let path = dir.path().join("config.toml");
    let original = "[tui]\nchrome = 'pipes'\nanimations = false\n";
    std::fs::write(&path, original).expect("configuration");
    let mut app = app();
    app.config_path(Some(path.clone()));
    app.theme = app.theme.clone().with_chrome(Chrome::Pipes);
    app.config.chrome = Chrome::Pipes;
    app.config.animations = false;
    offer(
        &mut app,
        &[Look::Chrome(Chrome::Quiet), Look::Chrome(Chrome::Pipes)],
    );
    app.try_look();
    assert_eq!(
        app.theme.chrome(),
        Chrome::Pipes,
        "opening a chooser must not change appearance"
    );
    highlight(&mut app, &Look::Chrome(Chrome::Quiet));
    assert_eq!(app.theme.chrome(), Chrome::Quiet);
    app.act(Action::Escape);
    app.try_look();
    assert_eq!(app.theme.chrome(), Chrome::Pipes);
    offer(&mut app, &[Look::Animations(true), Look::Animations(false)]);
    app.try_look();
    assert!(
        !app.config.animations,
        "opening motion must select current preference"
    );
    highlight(&mut app, &Look::Animations(true));
    assert!(app.config.animations);
    app.act(Action::Escape);
    app.try_look();
    assert!(!app.config.animations);
    assert_eq!(
        std::fs::read_to_string(path).expect("configuration"),
        original
    );
}

#[tokio::test]
async fn failed_style_save_keeps_preview_and_retry_persists_it_with_motion() {
    use crate::input::action::Action;
    use crate::overlay::picker::Look;

    let dir = tempfile::tempdir().expect("configuration directory");
    let path = dir.path().join("config.toml");
    std::fs::write(&path, "[invalid").expect("configuration");
    let mut app = app();
    app.config_path(Some(path.clone()));
    let original = app.theme.chrome();
    let proposed = original.other();
    offer(&mut app, &[Look::Chrome(original), Look::Chrome(proposed)]);
    highlight(&mut app, &Look::Chrome(proposed));
    app.act(Action::Accept);
    assert!(matches!(
        app.focus.top(),
        Some(crate::overlay::Over::Picker(_))
    ));
    assert_eq!(app.theme.chrome(), proposed);
    assert_eq!(
        app.config.chrome, original,
        "failed preview must not become the saved preference"
    );
    std::fs::write(&path, "[tui]\n").expect("repair configuration");
    app.act(Action::Accept);
    assert!(app.focus.top().is_none());
    offer(&mut app, &[Look::Animations(false), Look::Animations(true)]);
    highlight(&mut app, &Look::Animations(false));
    app.act(Action::Accept);
    let config = rekindle_client::config::load(Some(&path)).expect("reload");
    assert_eq!(config.tui.chrome, proposed);
    assert!(!config.tui.animations);
}

/// The shipped theme `name` as the Host would serve it for a desktop skin.
fn skin_like(name: &str) -> rekindle_types::dto::skin_library::SkinApplied {
    use rekindle_types::dto::skin::SkinBase;
    use rekindle_types::dto::skin_library::{SkinApplied, SkinPaletteColour};

    let theme = Theme::load(name, Depth::TrueColour, Glyphs::UNICODE).expect("a shipped theme");
    let colour = |token: &crate::tokens::Token| SkinPaletteColour {
        role: token.name().to_owned(),
        rgb: theme.rgb(*token),
    };
    SkinApplied {
        id: "builtin:symbiosis".to_owned(),
        base: if theme.is_light() {
            SkinBase::Light
        } else {
            SkinBase::Dark
        },
        tokens_href: String::new(),
        regions: Vec::new(),
        images: Vec::new(),
        frame_images: std::collections::BTreeMap::new(),
        palette: crate::tokens::Token::STATED.iter().map(colour).collect(),
        shells: Vec::new(),
        title_logo: None,
    }
}

#[tokio::test]
async fn a_theme_that_was_chosen_stays_whatever_the_desktop_wears() {
    use crate::overlay::picker::Look;

    let dir = tempfile::tempdir().expect("configuration directory");
    let path = dir.path().join("config.toml");
    std::fs::write(&path, "[tui]\n").expect("configuration");
    let mut app = app();
    app.config_path(Some(path.clone()));
    app.keep_look(&Look::Theme("nord".to_owned()));
    assert_eq!(app.theme.name(), "nord");
    assert_eq!(app.config.theme, "nord");
    assert_eq!(
        rekindle_client::config::load(Some(&path))
            .expect("reload saved theme")
            .tui
            .theme,
        "nord"
    );
    let nord = app.theme.clone();
    app.apply_skin(&skin_like("rekindle-light"));
    assert_eq!(app.theme, nord);
    // The desktop's is there to be tried, and leaving it changes nothing.
    app.pick_theme();
    highlight(&mut app, &Look::Theme("desktop".to_owned()));
    assert!(app.theme.is_light(), "the skin itself is previewed");
    app.act(crate::input::action::Action::Escape);
    app.try_look();
    assert_eq!(app.theme, nord);
}

#[tokio::test]
async fn the_desktop_theme_changes_with_the_desktop_and_keeps_its_name() {
    let mut app = app();
    assert_eq!(app.theme.name(), "desktop", "until another is chosen");
    for name in ["rekindle-light", "rekindle-dark"] {
        app.apply_skin(&skin_like(name));
        let worn = Theme::load(name, Depth::TrueColour, Glyphs::UNICODE).expect("a shipped theme");
        assert_eq!(app.theme.is_light(), worn.is_light(), "{name}");
        assert_eq!(app.theme.title(), "Desktop", "never the skin's id");
        assert!(app.wears(&crate::overlay::picker::Look::Theme("desktop".to_owned())));
    }
}

#[tokio::test]
async fn cancelling_a_preview_restores_the_latest_terminal_colours() {
    use crate::input::action::Action;
    use crate::overlay::picker::Look;

    let mut app = app();
    app.theme =
        Theme::load("terminal", Depth::TrueColour, Glyphs::UNICODE).expect("terminal theme");
    app.follow_terminal([220, 220, 220], [20, 20, 20]);
    app.pick_theme();
    highlight(&mut app, &Look::Theme("rekindle-dark".to_owned()));
    app.follow_terminal([30, 30, 30], [240, 240, 240]);
    app.try_look();
    app.act(Action::Escape);
    app.try_look();
    assert_eq!(app.theme.name(), "terminal");
    assert!(
        app.theme.is_light(),
        "Escape restores the updated terminal-derived appearance"
    );
}
