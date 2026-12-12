//! Host-served flow order and artwork for a framed window's compact layout.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use super::skin::RegionState;
use super::skin_tree::{NodeGlyph, NodePiece};
use super::skin_tree_role::ViewKey;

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
    /// The outer size of a fixed flow item in CSS pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extent: Option<[u16; 2]>,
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
    /// How far the pack's kept frame rows reach into the window
    /// (`rekindle_skin::skin_tree::css::reflow_frame`): the flow lays its
    /// head sections within the head stack, its actions within the foot
    /// stack and its content between, never over a kept row's art.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stacks: Option<ReflowStacks>,
    /// Uses content-sized lists and composer, and keeps only the frame's edge trim.
    #[serde(default)]
    pub tight: bool,
}

/// The kept frame stacks' reach, window CSS px (outsets included): the
/// head stack's bottom from the window's top edge and the foot stack's
/// top from its bottom edge; zero for a side with no kept row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReflowStacks {
    pub head: u16,
    pub foot: u16,
}

/// The reflowed body's block sizes at `width` (window CSS px): each drawn
/// section's, in flow order, and the body's whole (its padding included,
/// its head sections and actions grown to the kept frame stacks),
/// for the busiest state the window lays (a group conversation, a paged
/// group's largest page).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReflowBudget {
    pub width: u16,
    pub height: u16,
    pub sections: Vec<ReflowRow>,
    /// For a window with pages (the buddy list's views), the page these
    /// sizes are for: its tallest, which the floor holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<ViewKey>,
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
