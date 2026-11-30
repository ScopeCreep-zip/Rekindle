//! Host-served flow order and artwork for a framed window's compact layout.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use super::skin::RegionState;
use super::skin_tree::NodePiece;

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
    pub normal: NodePiece,
    pub states: BTreeMap<RegionState, NodePiece>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refused: Option<NodePiece>,
}

/// What a node contributes to the compact layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReflowShow {
    Text,
    Icon,
    Mount,
    Group,
    None,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReflowNode {
    /// Identity in `SkinShell.root`, which owns role, triggers and visibility.
    pub id: String,
    pub section: ReflowSection,
    pub show: ReflowShow,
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
}

impl SkinReflow {
    /// Every canonical image the reflowed window may draw.
    pub fn images(&self) -> impl Iterator<Item = &String> {
        self.nodes
            .iter()
            .filter_map(|node| node.art.as_ref())
            .flat_map(|art| {
                std::iter::once(&art.normal)
                    .chain(art.states.values())
                    .chain(&art.refused)
                    .map(|piece| &piece.image)
            })
    }
}
