use rekindle_types::dto::skin::SkinWindow;
use rekindle_types::dto::skin_library::SkinFrames;

use super::clamped;
use crate::window_labels::WindowKind;

/// Built-in `id`'s frames as the desktop decodes them, its window floors
/// included, and its served window shells.
fn served(
    id: &str,
) -> (
    super::super::shape::SkinFrameMap,
    Vec<rekindle_types::dto::skin_tree::SkinShell>,
) {
    let (index, pack) = rekindle_skin::builtin::find(id).unwrap();
    let address = rekindle_skin::builtin::address(index);
    let frames = super::super::shape::decode(SkinFrames {
        id: id.to_owned(),
        tokens_href: rekindle_skin::serve::tokens_href(address),
        windows: rekindle_skin::serve::frames(pack.bytes, address).unwrap(),
    })
    .unwrap();
    let shells = rekindle_skin::serve::stylesheet(pack.bytes, address)
        .unwrap()
        .shells
        .into_iter()
        .filter(|s| s.popup.is_none())
        .collect();
    (frames, shells)
}

/// Linux skc48t T38: WebDriver asked the buddy list for 220 x 320 and X11
/// laid 233 x 320, under its minimum. The window is held to its skin's
/// served floor (Total Chaos's, whose reflow is usable below its authored
/// minimum), never a constant.
#[test]
fn a_buddy_list_resized_below_its_minimum_takes_its_skins_floor() {
    let (frames, _) = served("builtin:total-chaos");
    let (_, _, floor) = frames[&SkinWindow::Main];
    let want = (f64::from(floor.0), f64::from(floor.1));
    assert_eq!(clamped(floor, (233.0, 320.0)), Some(want));
    assert_eq!(clamped(floor, (220.0, 200.0)), Some(want));
}

/// The lead (PR 54 item 2): XGlow's buddy list lays authored at its own
/// minimum, and a per-kind floor above it kept the window from being sized
/// down to it. Over every built-in, the floor the desktop holds a framed
/// window to is the one its shell serves (the size the squeeze specs
/// size a window to), at most the pack's authored minimum, and its
/// authored minimum is never clamped up.
#[test]
fn every_builtin_window_is_held_to_its_skins_served_floor() {
    for pack in rekindle_skin::builtin::PACKS {
        let id = format!("builtin:{}", pack.id);
        let (frames, shells) = served(&id);
        for shell in shells {
            let (_, _, floor) = frames[&shell.window];
            assert_eq!(floor, (shell.floor_width, shell.floor_height), "{id}");
            assert!(
                floor.0 <= shell.min_width && floor.1 <= shell.min_height,
                "{id}"
            );
            let authored = (f64::from(shell.min_width), f64::from(shell.min_height));
            assert_eq!(clamped(floor, authored), None, "{id} {:?}", shell.window);
        }
    }
}

/// Before a skin is staged, a framed window's minimum is the Host's
/// content minimum, which no skin's floor goes below.
#[test]
fn a_framed_window_before_its_skin_keeps_the_content_minimum() {
    for (kind, frame) in [
        (WindowKind::BuddyList, SkinWindow::Main),
        (WindowKind::Chat, SkinWindow::Chat),
        (WindowKind::Community, SkinWindow::Community),
    ] {
        assert_eq!(
            super::super::size(kind).min,
            rekindle_skin::shape::content_minimum(frame)
        );
    }
}

#[test]
fn only_the_short_axis_is_raised() {
    let (frames, _) = served("builtin:symbiosis");
    let (_, _, floor) = frames[&SkinWindow::Chat];
    assert_eq!(
        clamped(floor, (500.0, 201.0)),
        Some((500.0, f64::from(floor.1)))
    );
    assert_eq!(
        clamped(floor, (300.0, 700.0)),
        Some((f64::from(floor.0), 700.0))
    );
}

#[test]
fn a_window_at_or_above_its_minimum_is_left_alone() {
    for kind in WindowKind::ALL {
        let floor = super::super::size(kind).min;
        let at = (f64::from(floor.0), f64::from(floor.1));
        assert_eq!(clamped(floor, at), None, "{kind:?} at its minimum");
        assert_eq!(
            clamped(floor, (at.0 + 40.0, at.1 + 40.0)),
            None,
            "{kind:?} above it"
        );
        // Fractional scales round a logical extent to within half a pixel.
        assert_eq!(
            clamped(floor, (at.0 - 0.4, at.1 - 0.4)),
            None,
            "{kind:?} rounded"
        );
    }
}

#[test]
fn a_minimized_window_is_not_a_size_to_correct() {
    let floor = super::super::size(WindowKind::Community).min;
    assert_eq!(clamped(floor, (0.0, 0.0)), None);
}
