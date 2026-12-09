use super::*;

/// The colours the walks once settled on read as black or white, not red
/// or green; the pack's own reds and greens read as their hue.
#[test]
fn near_black_and_near_white_reds_and_greens_do_not_read_as_their_hue() {
    for rgb in [[0x3f, 0, 0], [0xff, 0xe1, 0xd4]] {
        assert!(!reads_as(rgb, DANGER_HUE), "{rgb:?}");
    }
    assert!(!reads_as([0, 0x1a, 0], GREEN_HUE));
    for rgb in [[0xb0, 0, 0x19], [0x6c, 0, 0], [0xff, 0x59, 0x55]] {
        assert!(reads_as(rgb, DANGER_HUE), "{rgb:?}");
    }
    assert!(reads_as([0, 0x63, 0x1d], GREEN_HUE));
}

#[test]
fn a_walk_of_a_semantic_role_ends_at_the_band() {
    assert_eq!(bound("text.base", [0, 0, 0], true), HueBound::Free);
    assert_eq!(
        bound("danger.text", [0xb0, 0, 0x19], false),
        HueBound::To(LIGHTNESS.0 + EDGE)
    );
    assert_eq!(bound("danger.text", [0x3f, 0, 0], false), HueBound::Stuck);
}

#[test]
fn a_derived_colour_outside_its_band_is_clamped_into_it() {
    // Combat's dark-green text as a success fill, and a grey as danger.
    for (id, c) in [
        ("success.fill", [0x00, 0x2e, 0x00]),
        ("danger.text", [0x40, 0x40, 0x40]),
    ] {
        let clamped = clamp(id, c);
        assert!(holds(id, clamped), "{id} {c:?} -> {clamped:?}");
    }
    assert_eq!(
        clamp("success.fill", [0x1f, 0x7a, 0x00]),
        [0x1f, 0x7a, 0x00]
    );
    assert_eq!(clamp("text.base", [0, 0, 0]), [0, 0, 0]);
}
