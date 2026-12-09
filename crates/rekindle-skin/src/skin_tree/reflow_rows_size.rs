//! The compact layout's sizes (`skin-reflow.css`), CSS px, from which
//! [`super`] budgets the reflowed flow. The stylesheet states each in px,
//! never rem: the app's root font is 12 px (`global.css`), so a rem there
//! is 12 px and would lay every such box at three quarters of its budget.

/// A control's smallest box (`min-block-size: 24px`, WCAG 2.5.8).
pub const TARGET: i32 = 24;
/// A bordered Text control's border, each side.
pub const BORDER: i32 = 1;
/// Gap between items in a row and between rows (`gap: 4px`).
pub const GAP: i32 = 4;
/// A section's padding, each side (`padding: 4px`).
pub const SECTION_PAD: i32 = 4;
/// The body's padding, each side (room for a focus ring).
pub const BODY_PAD: i32 = 4;
/// The frame's border zone with grips (`--reflow-grip-zone`), else
/// its 1 px border.
pub const GRIP_ZONE: i32 = 8;
/// A label's inline padding, each side (`padding-inline: 4px`).
pub const LABEL_PAD: i32 = 4;
/// The advance of one character of an 11 px label, rounded up for the
/// widest face the shell may draw it in (DejaVu Sans where the skin's
/// Segoe UI and Tahoma are absent).
pub const ADVANCE_TENTHS: i32 = 66;
/// The content section's floor (`min-block-size: 96px`).
pub const CONTENT_MIN: i32 = 96;
/// A view's list (`.skin-tree-view-content`, `min-block-size: 160px`).
pub const VIEW_MIN: i32 = 160;
/// A drag strip's basis (`flex: 1 1 64px`).
pub const DRAG_BASIS: i32 = 64;
/// The composer field (`flex: 1 1 160px`, `min-block-size: 50px`): its
/// block size is the textarea's two rows (2 x 18 px lines, 6 px padding and
/// a 1 px border each side), the height it lays at.
pub const EDIT: (i32, i32) = (160, 50);
/// A compact composer still holds one text line and the native 34 px buttons.
pub const TIGHT_EDIT: i32 = 34;
/// The tight caption band retains its targets with less vertical padding.
pub const TIGHT_TITLE_PAD: i32 = 2;
/// Difference between the authored 380 px and the tight 352 px conversation.
pub const TIGHT_CONVERSATION_REDUCTION: i32 = 28;
