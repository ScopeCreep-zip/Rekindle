//! Host-served flow order and artwork for a framed window's compact layout.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use super::skin::RegionState;
use super::skin_tree::{NodePiece, NodePieces};

/// The visual and keyboard order of the window's flow sections.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReflowSection {
    Title,
    Tabs,
    Content,
    Composer,
    Actions,
    Frame,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReflowArt {
    /// Each piece's image is a canonical resource href, with source dimensions.
    pub normal: NodePieces,
    pub states: BTreeMap<RegionState, NodePieces>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refused: Option<NodePieces>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReflowNode {
    /// Identity in `SkinShell.root`, which owns role, triggers and visibility.
    pub id: String,
    pub section: ReflowSection,
    /// Host words for the flow control, when it has a static label.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub art: Option<ReflowArt>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SkinReflow {
    /// Semantic order. Within each section, ties follow validated tree order.
    pub nodes: Vec<ReflowNode>,
    /// Repeatable horizontal frame tiles in pack paint order, at source size.
    pub strips: Vec<NodePiece>,
}

impl SkinReflow {
    /// Every canonical image the reflowed window may draw.
    pub fn images(&self) -> impl Iterator<Item = &String> {
        self.strips.iter().map(|piece| &piece.image).chain(
            self.nodes
                .iter()
                .filter_map(|node| node.art.as_ref())
                .flat_map(|art| {
                    art.normal
                        .values()
                        .chain(art.states.values().flat_map(BTreeMap::values))
                        .chain(art.refused.iter().flat_map(BTreeMap::values))
                        .map(|piece| &piece.image)
                }),
        )
    }
}
