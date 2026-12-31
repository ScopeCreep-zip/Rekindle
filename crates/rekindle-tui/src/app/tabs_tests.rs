use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use super::App;
use crate::input::action::Action;
use crate::input::mode::Mode;
use crate::overlay::page::Page;
use crate::overlay::prompt::Asking;
use crate::overlay::Over;
use crate::tokens::Theme;

/// A client whose Host never answers.
pub(in crate::app) fn app() -> App {
    let connect: rekindle_client::attach::Connector =
        std::sync::Arc::new(|_| Box::pin(std::future::pending()));
    App::new(
        rekindle_types::config::user::TuiSection::default(),
        None,
        connect,
        Theme::narrowest().expect("theme"),
    )
}

#[tokio::test]
async fn restart_requires_explicit_confirmation_and_cancel_keeps_the_connection_tab() {
    use crate::overlay::picker::Does;
    let mut app = app();
    app.show(Page::Connection);
    let control = app
        .destination()
        .expect("connection")
        .view
        .setting(|does| matches!(does, Does::Prompt(Asking::RestartDaemon)))
        .expect("offline restart control");
    app.choose_in_destination(control);
    assert!(matches!(app.focus.top(), Some(Over::Prompt(_))));
    app.act(Action::Accept);
    assert!(!app.jobs.is_restarting(), "empty Enter never restarts");
    assert!(
        app.focus.top().is_none(),
        "default No dismisses confirmation"
    );
    app.prompt(Asking::RestartDaemon, "invalid");
    app.act(Action::Accept);
    let Some(Over::Prompt(prompt)) = app.focus.top() else {
        panic!("confirmation retained")
    };
    assert!(prompt.error.is_some());
    app.act(Action::Escape);
    assert!(app.focus.top().is_none());
    assert!(!app.jobs.is_restarting());
    assert_eq!(
        app.destination().expect("retained tab").page,
        Page::Connection
    );
}

#[tokio::test]
async fn unsuccessful_restart_keeps_a_visible_result_and_another_confirmed_attempt() {
    use crate::jobs::Done;
    use crate::overlay::picker::Does;
    let mut app = app();
    app.done(Done::Restarted(Err(rekindle_client::ClientError::Spawn(
        "service timeout".into(),
    ))));
    let area = Rect::new(0, 0, 160, 40);
    let mut buffer = Buffer::empty(area);
    app.draw(area, &mut buffer);
    let rendered: String = buffer
        .content
        .iter()
        .map(ratatui::buffer::Cell::symbol)
        .collect();
    assert!(rendered.contains("service timeout"), "{rendered}");
    let tab = app.destination().expect("connection recovery");
    assert_eq!(tab.page, Page::Connection);
    assert!(tab
        .view
        .setting(|does| matches!(does, Does::Prompt(Asking::RestartDaemon)))
        .is_some());
}

#[tokio::test]
async fn repeated_escape_returns_to_the_original_input_owner_without_closing_tabs() {
    let mut app = app();
    app.focus.enter(Mode::Insert);
    app.show(Page::Settings);
    app.show(Page::Connection);
    app.act(Action::Escape);
    assert_eq!(
        app.destination().expect("previous destination").page,
        Page::Settings
    );
    assert_eq!(app.tabs.pages.len(), 2);
    app.act(Action::Escape);
    assert!(
        app.destination().is_none(),
        "Escape must consume history, not alternate between pages"
    );
    assert_eq!(
        app.tabs.pages.len(),
        2,
        "only explicit close removes destinations"
    );
    assert_eq!(app.focus.mode(), Mode::Insert);
    app.show(Page::Connection);
    assert_eq!(app.tabs.pages.len(), 2, "returning reuses the retained tab");
}

#[tokio::test]
async fn reopening_reuses_the_destination_and_closing_restores_the_input_owner() {
    let mut app = app();
    app.focus.enter(Mode::Insert);
    app.show(Page::Settings);
    app.destination_mut()
        .expect("preferences")
        .view
        .listing
        .focus_named("action:themes");
    app.show(Page::Connection);
    app.show(Page::Settings);
    assert_eq!(app.tabs.pages.len(), 2);
    assert_eq!(app.destination().expect("active page").page, Page::Settings);
    assert_eq!(
        app.destination_mut()
            .expect("preferences")
            .view
            .listing
            .chosen(),
        Some(crate::pane::list::Item::Run(Action::Themes))
    );
    app.close_destination();
    assert_eq!(
        app.destination().expect("previous page").page,
        Page::Connection
    );
    app.close_destination();
    assert!(app.destination().is_none());
    assert_eq!(app.focus.mode(), Mode::Insert);
}

