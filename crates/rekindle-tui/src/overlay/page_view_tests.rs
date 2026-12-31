use std::sync::Arc;

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use super::PageView;
use crate::input::action::Action;
use crate::overlay::page::Contents;
use crate::pane::list::{Item, Row};
use crate::tokens::{Chrome, Theme};

fn page() -> PageView {
    let mut view = PageView::loading("Settings", Arc::new(|| {}));
    view.show(Contents {
        title: "Settings".to_owned(),
        rows: vec![Row {
            detail: Some("Preview the entire interface before saving".to_owned()),
            ..Row::new(Item::Run(Action::Themes), "Themes")
        }],
        choices: Vec::new(),
    });
    view
}

#[test]
fn clicks_outside_a_panel_do_not_activate_its_control() {
    for chrome in [Chrome::Quiet, Chrome::Pipes] {
        let mut view = page();
        let area = Rect::new(0, 0, 160, 24);
        let theme = Theme::narrowest().expect("theme").with_chrome(chrome);
        view.draw(&theme, area, &mut Buffer::empty(area));
        let node = view.node(area);
        let row = node
            .children
            .iter()
            .flat_map(|panel| &panel.children)
            .find(|child| child.key == Item::Run(Action::Themes).key())
            .expect("theme control");
        assert!(!row.bounds.is_empty());
        assert_eq!(view.click((row.bounds.right() + 2, row.bounds.y)), None);
        assert_eq!(
            view.click((row.bounds.x, row.bounds.y)),
            Some(Item::Run(Action::Themes))
        );
    }
}

#[test]
fn an_empty_refresh_clears_pointer_targets_from_the_previous_frame() {
    let mut view = page();
    let area = Rect::new(0, 0, 84, 24);
    let theme = Theme::narrowest().expect("theme");
    view.draw(&theme, area, &mut Buffer::empty(area));
    let row = view
        .node(area)
        .children
        .into_iter()
        .flat_map(|panel| panel.children)
        .find(|child| child.key == Item::Run(Action::Themes).key())
        .expect("theme control");
    view.show(Contents {
        title: "Settings".to_owned(),
        ..Contents::default()
    });
    let mut buffer = Buffer::empty(area);
    view.draw(&theme, area, &mut buffer);
    assert_eq!(view.listing.click((row.bounds.x, row.bounds.y)), None);
    assert!(view.node(area).children.is_empty(), "nothing is left of it");
    let text: String = buffer
        .content()
        .iter()
        .map(ratatui::buffer::Cell::symbol)
        .collect();
    assert!(text.contains(crate::words::asking::NOTHING_MATCHES));
}

#[test]
fn leaving_search_keeps_the_filter_visible_until_the_next_escape() {
    let mut view = page();
    view.insert("theme");
    assert!(view.searching());
    assert!(view.stop_search());
    assert!(!view.searching());
    assert_eq!(view.listing.query().text, "theme");
    let area = Rect::new(0, 0, 84, 24);
    let theme = Theme::narrowest().expect("theme");
    view.draw(&theme, area, &mut Buffer::empty(area));
    let node = view.node(area);
    let query = node
        .children
        .iter()
        .find(|child| child.key == "query")
        .expect("retained filter");
    assert_eq!(query.value.as_deref(), Some("theme"));
    assert!(!query.focused);
    assert!(view.stop_search());
    assert!(
        view.listing.query().text.is_empty(),
        "nothing is left of it"
    );
    assert!(!view.stop_search());
}

#[test]
fn load_failures_preserve_the_page_identity_and_previously_shown_content() {
    let mut loading = PageView::loading("Profile", Arc::new(|| {}));
    assert!(!loading.fail("Connection unavailable"));
    assert_eq!(loading.node(Rect::default()).name, "Profile");
    let mut view = page();
    assert!(view.fail("Connection unavailable"));
    assert_eq!(view.node(Rect::default()).name, "Settings");
    assert_eq!(view.listing.chosen(), Some(Item::Run(Action::Themes)));
}

#[test]
fn page_geometry_stays_inside_short_and_narrow_viewports() {
    for chrome in [Chrome::Quiet, Chrome::Pipes] {
        let theme = Theme::narrowest().expect("theme").with_chrome(chrome);
        for width in [0, 1, 2, 8, 40, 84, 120, 160] {
            for height in [0, 1, 2, 3, 8, 24] {
                let mut view = page();
                view.search();
                let area = Rect::new(0, 0, width, height);
                view.draw(&theme, area, &mut Buffer::empty(area));
                for node in view
                    .node(area)
                    .children
                    .iter()
                    .filter(|node| !node.bounds.is_empty())
                {
                    assert!(
                        node.bounds.right() <= area.right(),
                        "{width}x{height}: {}",
                        node.key
                    );
                    assert!(
                        node.bounds.bottom() <= area.bottom(),
                        "{width}x{height}: {}",
                        node.key
                    );
                }
            }
        }
    }
}

