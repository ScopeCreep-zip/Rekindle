use std::collections::BTreeMap;

use rekindle_types::dto::skin::{SkinWindow, WindowSizeHints};

use super::{axis, max_size, MAIN_CEILING};

#[test]
fn the_ceiling_is_raised_to_the_minimum_and_default_and_lowered_to_the_pack_maximum() {
    // Symbiosis: minimum 368 under the 400 ceiling.
    assert_eq!(axis(368, Some(400), None, None), Some(400));
    // Total Chaos: minimum 470 over the ceiling, so the window is fixed.
    assert_eq!(axis(470, Some(400), None, None), Some(470));
    // A pack default above the ceiling raises it.
    assert_eq!(axis(300, Some(400), Some(440), None), Some(440));
    // The pack's own maximum lowers it, never below the minimum.
    assert_eq!(axis(300, Some(400), Some(440), Some(430)), Some(430));
    assert_eq!(axis(500, None, None, Some(450)), Some(500));
    // No ceiling and no pack maximum: unlimited.
    assert_eq!(axis(380, None, None, None), None);
}

#[test]
fn only_the_buddy_list_has_rekindles_ceiling() {
    let hints = WindowSizeHints::default();
    assert_eq!(
        max_size(SkinWindow::Main, (368, 650), &hints),
        (Some(MAIN_CEILING.0), Some(MAIN_CEILING.1))
    );
    assert_eq!(max_size(SkinWindow::Chat, (384, 400), &hints), (None, None));
}

#[test]
fn a_fixed_chat_mount_below_the_floor_has_no_authored_minimum() {
    use rekindle_types::dto::skin::WindowLayout;

    let layout: WindowLayout = serde_json::from_value(serde_json::json!({
        "outsets": { "top": 0, "right": 0, "bottom": 0, "left": 0 },
        "content": { "top": 0, "right": 0, "bottom": 0, "left": 0 },
        "minWidth": 300,
        "minHeight": 200,
        "tiles": [],
        "tree": {
            "outsets": { "top": 0, "right": 0, "bottom": 0, "left": 0 },
            "root": [{
                "id": "ChatArea",
                "role": { "kind": "slot", "key": "chatArea" },
                "x": { "kind": "stretch", "start": 0, "end": 0 },
                "y": { "kind": "fixed", "at": { "kind": "start", "offset": 0 }, "size": 99 }
            }]
        }
    }))
    .unwrap();
    assert_eq!(super::authored_minimum(SkinWindow::Chat, &layout), None);
    assert!(!super::authored_extent(
        SkinWindow::Chat,
        &layout,
        super::MAX_WINDOW_WIDTH,
        super::MAX_WINDOW_HEIGHT,
    ));
}

/// ADR 0024: above the served maximum the skin lays reflowed, as below its
/// minimum. Symbiosis's buddy list is served 368 x 555 at least and, under
/// Rekindle's 400 x 900 ceiling, 400 x 900 at most (the Linux x11 run that
/// laid it authored at 460 x 555).
#[test]
fn above_the_served_maximum_is_not_authored() {
    let pack = crate::builtin::PACKS
        .iter()
        .find(|p| p.id == "symbiosis")
        .unwrap();
    let checked = crate::validate::run(pack.bytes).unwrap();
    let package = crate::package::read(&checked.bytes).unwrap();
    let m = crate::manifest::served(&package).unwrap();
    let main = &m.windows[&SkinWindow::Main];
    let min = super::authored_minimum(SkinWindow::Main, main).unwrap();
    assert_eq!(min, (368, 555));
    assert_eq!(
        super::max_window(SkinWindow::Main, main),
        Some((Some(400), Some(900)))
    );
    let fits = |w, h| super::authored_extent(SkinWindow::Main, main, w, h);
    assert!(fits(368, 555));
    assert!(fits(400, 900));
    assert!(!fits(401, 555), "wider than the maximum");
    assert!(!fits(460, 555), "the x11 run's window");
    assert!(!fits(368, 901), "taller than the maximum");
    assert!(!fits(367, 555), "narrower than the minimum");
}

/// Each built-in window's served minimum against the window's own floor
/// (`window_floor`): squeezed to the floor, a window lays reflowed only
/// where the served minimum is above the floor on some axis. The e2e specs
/// that squeeze to the floor (pack-titles, reflow-fit, skin-alert-strip)
/// assert the layout the size asks for, so a pack listed here is checked
/// authored at the floor: Onyx's chat, whose authored minimum (396 x 282)
/// is the chat floor on both axes.
#[test]
fn squeezed_to_the_window_floor_every_builtin_lays_reflowed_but_onyxs_chat() {
    let mut authored_at_floor = Vec::new();
    for pack in crate::builtin::PACKS {
        let checked = crate::validate::run(pack.bytes).unwrap();
        let package = crate::package::read(&checked.bytes).unwrap();
        let m = crate::manifest::served(&package).unwrap();
        for (&window, layout) in &m.windows {
            let min = super::authored_minimum(window, layout).unwrap();
            let floor = super::window_floor(window);
            if floor.0 >= min.0 && floor.1 >= min.1 {
                authored_at_floor.push(format!("{} {window:?} {}x{}", pack.id, min.0, min.1));
            }
        }
    }
    assert_eq!(authored_at_floor, ["onyx Chat 396x282"]);
}

