//! Import split Send states from a fixed backing plate.

use super::{natural_of, ImportError, Node, Pieces, Walk};
use rekindle_image::RgbaImage;
use rekindle_types::dto::skin_tree::{Anchor, NodeRole, NodeSpan, PieceSlot, SkinNode, SlotKey};

impl Walk<'_> {
    /// Some Send buttons only paint on hover, press and disable. Their
    /// normal pixels are baked into a fixed parent plate. Extract the
    /// opaque normal face for reflow. The plate stays under the button so
    /// authored hover and press images still composite as declared.
    pub(super) fn split_send_plate(
        &mut self,
        tile: &Node,
        pieces: &Pieces,
        children: &mut [SkinNode],
    ) -> Result<(), ImportError> {
        let [(PieceSlot::Middle, plate)] = pieces.as_slice() else {
            return Ok(());
        };
        for (child, source) in children.iter_mut().zip(tile.children_named("Tile")) {
            if child.role != NodeRole::Slot(SlotKey::ChatSend) || child.art.is_some() {
                continue;
            }
            let rect = |span: &NodeSpan| match span {
                NodeSpan::Fixed {
                    at: Anchor::Start(offset),
                    size,
                } => Some((u32::try_from(*offset).ok()?, u32::from(*size))),
                _ => None,
            };
            let (Some((x, w)), Some((y, h))) = (rect(&child.x), rect(&child.y)) else {
                continue;
            };
            let hover = self.pieces(source, "Hover")?;
            if natural_of(&hover) != Some((w, h)) || x + w > plate.width() || y + h > plate.height()
            {
                continue;
            }
            let normal = RgbaImage::from_fn(w, h, |dx, dy| *plate.get_pixel(x + dx, y + dy));
            if normal.pixels().any(|pixel| pixel[3] != u8::MAX) {
                continue;
            }
            child.art = self.art(&child.id, source, &vec![(PieceSlot::Middle, normal)])?;
        }
        Ok(())
    }
}