#[test]
fn categories_are_peers_and_keep_independent_selection_across_reflow() {
    for chrome in [Chrome::Quiet, Chrome::Pipes] {
        let mut view = PageView::loading("Settings", Arc::new(|| {}));
        view.show(
            crate::overlay::page::Page::Settings
                .local()
                .expect("preferences"),
        );
        let theme = Theme::narrowest().expect("theme").with_chrome(chrome);
        let panel = view
            .listing
            .item_for(|does| {
                matches!(
                    does,
                    crate::overlay::picker::Does::Look(crate::overlay::picker::Look::Chrome(_))
                )
            })
            .expect("panel control");
        assert!(view.focus_named(&panel.key()));
        assert!(view.apply(Action::CharacterRight));
        let motion = view.listing.chosen().expect("motion control");
        assert_ne!(motion, panel);
        for (width, height) in [(160, 24), (24, 80), (2, 2), (0, 0), (120, 3), (160, 24)] {
            let screen = Rect::new(3, 4, width, height);
            view.draw(&theme, screen, &mut Buffer::empty(screen));
            let node = view.node(screen);
            for child in &node.children {
                if !child.bounds.is_empty() {
                    assert_eq!(child.bounds.intersection(screen), child.bounds);
                }
            }
            assert_eq!(view.listing.chosen(), Some(motion.clone()));
        }
        assert!(view.apply(Action::CharacterLeft));
        assert_eq!(view.listing.chosen(), Some(panel));
    }
}

#[test]
fn fixed_set_choices_expand_in_the_page_and_cancel_to_the_original_control() {
    use crate::overlay::picker::{Does, Look};

    let mut view = PageView::loading("Settings", Arc::new(|| {}));
    view.show(
        crate::overlay::page::Page::Settings
            .local()
            .expect("preferences"),
    );
    let Some(Item::Entry(index)) = view
        .listing
        .item_for(|does| matches!(does, Does::Look(Look::Chrome(_))))
    else {
        panic!("panel style entry")
    };
    view.expand(index, 1);
    let detail = view
        .listing
        .chosen_row()
        .and_then(|row| row.detail.as_deref())
        .expect("expanded choice retains scope and save/cancel guidance");
    assert!(detail.contains("For this client"));
    assert!(detail.contains("Enter saves"));
    assert!(detail.contains("Escape cancels"));
    assert!(matches!(
        view.inline_choice(),
        Some(Does::Look(Look::Chrome(Chrome::Pipes)))
    ));
    assert_eq!(
        view.node(Rect::new(0, 0, 84, 24)).role,
        crate::a11y::Role::Pane
    );
    assert!(view.collapse());
    assert_eq!(view.listing.chosen(), Some(Item::Entry(index)));
    assert!(view.inline_choice().is_none());
    assert!(!view.collapse());
}

#[test]
fn named_controls_reveal_their_category_without_intermediate_menus() {
    use crate::overlay::picker::{Does, Look};

    let mut view = PageView::loading("Settings", Arc::new(|| {}));
    view.show(
        crate::overlay::page::Page::Settings
            .local()
            .expect("preferences"),
    );
    let motion = view
        .listing
        .item_for(|does| matches!(does, Does::Look(Look::Animations(_))))
        .expect("motion");
    assert!(view.focus_named(&motion.key()));
    assert_eq!(view.listing.chosen(), Some(motion));
    let screen = Rect::new(0, 0, 120, 24);
    view.draw(
        &Theme::narrowest().expect("theme"),
        screen,
        &mut Buffer::empty(screen),
    );
    let node = view.node(screen);
    let selected = node
        .children
        .iter()
        .find(|node| node.key == "section:Accessibility")
        .expect("category");
    assert_eq!(selected.selected, Some(true));
    assert!(!node
        .children
        .iter()
        .any(|node| node.role == crate::a11y::Role::Dialog));
}

