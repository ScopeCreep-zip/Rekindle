use super::{request, Switched};

#[test]
fn an_imposed_size_makes_no_request() {
    let asked = request(
        "buddy-list",
        false,
        (320.0, 650.0),
        || -> Result<(), String> {
            panic!("a tiled, maximized or fullscreen window is never asked for a size")
        },
    );
    assert_eq!(asked, Switched::Imposed);
}

#[test]
fn a_floating_window_is_asked_for_the_pack_default() {
    let mut set = None;
    let asked = request(
        "buddy-list",
        true,
        (333.0, 555.0),
        || -> Result<(), String> {
            set = Some((333.0, 555.0));
            Ok(())
        },
    );
    assert_eq!(asked, Switched::Sized);
    assert_eq!(set, Some((333.0, 555.0)));
}

/// A failed request leaves the window at the size it held (the skin then
/// lays as that size asks: presentation_tests
/// `a_size_kept_by_a_failed_switch_lays_the_new_skin_reflowed`).
#[test]
fn a_failed_resize_is_kept_not_retried() {
    let mut calls = 0;
    let asked = request("buddy-list", true, (340.0, 650.0), || {
        calls += 1;
        Err("the window manager refused the size")
    });
    assert_eq!(asked, Switched::Kept);
    assert_eq!(calls, 1);
}
