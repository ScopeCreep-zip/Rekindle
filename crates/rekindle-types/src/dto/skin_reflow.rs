//! Host-served flow order and artwork for a framed window's compact layout.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use super::skin::RegionState;
use super::skin_tree::{NodeGlyph, NodePiece};

/// The visual and keyboard order of the window's flow sections.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReflowSection {
    Title,
    /// The window's controls (minimize, maximize, close): one cluster at the
    /// end of the title row, never wrapped under it, wherever the pack nests
    /// them (Onyx's, Alloy's and Simple X's sit in their `MenuBar`; Linux
    /// skc45 saw them wrap under the title).
    Controls,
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
    /// A press region over the drawn node it lies inside: the Rekindle mark
    /// (Classic's `TheXCover` over its `XfireLogo`) or a title whose part
    /// holds the press (Classic's `FileMenu` over `XfireMenuText`). No box,
    /// art or words of its own, that node's whole area, named by the Host's
    /// words.
    Cover,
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
    /// A Host glyph drawn as an Icon's sign where the pack's art is no
    /// complete compact icon (a window control's close cross).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glyph: Option<NodeGlyph>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SkinReflow {
    /// Semantic order. Within each section, ties follow validated tree order.
    pub nodes: Vec<ReflowNode>,
    /// The flow's block sizes at the window's floor width, as the Host
    /// decides the floor from them (`rekindle_skin::skin_tree::reflow_rows`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget: Option<ReflowBudget>,
}

/// The reflowed body's block sizes at `width` (window CSS px): each drawn
/// section's, in flow order, and the body's whole (its padding included),
/// for the busiest state the window lays (a group conversation, a paged
/// group's largest page).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReflowBudget {
    pub width: u16,
    pub height: u16,
    pub sections: Vec<ReflowRow>,
}

/// One drawn section's block size.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReflowRow {
    pub section: ReflowSection,
    pub height: u16,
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