#[test]
fn dashboard_shows_related_facts_without_category_activation() {
    let mut view = PageView::loading("Connection status", Arc::new(|| {}));
    view.show(Contents {
        title: "Connection status".to_owned(),
        rows: vec![
            Row {
                heading: true,
                ..Row::note("Overview")
            },
            Row::note("Service connected"),
            Row {
                heading: true,
                ..Row::note("Needs attention")
            },
            Row {
                text: "Known peers".to_owned(),
                right: "0".to_owned(),
                detail: Some("No known peers; delivery may be unavailable".to_owned()),
                ..Row::default()
            },
            Row {
                heading: true,
                ..Row::note("Network")
            },
            Row {
                text: "Route".to_owned(),
                right: "Unavailable".to_owned(),
                ..Row::default()
            },
        ],
        choices: Vec::new(),
    });
    for chrome in [Chrome::Quiet, Chrome::Pipes] {
        let theme = Theme::narrowest().expect("theme").with_chrome(chrome);
        for (width, height) in [(160, 24), (40, 40), (2, 2), (0, 0), (160, 24)] {
            let area = Rect::new(2, 3, width, height);
            let mut buffer = Buffer::empty(area);
            view.draw(&theme, area, &mut buffer);
            let node = view.node(area);
            if width >= 40 {
                let text: String = buffer
                    .content()
                    .iter()
                    .map(ratatui::buffer::Cell::symbol)
                    .collect();
                for expected in ["Service connected", "Known peers", "Route", "Unavailable"] {
                    assert!(text.contains(expected), "missing {expected}: {text}");
                }
                assert!(
                    !text.contains("┬┬"),
                    "adjacent horizontal borders form spurious joints: {text}"
                );
                assert!(
                    !text.contains("┴┴"),
                    "adjacent horizontal borders form spurious joints: {text}"
                );
                assert!(!node
                    .children
                    .iter()
                    .any(|child| child.key.starts_with("page-category:")));
            }
            for child in &node.children {
                assert!(child.actions.is_empty(), "facts do not require activation");
                if !child.bounds.is_empty() {
                    assert_eq!(child.bounds.intersection(area), child.bounds);
                }
                for fact in &child.children {
                    assert!(fact.actions.is_empty(), "facts do not require activation");
                    if !fact.bounds.is_empty() {
                        assert_eq!(fact.bounds.intersection(area), fact.bounds);
                    }
                }
            }
        }
    }
}

#[test]
fn a_problem_explanation_is_readable_without_focusing_it() {
    let mut view = PageView::loading("Connection", Arc::new(|| {}));
    view.show(Contents {
        title: "Connection".to_owned(),
        rows: vec![
            Row { heading: true, ..Row::note("Now") },
            Row::note("Service connected"),
            Row { heading: true, ..Row::note("Needs attention") },
            Row {
                text: "Known peers".to_owned(),
                right: "Limited".to_owned(),
                detail: Some("No peers are reported. This service may be isolated; check internet connectivity.".to_owned()),
                ..Row::default()
            },
        ],
        choices: Vec::new(),
    });
    for chrome in [Chrome::Quiet, Chrome::Pipes] {
        let theme = Theme::narrowest().expect("theme").with_chrome(chrome);
        for (width, height) in [(120, 24), (40, 40), (1, 1), (120, 24)] {
            let area = Rect::new(3, 4, width, height);
            let mut buffer = Buffer::empty(area);
            view.draw(&theme, area, &mut buffer);
            if width >= 40 {
                let text: String = buffer
                    .content()
                    .iter()
                    .map(ratatui::buffer::Cell::symbol)
                    .collect();
                assert!(text.contains("connectivity."), "recovery is hidden: {text}");
                assert!(!text.contains("┬┬"), "spurious joints: {text}");
            }
        }
    }
}

#[test]
fn qr_image_is_complete_or_explicitly_needs_space_across_theme_and_resize() {
    use crate::tokens::{Depth, Glyphs};

    let modules = vec!["10".repeat(32) + "1"; 65];
    let image = rekindle_types::dto::friends::qr_text(&modules).expect("square matrix");
    for name in ["rekindle-dark", "rekindle-light"] {
        for chrome in [Chrome::Quiet, Chrome::Pipes] {
            let theme = Theme::load(name, Depth::TrueColour, Glyphs::UNICODE)
                .expect("theme")
                .with_chrome(chrome);
            let mut view = PageView::loading("Friend link as QR code", Arc::new(|| {}));
            view.show(Contents {
                title: "Friend link as QR code".to_owned(),
                rows: vec![Row {
                    raster: true,
                    text: image.clone(),
                    ..Row::default()
                }],
                choices: Vec::new(),
            });
            for (width, height) in [(120, 50), (40, 50), (120, 20), (1, 1), (0, 0), (120, 50)] {
                let area = Rect::new(2, 3, width, height);
                let mut buffer = Buffer::empty(area);
                view.draw(&theme, area, &mut buffer);
                let text: String = buffer
                    .content()
                    .iter()
                    .map(ratatui::buffer::Cell::symbol)
                    .collect();
                if width == 120 && height == 50 {
                    let node = view.node(area);
                    let bounds = node.children[0].children[0].bounds;
                    for (y, line) in image.lines().enumerate() {
                        for (x, character) in line.chars().enumerate() {
                            let cell = &buffer[(
                                bounds.x + u16::try_from(x).expect("column"),
                                bounds.y + u16::try_from(y).expect("row"),
                            )];
                            assert_eq!(cell.symbol(), character.to_string());
                            assert_eq!(cell.fg, theme.qr().fg.expect("foreground"));
                            assert_eq!(cell.bg, theme.qr().bg.expect("background"));
                        }
                    }
                } else {
                    assert!(!text.contains('█'), "never draw a partial symbol");
                    if width >= 40 {
                        assert!(text.contains("Enlarge"));
                    }
                }
            }
        }
    }
}
