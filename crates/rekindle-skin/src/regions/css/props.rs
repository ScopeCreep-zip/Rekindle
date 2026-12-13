//! The custom-property names the region rules read and [`super::skin_css`]
//! sets: one name per slot, state, still, size, length, backing, slice and
//! status icon, so the generated app sheet and every skin sheet agree.

use rekindle_types::dto::skin::RegionState;

/// The custom property holding a sized slot's `side` (`width` or
/// `height`): its image's, set by [`super::skin_css`].
#[must_use]
pub fn size_property(slot: &str, side: &str) -> String {
    format!("{}-{side}", property(slot, None))
}

/// The scrollbar button slots and the side along their scroll axis.
const BUTTON_LENGTH: [(&str, &str); 4] = [
    ("scrollbar.button-up", "height"),
    ("scrollbar.button-down", "height"),
    ("scrollbar.button-left", "width"),
    ("scrollbar.button-right", "width"),
];

/// The side along the scroll axis of the button `slot`, if it is one.
pub(in crate::regions) fn button_side(slot: &str) -> Option<&'static str> {
    BUTTON_LENGTH
        .iter()
        .find(|(id, _)| *id == slot)
        .map(|(_, side)| *side)
}

/// The custom property holding a scrollbar button's length.
#[must_use]
pub fn length_property(slot: &str) -> String {
    format!("{}-length", property(slot, None))
}

/// The custom property holding a text slot's backing colour.
#[must_use]
pub fn backing_property(slot: &str) -> String {
    format!("{}-backing", property(slot, None))
}

/// The custom property holding a text slot's nine-slice width on `side`
/// (`top`, `right`, `bottom` or `left`).
#[must_use]
pub fn slice_property(slot: &str, side: &str) -> String {
    format!("{}-slice-{side}", property(slot, None))
}

/// The sides of a nine-slice, in CSS order.
pub(super) const SIDES: [&str; 4] = ["top", "right", "bottom", "left"];

/// The custom property holding the still of `slot`'s (or its `state`'s)
/// image: set by [`super::skin_css`] only when that image is an animated GIF.
#[must_use]
pub fn still_property(slot: &str, state: Option<RegionState>) -> String {
    format!("{}--still", property(slot, state))
}

/// The custom property of `slot`, or of its `state` image.
#[must_use]
pub fn property(slot: &str, state: Option<RegionState>) -> String {
    let slug = slot.replace('.', "-");
    match state {
        None => format!("--skin-region-{slug}"),
        Some(s) => format!("--skin-region-{slug}--{}", s.key().to_ascii_lowercase()),
    }
}

/// The custom property a status icon's image is served under
/// (`status.online` → `--skin-icon-status-online`); `<property>-paint` is
/// `transparent` beside it, so StatusDot's shape stops painting its token
/// colour and shows the icon it clips (`src/styles/theme/00-rules.css`).
#[must_use]
pub fn icon_property(id: &str) -> String {
    format!("--skin-icon-{}", id.replace('.', "-"))
}