#[tokio::test]
async fn switching_tabs_retains_unfinished_child_input_and_routes_late_page_results() {
    let mut app = app();
    app.show(Page::Settings);
    app.prompt(
        Asking::Key(Action::Themes, crate::input::keymap::Table::Normal),
        "unfinished chord",
    );
    app.show(Page::Connection);
    app.fill_page(
        &Page::Settings,
        Ok(Page::Settings.local().expect("local page")),
    );
    assert!(app.focus.top().is_none());
    app.show(Page::Settings);
    let Some(Over::Prompt(prompt)) = app.focus.top() else {
        panic!("retained child prompt")
    };
    assert_eq!(prompt.field.text.text, "unfinished chord");
    app.act(Action::Escape);
    assert_eq!(
        app.destination().expect("parent remains").page,
        Page::Settings
    );
}

#[tokio::test]
async fn offline_preferences_are_a_full_content_pane_with_a_named_tab_in_both_looks() {
    for chrome in [crate::tokens::Chrome::Quiet, crate::tokens::Chrome::Pipes] {
        for width in [40, 84, 120] {
            let mut app = app();
            app.theme = app.theme.with_chrome(chrome);
            app.show(Page::Settings);
            let area = Rect::new(0, 0, width, 24);
            app.draw(area, &mut Buffer::empty(area));
            let root = app.root.as_ref().expect("semantic tree");
            let numbered = app.ids.number(root).expect("unique keys and focus");
            let tree = crate::a11y::text_form(&numbered);
            assert!(tree.contains("tab \"Settings\""), "{tree}");
            assert!(tree.contains("pane \"Settings\""), "{tree}");
            assert!(!tree.contains(" dialog "), "{tree}");
            assert_eq!(tree.matches("*focused").count(), 1, "{tree}");
            assert_eq!(app.screen.stage.width, width);
            assert_eq!(app.screen.stage.height, 23);
        }
    }
}

#[tokio::test]
async fn offline_tab_traversal_and_search_own_keys_before_the_first_frame() {
    use crate::input::keymap::Table;

    let mut app = app();
    app.show(Page::Settings);
    assert_eq!(app.table(), Table::Page);
    app.act(Action::Search);
    assert_eq!(app.table(), Table::Picker);
    app.act(Action::Escape);
    assert_eq!(app.table(), Table::Page);
    app.show(Page::Connection);
    app.next_tab(-1);
    assert_eq!(app.destination().expect("preferences").page, Page::Settings);
    app.next_tab(1);
    assert_eq!(
        app.destination().expect("connection").page,
        Page::Connection
    );
}

#[tokio::test]
async fn tab_visits_every_settings_category_without_activation_and_survives_reflow() {
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};

    for chrome in [crate::tokens::Chrome::Quiet, crate::tokens::Chrome::Pipes] {
        let mut app = app();
        app.theme = app.theme.with_chrome(chrome);
        app.show(Page::Settings);
        app.act(Action::Next);
        let original = app
            .destination_mut()
            .expect("settings")
            .view
            .listing
            .chosen();
        for (width, height) in [(160, 24), (40, 60), (84, 24)] {
            let area = Rect::new(0, 0, width, height);
            for category in ["Accessibility", "Shortcuts", "Appearance"] {
                app.input(Event::Key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE)));
                app.draw(area, &mut Buffer::empty(area));
                let node = app.destination().expect("settings").view.node(area);
                let selected = node
                    .children
                    .iter()
                    .find(|node| node.selected == Some(true))
                    .expect("selected category");
                assert_eq!(selected.name, category, "{width}x{height}");
                assert!(
                    !selected.bounds.is_empty(),
                    "focused category stays on screen"
                );
                assert!(app.focus.top().is_none(), "Tab never activates a control");
            }
            assert_eq!(
                app.destination_mut()
                    .expect("settings")
                    .view
                    .listing
                    .chosen(),
                original
            );
        }
        app.input(Event::Key(KeyEvent::new(
            KeyCode::BackTab,
            KeyModifiers::SHIFT,
        )));
        let area = Rect::new(0, 0, 120, 24);
        app.draw(area, &mut Buffer::empty(area));
        let node = app.destination().expect("settings").view.node(area);
        assert!(node
            .children
            .iter()
            .any(|node| node.name == "Shortcuts" && node.selected == Some(true)));
    }
}

