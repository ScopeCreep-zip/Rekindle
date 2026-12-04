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
                "y": { "kind": "fixed", "at": { "kind": "start", "offset": 0 }, "size": 91 }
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
/// assert the layout the size asks for. Each floor takes each axis from
/// the smallest built-in on that axis, and no built-in is the smallest on
/// both, so every built-in lays reflowed at its window's floor.
#[test]
fn squeezed_to_the_window_floor_every_builtin_lays_reflowed() {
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
    assert_eq!(authored_at_floor, Vec::<String>::new());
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
/// floor (396 x 260, its real value, so no compaction is needed) holds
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

/// The lead (ADR 0024, Linux crit49): a pack is laid as authored at its own
/// size, so no Host minimum raises a built-in above what the pack declares
/// (its frame minimum and default size), except by what the Host's content
/// needs inside the pack's own aperture. A conversation needs one row above
/// its transcript (the shell's 28 px `--chrome-height`: a direct chat's
/// status row, a group's header holding its lobby's idle action) and the
/// transcript's reserve; 7261dd626 asked a group's header and lobby bar
/// stacked (76 px), which raised Symbiosis's chat from its 301 px to 341 px
/// and laid it reflowed where crit48 drew the pack frame. Every window
/// still opens at its served minimum at least (`allocation_goldens`,
/// `preferred_w >= served`).
#[test]
fn no_host_minimum_raises_a_builtin_above_its_declared_size_beyond_its_content() {
    const CONVERSATION_ROW: i64 = 28;
    let mut raised = Vec::new();
    for pack in crate::builtin::PACKS {
        let checked = crate::validate::run(pack.bytes).unwrap();
        let package = crate::package::read(&checked.bytes).unwrap();
        let m = crate::manifest::served(&package).unwrap();
        for (&window, layout) in &m.windows {
            let min = super::authored_minimum(window, layout).unwrap();
            let design = super::min_window(layout).unwrap();
            let hints = layout.size_hints;
            let declared = (
                design.0.max(hints.default_width.unwrap_or(0)),
                design.1.max(hints.default_height.unwrap_or(0)),
            );
            let content = super::content_minimum(window);
            let need_h = match window {
                SkinWindow::Chat => CONVERSATION_ROW + i64::from(super::TRANSCRIPT_MINIMUM),
                _ => i64::from(content.1),
            };
            let width = (declared.0..=u16::try_from(super::MAX_WINDOW_WIDTH).unwrap())
                .find(|&w| super::aperture(window, layout, w, declared.1).0 >= i64::from(content.0))
                .unwrap();
            let height = (declared.1..=u16::try_from(super::MAX_WINDOW_HEIGHT).unwrap())
                .find(|&h| super::aperture(window, layout, width, h).1 >= need_h)
                .unwrap();
            if min.0 > width || min.1 > height {
                raised.push(format!(
                    "{} {window:?} authored {}x{}, declared {}x{}, content fits at {width}x{height}",
                    pack.id, min.0, min.1, declared.0, declared.1
                ));
            }
        }
    }
    assert_eq!(raised, Vec::<String>::new());
}
