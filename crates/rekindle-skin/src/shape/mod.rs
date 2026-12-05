//! Shaped windows (plan SK0 S1): each window kind's frame layout as the
//! skin lays it, a mask per tile derived from its image (its opaque bits and
//! its faint pixels), and the window's opaque region, decided from the
//! composited alpha of every layer, as device-pixel rectangles.
//!
//! Xfire cut its windows with 1-bit Win32 regions built from rectangles
//! (`Xfire.exe` imports `SetWindowRgn`/`CreateRectRgn`/`CombineRgn`, not
//! `UpdateLayeredWindow`; the frame GIFs carry a transparent index), so a
//! pixel is in or out, never half (research `scratchpad/shaped/research.md`
//! §1). [`silhouette`] composes the tiles at a window size the way the
//! pack lays them (middles repeat at their source size, never stretch) and
//! merges equal scanlines into rectangles; [`check`] is the helper's
//! refusal of a layout that would let another app show through the
//! content rectangle (threat model, UI redressing) or cost too much to
//! shape.

mod build;
pub(crate) mod chat_strip;
mod check;
mod composite;
pub mod css;
mod mask;
mod nodes;
pub(crate) mod paint;
mod presentation;
mod silhouette;
mod sizing;
pub mod title;

#[cfg(test)]
mod ad_tests;
#[cfg(test)]
mod composite_tests;
#[cfg(test)]
mod nodes_tests;
#[cfg(test)]
mod tests;

pub(crate) use build::u16_of;
pub use build::{from_nine, tile, tile_path};
pub use check::{check, MAX_RECTS, MAX_WINDOW_HEIGHT, MAX_WINDOW_WIDTH};
pub use css::{frame_css, frame_parts, layered, min_window, TreeSheet, MAX_FRAME_TILES};
pub use mask::{of_layout, Faint, Mask, ALPHA_OPAQUE};
pub use nodes::outline_nodes;
pub use presentation::input_targets;
pub use silhouette::{check_masks, content_area, silhouette, Area, Rect, SCALE_ONE};
pub use sizing::{
    authored_extent, authored_minimum, content_minimum, max_size, max_window, CONVERSATION_CHROME,
    MAIN_CEILING, TRANSCRIPT_MINIMUM,
};

/// A layout that does not compose (a mask that does not decode, or a
/// silhouette past [`MAX_RECTS`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShapeError {
    /// Tile `tile` has no mask, or one that is not its size; or the masks
    /// are not one per tile and one per outline node ([`outline_nodes`]).
    Mask { tile: usize },
    /// More rectangles than [`MAX_RECTS`].
    TooManyRects { count: usize },
}