#[tokio::test]
async fn profile_qr_returns_to_its_parent_and_refreshes_while_retained() {
    use crate::overlay::page::Contents;

    let mut app = app();
    app.show(Page::FriendQr);
    let held = app.destination().expect("QR detail");
    assert_eq!(held.page, Page::Profile);
    assert_eq!(held.location, Page::FriendQr);
    app.act(Action::Escape);
    assert_eq!(app.destination().expect("parent").location, Page::Profile);
    app.show(Page::Connection);
    app.fill_page(
        &Page::FriendQr,
        Ok(Contents {
            title: "Current sharing QR".to_owned(),
            ..Contents::default()
        }),
    );
    app.show(Page::FriendQr);
    assert_eq!(app.tabs.pages.len(), 2);
    assert_eq!(
        app.destination()
            .expect("retained QR")
            .view
            .node(Rect::default())
            .name,
        "Current sharing QR"
    );
    app.act(Action::Escape);
    assert_eq!(app.destination().expect("parent").location, Page::Profile);
}

#[tokio::test]
async fn profile_refresh_failure_preserves_the_named_tab_and_content() {
    use crate::overlay::page::Contents;
    use crate::pane::list::{Item, Row};

    let mut app = app();
    let page = Page::Friend("test-profile".to_owned());
    app.show(page.clone());
    app.fill_page(
        &page,
        Ok(Contents {
            title: "Test profile".to_owned(),
            rows: vec![Row::new(Item::Run(Action::People), "People")],
            choices: Vec::new(),
        }),
    );
    app.fill_page(
        &page,
        Err(rekindle_client::ClientError::Daemon {
            code: 1,
            message: "Unavailable".to_owned(),
            remediation: None,
        }),
    );
    let held = app.destination_mut().expect("profile");
    assert_eq!(held.name.as_deref(), Some("Test profile"));
    assert_eq!(held.view.node(Rect::default()).name, "Test profile");
    assert_eq!(held.view.listing.chosen(), Some(Item::Run(Action::People)));
}

#[tokio::test]
async fn interrupted_refresh_keeps_profile_identity_content_and_visible_staleness() {
    use crate::jobs::{Done, Lost};
    use crate::overlay::page::Contents;
    use crate::pane::list::{Item, Row};

    let mut app = app();
    let page = Page::Friend("test-profile".to_owned());
    app.show(page.clone());
    app.fill_page(
        &page,
        Ok(Contents {
            title: "Test profile".to_owned(),
            rows: vec![Row::new(Item::Run(Action::People), "People")],
            choices: Vec::new(),
        }),
    );
    app.done(Done::Broke(Lost::Page(page)));
    let held = app.destination_mut().expect("profile");
    assert_eq!(held.name.as_deref(), Some("Test profile"));
    assert_eq!(held.view.listing.chosen(), Some(Item::Run(Action::People)));
    let node = held.view.node(Rect::default());
    assert_eq!(node.name, "Test profile");
    assert!(node
        .children
        .iter()
        .any(|child| child.key == "refresh-status" && child.name.contains("Not updated")));
}

/// Every layer there is, over a page, through a terminal turned on its side
/// and back: nothing is drawn or offered outside it, and nothing typed or
/// chosen is lost.
#[tokio::test]
async fn every_layer_follows_a_terminal_that_changes_shape() {
    const SHAPES: [(u16, u16); 9] = [
        (160, 24),
        (24, 80),
        (58, 37),
        (3, 2),
        (0, 0),
        (1, 40),
        (120, 3),
        (40, 24),
        (160, 24),
    ];
    let layers: [(&str, fn(&mut App)); 5] = [
        ("page", |_| {}),
        ("picker", |app| app.act(Action::Palette)),
        ("themes", App::pick_theme),
        ("prompt", |app| {
            app.prompt(
                Asking::Key(Action::Themes, crate::input::keymap::Table::Normal),
                "unfinished",
            );
        }),
        ("sheet", |app| {
            app.focus.press(
                crate::input::key::Key::parse("ctrl-space").expect("a key"),
                &app.keymap,
                &app.snapshot(),
                tokio::time::Instant::now(),
            );
            app.sheet.reveal();
        }),
    ];
    for chrome in [crate::tokens::Chrome::Quiet, crate::tokens::Chrome::Pipes] {
        for (name, open) in layers {
            let mut app = app();
            app.theme = app.theme.with_chrome(chrome);
            app.show(Page::Settings);
            open(&mut app);
            for (width, height) in SHAPES {
                let area = Rect::new(0, 0, width, height);
                app.draw(area, &mut Buffer::empty(area));
                let root = app.root.as_ref().expect("a tree");
                let numbered = app.ids.number(root).expect("one focus and unique keys");
                // One that is not drawn has no size, and is nowhere.
                let nodes = numbered.iter().map(|held| held.node);
                for node in nodes.filter(|node| !node.bounds.is_empty()) {
                    assert_eq!(
                        node.bounds.intersection(area),
                        node.bounds,
                        "{name}, {chrome:?}, {width}x{height}: {}",
                        node.key
                    );
                }
            }
            if let Some(Over::Prompt(prompt)) = app.focus.top() {
                assert_eq!(prompt.field.text.text, "unfinished");
            }
        }
    }
}

