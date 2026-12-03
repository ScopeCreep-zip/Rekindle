//! The served style of a worded tab clone's words (plan SK15,
//! [`super::skin_tree::NodeLabel::style`]).

use serde::{Deserialize, Serialize};

/// The style of a source tab's word, measured from its art (plan SK15,
/// [`super::skin_tree::NodeLabel::style`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LabelStyle {
    /// Font size, px.
    pub size_px: u16,
    /// CSS font weight.
    pub weight: u16,
    /// The word's colour, `#RRGGBB`.
    pub color: String,
    /// How the words sit in `text_box`, as the source word sits in its art.
    pub align: LabelAlign,
    /// `[x, y, width, height]` of the node's box, px from its top-left,
    /// that the words are laid in: from the source word's ink start across
    /// the node (start-aligned), or the node less its frame (centred). It
    /// is not filled; `NodeLabel::cover` hides the copied word.
    pub text_box: [u16; 4],
}

/// Where a word sits in its box ([`LabelStyle::align`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LabelAlign {
    Start,
    Centre,
}

/// The colours of a Host label's cover and its glyph or words in each state its node draws (item 12c,
/// [`super::skin_tree::NodeLabel::faces`]): measured by the Host from the
/// copied art's own state frames, so the cover and the glyph change with
/// the node as the art they replace did (Symbiosis's Videos plate goes
/// grey to orange on hover; its clapperboard stays white).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GlyphFaces {
    pub normal: GlyphFace,
    pub hover: GlyphFace,
    pub down: GlyphFace,
    pub disabled: GlyphFace,
    /// While the node's view is the shown one (a sticky tab's chosen look:
    /// its Selected art, else its Down art).
    pub selected: GlyphFace,
}

/// One state's cover and glyph colours ([`GlyphFaces`]), each `#RRGGBB`
/// and each a pixel of that state's art.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GlyphFace {
    /// The ground under the copied icon, one colour per row of the cover,
    /// top to bottom: the shell fills the cover's rows with them, so a
    /// plate graded top to bottom stays graded.
    pub ground: Vec<String>,
    /// The icon's ink: the glyph's fill.
    pub ink: String,
    /// The icon's second tone (its edge and shading): the glyph's detail.
    pub shade: String,
}
