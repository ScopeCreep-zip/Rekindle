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
/// assert the layout the size asks for, so a pack listed here is checked
/// authored at the floor: Onyx's chat (396 x 280) in the chat floor
/// (396 x 323, raised to Symbiosis's reflowed flow) and XGlow's buddy list
/// (287 x 379) in the buddy list's (287 x 472, raised to Total Chaos's).
#[test]
fn squeezed_to_the_window_floor_every_builtin_lays_reflowed_but_two() {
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
    assert_eq!(
        authored_at_floor,
        ["onyx Chat 396x280", "xglow Main 287x379"]
    );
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
    let mut over_declared = Vec::new();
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
            if min.1 > declared.1 {
                over_declared.push(format!("{} {window:?} {} > {}", pack.id, min.1, declared.1));
            }
            if min.0 > width || min.1 > height {
                raised.push(format!(
                    "{} {window:?} authored {}x{}, declared {}x{}, content fits at {width}x{height}",
                    pack.id, min.0, min.1, declared.0, declared.1
                ));
            }
        }
    }
    assert_eq!(raised, Vec::<String>::new());
    // Each built-in window authored taller than its pack declares, by name
    // and reason, so a new one or a vanished one fails here:
    // - Symbiosis's chat: its 89 px chat area at its declared 290 px can't
    //   hold the row plus the transcript (28 + 64), so it is served 293;
    // - Simple X's buddy list: its 86 px views area at its declared 260 px
    //   can't hold the friends search, group heading and row (96), so it
    //   is served 270.
    // Community windows are Host-sized (no pack declares one: they borrow
    // the chat frame and hold the community's 500 px content).
    let over_declared: Vec<String> = over_declared
        .into_iter()
        .filter(|o| !o.contains("Community"))
        .collect();
    assert_eq!(
        over_declared,
        ["symbiosis Chat 293 > 290", "simple-x Main 270 > 260"]
    );
}
