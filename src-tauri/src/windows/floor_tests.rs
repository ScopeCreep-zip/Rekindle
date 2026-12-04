use super::clamped;
use crate::window_labels::WindowKind;

/// Linux skc48t T38: WebDriver asked the buddy list for 220 x 320 and X11
/// laid 233 x 320, under its minimum (now 287 x 472, `window_floor`).
#[test]
fn a_buddy_list_resized_below_its_minimum_takes_the_minimum() {
    let floor = super::super::size(WindowKind::BuddyList).min;
    assert_eq!(floor, (287, 472));
    assert_eq!(clamped(floor, (233.0, 320.0)), Some((287.0, 472.0)));
    assert_eq!(clamped(floor, (220.0, 200.0)), Some((287.0, 472.0)));
}

#[test]
fn only_the_short_axis_is_raised() {
    let floor = super::super::size(WindowKind::Chat).min;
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
