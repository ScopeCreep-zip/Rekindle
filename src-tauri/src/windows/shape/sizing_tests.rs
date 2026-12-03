use super::{imposed, request, settled, Readback, Switched, WindowSizeState};

fn state(known: bool, maximized: bool, fullscreen: bool) -> WindowSizeState {
    WindowSizeState {
        known,
        maximized,
        fullscreen,
        tiled_wayland: false,
        detail: String::new(),
    }
}

/// Who chooses the size: maximized, fullscreen and an unread state impose
/// it; a floating or only edge-tiled window (COSMIC sets every `tiled_*`
/// state on floating toplevels, Linux skc39) is asked.
#[test]
fn only_maximized_fullscreen_or_an_unread_state_impose_the_size() {
    assert!(
        !imposed(&state(true, false, false)),
        "floating or edge-tiled"
    );
    assert!(imposed(&state(true, true, false)), "maximized");
    assert!(imposed(&state(true, false, true)), "fullscreen");
    assert!(imposed(&state(false, false, false)), "no controller");
}

#[test]
fn an_imposed_size_makes_no_request() {
    let asked = request(
        "buddy-list",
        true,
        (320.0, 650.0),
        || -> Result<(), String> {
            panic!("a maximized or fullscreen window is never asked for a size")
        },
    );
    assert_eq!(asked, Switched::Imposed);
}

#[test]
fn a_window_that_chooses_its_size_is_asked_for_the_pack_default() {
    let mut set = None;
    let asked = request(
        "buddy-list",
        false,
        (333.0, 555.0),
        || -> Result<(), String> {
            set = Some((333.0, 555.0));
            Ok(())
        },
    );
    assert_eq!(asked, Switched::Requested);
    assert_eq!(set, Some((333.0, 555.0)));
}

/// A failed request leaves the window at the size it held (the skin then
/// lays as that size asks: presentation_tests
/// `a_size_kept_by_a_failed_switch_lays_the_new_skin_reflowed`).
#[test]
fn a_failed_resize_is_kept_not_retried() {
    let mut calls = 0;
    let asked = request("buddy-list", false, (340.0, 650.0), || {
        calls += 1;
        Err("the window manager refused the size")
    });
    assert_eq!(asked, Switched::Kept);
    assert_eq!(calls, 1);
}

/// The allocation read back decides: a new size is `Sized`; the old one,
/// though another was asked for, `Kept`; a window already at the size
/// asked for is `Sized`. Within a pixel, as fractional scales round.
#[test]
fn the_read_back_allocation_decides_sized_or_kept() {
    let (before, asked) = ((368.0, 555.0), (470.0, 650.0));
    assert_eq!(settled(before, asked, asked, false), Readback::Sized);
    assert_eq!(
        settled(before, (420.0, 600.0), asked, false),
        Readback::Sized,
        "clamped is still new"
    );
    assert_eq!(settled(before, before, asked, false), Readback::Kept);
    // Linux skc40: COSMIC marks floating windows tiled, and GTK 3 keeps
    // their size; the warning names that cause.
    assert_eq!(settled(before, before, asked, true), Readback::KeptTiled);
    assert_eq!(settled(before, asked, asked, true), Readback::Sized);
    assert_eq!(
        settled(before, (368.4, 555.6), asked, false),
        Readback::Kept
    );
    assert_eq!(
        settled(asked, asked, asked, false),
        Readback::Sized,
        "already there"
    );
}