/// Linux skc48t T3/T28: at its served 407 x 301 a Symbiosis chat's area
/// held 100 px, which left the transcript 72 px under a direct chat's
/// status row and 24 px under a group's header and lobby bar. At the
/// smallest size each built-in chat window takes and lays authored (its
/// served minimum, raised to the window's floor), the chat area holds the
/// conversation's rows and the transcript's reserved height.
#[test]
fn every_builtin_chat_area_holds_the_transcript_minimum_at_its_smallest_authored_size() {
    let mut short = Vec::new();
    for pack in crate::builtin::PACKS {
        let checked = crate::validate::run(pack.bytes).unwrap();
        let package = crate::package::read(&checked.bytes).unwrap();
        let m = crate::manifest::served(&package).unwrap();
        let Some(layout) = m.windows.get(&SkinWindow::Chat) else {
            continue;
        };
        let min = super::authored_minimum(SkinWindow::Chat, layout).unwrap();
        let floor = super::window_floor(SkinWindow::Chat);
        for (w, h) in [min, (min.0.max(floor.0), min.1.max(floor.1))] {
            let (_, area) = super::aperture(SkinWindow::Chat, layout, w, h);
            let transcript = area - i64::from(super::CONVERSATION_CHROME);
            if transcript < i64::from(super::TRANSCRIPT_MINIMUM) {
                short.push(format!("{} at {w}x{h}: transcript {transcript}", pack.id));
            }
        }
    }
    assert_eq!(short, Vec::<String>::new());
}

/// Linux dom48b: Onyx's group chat reflowed at 316 x 280 scrolled as a
/// page: its title and menus (27 px), header (60 px, wrapped at 278 px),
/// lobby bar (33 px), the transcript's floor and the composer (50 px) and
/// the body's insets (8 px grip zone and 4 px padding each side) exceeded
/// its 264 px body. ADR 0024 lays a window reflowed between its served
/// minimum and its own floor, never below the floor: the chat window's
/// floor (396 x 282, its real value, so no compaction is needed) holds
/// every row of a reflowed conversation, the header counted wrapped at a
/// narrower width than the floor's, with no outer scroll.
#[test]
fn a_reflowed_conversation_fits_the_chat_windows_floor() {
    const TITLE_AND_MENUS: u16 = 27;
    const HEADER_WRAPPED: u16 = 60;
    const LOBBY: u16 = 33;
    const COMPOSER: u16 = 50;
    const BODY_INSETS: u16 = 2 * (8 + 4);
    let rows = TITLE_AND_MENUS
        + HEADER_WRAPPED
        + LOBBY
        + super::TRANSCRIPT_MINIMUM
        + COMPOSER
        + BODY_INSETS;
    assert!(
        rows <= super::window_floor(SkinWindow::Chat).1,
        "{rows} px of rows"
    );
}

/// The lead (ADR 0024): a window's floor never forces a built-in pack off
/// its authored layout. Linux laid Symbiosis's chat authored at 407 x 301,
/// and a 400 px tall chat floor raised it to 400. For every window kind the
/// floor is, on each axis, the smallest of the built-ins' authored minima:
/// at or below every one, with no pack excepted, and above the kind's
/// content minimum.
#[test]
fn every_window_floor_is_the_smallest_builtin_authored_minimum() {
    let mut smallest: BTreeMap<SkinWindow, (u16, u16)> = BTreeMap::new();
    let mut table = Vec::new();
    for pack in crate::builtin::PACKS {
        let checked = crate::validate::run(pack.bytes).unwrap();
        let package = crate::package::read(&checked.bytes).unwrap();
        let m = crate::manifest::served(&package).unwrap();
        for (&window, layout) in &m.windows {
            let min = super::authored_minimum(window, layout).unwrap();
            table.push(format!("{} {window:?} {}x{}", pack.id, min.0, min.1));
            let s = smallest.entry(window).or_insert(min);
            *s = (s.0.min(min.0), s.1.min(min.1));
        }
    }
    for (window, s) in smallest {
        let floor = super::window_floor(window);
        assert_eq!(floor, s, "{window:?} floor; authored minima: {table:?}");
        let content = super::content_minimum(window);
        assert!(floor.0 >= content.0 && floor.1 >= content.1, "{window:?}");
    }
}
