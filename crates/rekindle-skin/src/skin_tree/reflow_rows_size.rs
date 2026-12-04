//! The compact layout's sizes (`skin-reflow.css`), CSS px, from which
//! [`super`] budgets the reflowed flow.

/// A control's smallest box (`min-block-size: 24px`, WCAG 2.5.8).
pub const TARGET: i32 = 24;
/// A bordered Text control's border, each side.
pub const BORDER: i32 = 1;
/// Gap between items in a row and between rows (`gap: 0.25rem`).
pub const GAP: i32 = 4;
/// A section's padding, each side (`padding: 0.25rem`).
pub const SECTION_PAD: i32 = 4;
/// The body's padding, each side (room for a focus ring).
pub const BODY_PAD: i32 = 4;
/// The frame's border zone with grips (`--reflow-grip-zone`), else
/// its 1 px border.
pub const GRIP_ZONE: i32 = 8;
/// A label's inline padding, each side (`padding-inline: 0.25rem`).
pub const LABEL_PAD: i32 = 4;
/// The advance of one character of an 11 px label, rounded up for the
/// widest face the shell may draw it in (DejaVu Sans where the skin's
/// Segoe UI and Tahoma are absent).
pub const ADVANCE_TENTHS: i32 = 66;
/// The content section's floor (`min-block-size: 6rem`).
pub const CONTENT_MIN: i32 = 96;
/// A view's list (`.skin-tree-view-content`, `min-block-size: 10rem`).
pub const VIEW_MIN: i32 = 160;
/// A drag strip's basis (`flex: 1 1 4rem`).
pub const DRAG_BASIS: i32 = 64;
/// The composer field (`flex: 1 1 10rem`, `min-block-size: 3rem`).
pub const EDIT: (i32, i32) = (160, 48);
/// A conversation's rows in its chat area: the group header (its
/// padding and a line of bordered 26 px buttons, two lines wrapped),
/// the lobby bar (its padding, its button and its top border), and the
/// transcript's 4rem. Linux crit49: Symbiosis's reflowed group chat at
/// 407 x 301 had a 307 px body (title 34, chat area 141, composer 60,
/// actions 64, padding 8).
pub const HEADER_LINE: i32 = 34;
pub const HEADER_WRAPPED: i32 = 64;
pub const LOBBY: i32 = 35;
pub const TRANSCRIPT: i32 = 64;
/// The narrowest chat area the group header keeps on one line (Linux
/// crit49: one line in Symbiosis's reflowed 375 px; dom48b: wrapped
/// in Onyx's 278 px).
pub const HEADER_ONE_LINE: i32 = 360;