/// What the Host would not take is asked for again as it was written.
#[tokio::test]
async fn an_answer_that_is_none_stays_to_be_put_right() {
    let mut app = app();
    let too_long = "n".repeat(500);
    app.prompt(Asking::NewSession, &too_long);
    app.act(Action::Accept);
    let Some(Over::Prompt(prompt)) = app.focus.top() else {
        panic!("the question is still open")
    };
    assert_eq!(prompt.field.text.text, too_long);
    assert!(prompt.error.is_some(), "and says why");
}

/// Panes are out of sight behind a page, so what moves them says so.
#[tokio::test]
async fn panes_are_left_alone_while_a_page_is_shown() {
    let mut app = app();
    app.show(Page::Settings);
    let state = app.snapshot();
    for action in [Action::SplitRight, Action::Equalise, Action::ToggleSidebar] {
        assert_eq!(
            action.refusal(&state),
            Some(crate::words::refusal::ON_A_PAGE),
            "{action:?}"
        );
    }
    let sidebar = app.show_sidebar;
    app.act(Action::ToggleSidebar);
    assert_eq!(app.show_sidebar, sidebar);
}

#[tokio::test]
async fn social_submission_without_a_connection_preserves_the_form() {
    let mut app = app();
    app.show(Page::Settings);
    app.prompt(Asking::Community, "Proposed community");
    app.act(Action::Accept);
    let Some(Over::Prompt(prompt)) = app.focus.top() else {
        panic!("form retained")
    };
    assert_eq!(prompt.field.text.text, "Proposed community");
    assert!(!prompt.pending);
    assert!(prompt.error.is_some());
}

/// What is no timer is put right where it was written, and is not asked of
/// the Host.
#[tokio::test]
async fn text_that_is_no_timer_stays_in_its_form_and_says_what_is() {
    let mut app = app();
    app.show(Page::Group("ab".repeat(16)));
    app.prompt(Asking::Timer("ab".repeat(16)), "soon");
    app.act(Action::Accept);
    let Some(Over::Prompt(prompt)) = app.focus.top() else {
        panic!("form retained")
    };
    assert_eq!(prompt.field.text.text, "soon");
    assert!(!prompt.pending);
    assert_eq!(
        prompt.error.as_deref(),
        Some(crate::words::asking::NOT_A_TIMER)
    );
    app.act(Action::Escape);
    assert!(app.focus.top().is_none(), "there was one form, not two");
}

/// What is known of the terminal stands in its panel, and recovering the
/// service in one of its own.
#[tokio::test]
async fn facts_of_the_terminal_are_not_told_as_service_recovery() {
    let mut app = app();
    app.show(Page::Connection);
    let area = Rect::new(0, 0, 160, 60);
    app.draw(area, &mut Buffer::empty(area));
    let node = app.destination().expect("connection").view.node(area);
    let rows = |section: &str| -> Vec<String> {
        node.children
            .iter()
            .find(|panel| panel.key == format!("section:{section}"))
            .expect("a panel")
            .children
            .iter()
            .map(|row| row.name.as_str().to_owned())
            .collect()
    };
    assert_eq!(rows("Service recovery"), ["Restart rekindled"]);
    let theme = app.theme.title().to_owned();
    assert!(rows("This terminal").contains(&theme));
}

#[tokio::test]
async fn a_late_social_refusal_stays_with_its_originating_tab() {
    let mut app = app();
    app.show(Page::Settings);
    app.prompt(Asking::Community, "Proposed community");
    let id = match app.focus.top() {
        Some(Over::Prompt(prompt)) => {
            prompt.pending = true;
            prompt.id
        }
        _ => panic!("form"),
    };
    app.show(Page::Connection);
    app.finish_submitted(id, Some("Service refused the request"));
    assert!(app.focus.top().is_none());
    assert_eq!(
        app.destination().expect("current tab").page,
        Page::Connection
    );
    app.show(Page::Settings);
    let Some(Over::Prompt(prompt)) = app.focus.top() else {
        panic!("retained form")
    };
    assert_eq!(prompt.field.text.text, "Proposed community");
    assert_eq!(prompt.error.as_deref(), Some("Service refused the request"));
    assert!(!prompt.pending);
    app.finish_submitted(id, None);
    assert!(app.focus.top().is_none());
}
